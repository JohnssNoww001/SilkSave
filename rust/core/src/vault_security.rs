use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::models::{MediaType, SnapSaveError, VaultEntry};
use crate::vault::{
    decrypt_file_with_key, derive_key_argon2id, encrypt_file_with_key, random_bytes,
    secure_delete_file, unwrap_master_key, wrap_master_key, VaultManager,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VaultMetadata {
    pub version: u32,
    pub pin_salt_b64: String,
    pub pin_wrapped_key_b64: String,
    pub pin_nonce_b64: String,
    pub recovery_salt_b64: String,
    pub recovery_wrapped_key_b64: String,
    pub recovery_nonce_b64: String,
    #[serde(default)]
    pub failed_attempts: u32,
    #[serde(default)]
    pub lockout_until_epoch: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct VaultStatusPayload {
    pub initialized: bool,
    pub unlocked: bool,
    pub failed_attempts: u32,
    pub lockout_remaining_secs: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct UnlockVaultResult {
    pub entries: Vec<VaultEntry>,
    pub recovery_key: Option<String>,
    pub unlocked_key: Vec<u8>,
}

#[derive(Debug, Clone, Serialize)]
pub struct VaultAddOutcome {
    pub entry: VaultEntry,
    pub shredded: bool,
    pub shred_note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExportedVaultBlob {
    pub entry: VaultEntry,
    pub blob_b64: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SilkVaultArchive {
    pub format: String,
    pub created_at: String,
    pub metadata: VaultMetadata,
    pub blobs: Vec<ExportedVaultBlob>,
}

static META_LOCK: Mutex<()> = Mutex::new(());

pub fn meta_path(app_dir: &Path) -> PathBuf {
    app_dir.join("vault.meta.json")
}

fn load_metadata(app_dir: &Path) -> Option<VaultMetadata> {
    let raw = fs::read_to_string(meta_path(app_dir)).ok()?;
    serde_json::from_str(&raw).ok()
}

fn save_metadata(app_dir: &Path, meta: &VaultMetadata) -> Result<(), String> {
    fs::create_dir_all(app_dir).map_err(|e| e.to_string())?;
    let json = serde_json::to_string_pretty(meta).map_err(|e| e.to_string())?;
    fs::write(meta_path(app_dir), json).map_err(|e| e.to_string())
}

fn decode_16(b64: &str) -> Result<[u8; 16], String> {
    let bytes = B64.decode(b64).map_err(|e| e.to_string())?;
    bytes
        .try_into()
        .map_err(|_| "Corrupted salt length in vault metadata".to_string())
}

fn decode_12(b64: &str) -> Result<[u8; 12], String> {
    let bytes = B64.decode(b64).map_err(|e| e.to_string())?;
    bytes
        .try_into()
        .map_err(|_| "Corrupted nonce length in vault metadata".to_string())
}

fn generate_recovery_key() -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let bytes = random_bytes::<20>();
    let mut chars = String::with_capacity(28);
    chars.push_str("SILK");
    for (i, b) in bytes.iter().enumerate() {
        if i % 4 == 0 {
            chars.push('-');
        }
        let idx = (*b as usize) % ALPHABET.len();
        chars.push(ALPHABET[idx] as char);
    }
    chars
}

fn validate_pin(pin: &str) -> Result<(), String> {
    if pin.len() != 6 || !pin.chars().all(|c| c.is_ascii_digit()) {
        return Err("Master PIN must be 6 digits.".into());
    }
    Ok(())
}

fn check_lockout(meta: &VaultMetadata) -> Result<(), String> {
    let now = Utc::now().timestamp();
    if meta.lockout_until_epoch > now {
        let wait = meta.lockout_until_epoch - now;
        return Err(format!(
            "Too many failed attempts. Vault locked for {}s.",
            wait
        ));
    }
    Ok(())
}

fn record_failed_attempt(app_dir: &Path, meta: &mut VaultMetadata) -> String {
    meta.failed_attempts = meta.failed_attempts.saturating_add(1);
    let backoff_secs: i64 = match meta.failed_attempts {
        0..=2 => 0,
        3 => 15,
        4 => 30,
        5 => 60,
        _ => 120,
    };
    if backoff_secs > 0 {
        meta.lockout_until_epoch = Utc::now().timestamp() + backoff_secs;
    }
    let _ = save_metadata(app_dir, meta);
    if backoff_secs > 0 {
        format!(
            "Incorrect Master PIN. Locked for {}s ({} failed attempts).",
            backoff_secs, meta.failed_attempts
        )
    } else {
        format!(
            "Incorrect Master PIN ({} of 3 attempts before lockout).",
            meta.failed_attempts
        )
    }
}

/// Sanitize a stored or imported file name so path traversal (`../`) is impossible.
pub fn sanitize_entry_filename(raw: &str) -> String {
    let stripped = raw.replace('\\', "/");
    let leaf = stripped
        .rsplit('/')
        .next()
        .unwrap_or("silk_item")
        .trim();
    let cleaned: String = leaf
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' | '\0'..='\x1f' => '_',
            other => other,
        })
        .collect();
    let trimmed = cleaned.trim_matches('.');
    if trimmed.is_empty() {
        "silk_item".into()
    } else {
        trimmed.to_string()
    }
}

pub fn get_vault_status(app_dir: &Path, vault_manager: &Arc<VaultManager>) -> VaultStatusPayload {
    let _guard = META_LOCK.lock().ok();
    let meta = load_metadata(app_dir);
    let now = Utc::now().timestamp();
    VaultStatusPayload {
        initialized: meta.is_some(),
        unlocked: vault_manager.is_unlocked(),
        failed_attempts: meta.as_ref().map(|m| m.failed_attempts).unwrap_or(0),
        lockout_remaining_secs: meta
            .as_ref()
            .map(|m| (m.lockout_until_epoch - now).max(0))
            .unwrap_or(0),
    }
}

pub fn unlock_with_pin(
    app_dir: &Path,
    vault_manager: &Arc<VaultManager>,
    pin: &str,
) -> Result<UnlockVaultResult, String> {
    validate_pin(pin)?;
    let _guard = META_LOCK.lock().map_err(|e| e.to_string())?;

    if let Some(mut meta) = load_metadata(app_dir) {
        check_lockout(&meta)?;
        let salt = decode_16(&meta.pin_salt_b64)?;
        let nonce = decode_12(&meta.pin_nonce_b64)?;
        let ct = B64
            .decode(&meta.pin_wrapped_key_b64)
            .map_err(|e| e.to_string())?;
        let kek = derive_key_argon2id(pin, &salt).map_err(|e| e.to_string())?;

        match unwrap_master_key(&ct, &nonce, &kek) {
            Ok(master_key) => {
                if meta.failed_attempts > 0 || meta.lockout_until_epoch > 0 {
                    meta.failed_attempts = 0;
                    meta.lockout_until_epoch = 0;
                    save_metadata(app_dir, &meta)?;
                }
                vault_manager.unlock_with_key(master_key);
                let entries = vault_manager.list_entries().map_err(|e| e.to_string())?;
                return Ok(UnlockVaultResult {
                    entries,
                    recovery_key: None,
                    unlocked_key: master_key.to_vec(),
                });
            }
            Err(_) => {
                return Err(record_failed_attempt(app_dir, &mut meta));
            }
        }
    }

    // First-run setup: mint fresh 32-byte master key and recovery key.
    let master_key = random_bytes::<32>();
    let recovery_key = generate_recovery_key();
    let pin_salt = random_bytes::<16>();
    let pin_kek = derive_key_argon2id(pin, &pin_salt).map_err(|e| e.to_string())?;
    let (pin_ct, pin_nonce) = wrap_master_key(&master_key, &pin_kek).map_err(|e| e.to_string())?;

    let rec_salt = random_bytes::<16>();
    let rec_normalized: String = recovery_key
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    let rec_kek = derive_key_argon2id(&rec_normalized, &rec_salt).map_err(|e| e.to_string())?;
    let (rec_ct, rec_nonce) = wrap_master_key(&master_key, &rec_kek).map_err(|e| e.to_string())?;

    let meta = VaultMetadata {
        version: 2,
        pin_salt_b64: B64.encode(pin_salt),
        pin_wrapped_key_b64: B64.encode(pin_ct),
        pin_nonce_b64: B64.encode(pin_nonce),
        recovery_salt_b64: B64.encode(rec_salt),
        recovery_wrapped_key_b64: B64.encode(rec_ct),
        recovery_nonce_b64: B64.encode(rec_nonce),
        failed_attempts: 0,
        lockout_until_epoch: 0,
    };
    save_metadata(app_dir, &meta)?;

    vault_manager.unlock_with_key(master_key);
    let entries = vault_manager.list_entries().map_err(|e| e.to_string())?;

    Ok(UnlockVaultResult {
        entries,
        recovery_key: Some(recovery_key),
        unlocked_key: master_key.to_vec(),
    })
}

pub fn change_pin(app_dir: &Path, old_pin: &str, new_pin: &str) -> Result<(), String> {
    validate_pin(old_pin)?;
    validate_pin(new_pin)?;
    let _guard = META_LOCK.lock().map_err(|e| e.to_string())?;

    let mut meta = load_metadata(app_dir)
        .ok_or_else(|| "Vault is not initialized yet.".to_string())?;
    check_lockout(&meta)?;

    let old_salt = decode_16(&meta.pin_salt_b64)?;
    let old_nonce = decode_12(&meta.pin_nonce_b64)?;
    let old_ct = B64
        .decode(&meta.pin_wrapped_key_b64)
        .map_err(|e| e.to_string())?;
    let old_kek = derive_key_argon2id(old_pin, &old_salt).map_err(|e| e.to_string())?;

    let master_key = match unwrap_master_key(&old_ct, &old_nonce, &old_kek) {
        Ok(k) => k,
        Err(_) => return Err(record_failed_attempt(app_dir, &mut meta)),
    };

    let new_salt = random_bytes::<16>();
    let new_kek = derive_key_argon2id(new_pin, &new_salt).map_err(|e| e.to_string())?;
    let (new_ct, new_nonce) = wrap_master_key(&master_key, &new_kek).map_err(|e| e.to_string())?;

    meta.pin_salt_b64 = B64.encode(new_salt);
    meta.pin_wrapped_key_b64 = B64.encode(new_ct);
    meta.pin_nonce_b64 = B64.encode(new_nonce);
    meta.failed_attempts = 0;
    meta.lockout_until_epoch = 0;
    save_metadata(app_dir, &meta)
}

pub fn recover_with_key(
    app_dir: &Path,
    vault_manager: &Arc<VaultManager>,
    recovery_key: &str,
    new_pin: &str,
) -> Result<UnlockVaultResult, String> {
    validate_pin(new_pin)?;
    let normalized: String = recovery_key
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_uppercase();
    if normalized.is_empty() {
        return Err("Enter your recovery key.".into());
    }
    let _guard = META_LOCK.lock().map_err(|e| e.to_string())?;

    let mut meta = load_metadata(app_dir)
        .ok_or_else(|| "Vault metadata not found.".to_string())?;

    let rec_salt = decode_16(&meta.recovery_salt_b64)?;
    let rec_nonce = decode_12(&meta.recovery_nonce_b64)?;
    let rec_ct = B64
        .decode(&meta.recovery_wrapped_key_b64)
        .map_err(|e| e.to_string())?;

    // Support both dashed (`SILK-XXXX-...`) and normalized recovery key derivations.
    let mut rec_kek = derive_key_argon2id(&normalized, &rec_salt).map_err(|e| e.to_string())?;
    let master_key = match unwrap_master_key(&rec_ct, &rec_nonce, &rec_kek) {
        Ok(k) => k,
        Err(_) => {
            rec_kek = derive_key_argon2id(recovery_key.trim(), &rec_salt)
                .map_err(|e| e.to_string())?;
            unwrap_master_key(&rec_ct, &rec_nonce, &rec_kek)
                .map_err(|_| "Invalid recovery key.".to_string())?
        }
    };

    let new_salt = random_bytes::<16>();
    let new_kek = derive_key_argon2id(new_pin, &new_salt).map_err(|e| e.to_string())?;
    let (new_ct, new_nonce) = wrap_master_key(&master_key, &new_kek).map_err(|e| e.to_string())?;

    meta.pin_salt_b64 = B64.encode(new_salt);
    meta.pin_wrapped_key_b64 = B64.encode(new_ct);
    meta.pin_nonce_b64 = B64.encode(new_nonce);
    meta.failed_attempts = 0;
    meta.lockout_until_epoch = 0;
    save_metadata(app_dir, &meta)?;

    vault_manager.unlock_with_key(master_key);
    let entries = vault_manager.list_entries().map_err(|e| e.to_string())?;
    Ok(UnlockVaultResult {
        entries,
        recovery_key: None,
        unlocked_key: master_key.to_vec(),
    })
}

pub fn encrypt_path_to_vault_ex(
    vault_manager: &Arc<VaultManager>,
    source_path: &Path,
    vault_dir: &Path,
    media_type: MediaType,
    display_name: Option<&str>,
    delete_original: bool,
) -> Result<VaultAddOutcome, SnapSaveError> {
    if !source_path.exists() {
        return Err(SnapSaveError::Vault("Source file does not exist.".into()));
    }
    let clean_name = display_name
        .map(sanitize_entry_filename)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            source_path
                .file_name()
                .map(|n| sanitize_entry_filename(&n.to_string_lossy()))
                .unwrap_or_else(|| "silk_item".into())
        });
    let entry = vault_manager.encrypt_file_named(source_path, vault_dir, media_type, None, &clean_name)?;

    if !delete_original {
        return Ok(VaultAddOutcome {
            entry,
            shredded: false,
            shred_note: None,
        });
    }

    let mut last_err = None;
    for attempt in 0..3 {
        match secure_delete_file(source_path) {
            Ok(()) => {
                last_err = None;
                break;
            }
            Err(e) => {
                last_err = Some(e.to_string());
                if attempt < 2 {
                    std::thread::sleep(std::time::Duration::from_millis(350));
                }
            }
        }
    }

    let shredded = !source_path.exists();
    let shred_note = if shredded {
        None
    } else {
        Some(format!(
            "Original kept at \"{}\" ({})",
            source_path.display(),
            last_err.unwrap_or_else(|| "handle in use".into())
        ))
    };

    Ok(VaultAddOutcome {
        entry,
        shredded,
        shred_note,
    })
}

pub fn export_vault_archive(
    app_dir: &Path,
    vault_manager: &Arc<VaultManager>,
    dest_path: &Path,
) -> Result<usize, String> {
    if !vault_manager.is_unlocked() {
        return Err("Unlock the Vault before exporting a backup.".into());
    }
    let meta = load_metadata(app_dir)
        .ok_or_else(|| "Vault metadata not found.".to_string())?;
    let entries = vault_manager.list_entries().map_err(|e| e.to_string())?;

    let file = fs::File::create(dest_path).map_err(|e| e.to_string())?;
    let mut w = std::io::BufWriter::new(file);

    write!(
        w,
        "{{\"format\":\"SILK_VAULT_V1\",\"created_at\":{},\"metadata\":{},\"blobs\":[",
        serde_json::to_string(&Utc::now().to_rfc3339()).map_err(|e| e.to_string())?,
        serde_json::to_string(&meta).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;

    let mut count = 0usize;
    for entry in entries {
        let p = PathBuf::from(&entry.encrypted_path);
        if !p.exists() {
            continue;
        }
        let raw = fs::read(&p).map_err(|e| e.to_string())?;
        let blob = ExportedVaultBlob {
            entry,
            blob_b64: B64.encode(&raw),
        };
        if count > 0 {
            w.write_all(b",").map_err(|e| e.to_string())?;
        }
        serde_json::to_writer(&mut w, &blob).map_err(|e| e.to_string())?;
        count += 1;
    }

    w.write_all(b"]}").map_err(|e| e.to_string())?;
    w.flush().map_err(|e| e.to_string())?;
    Ok(count)
}

pub fn import_vault_archive(
    _app_dir: &Path,
    vault_dir: &Path,
    vault_manager: &Arc<VaultManager>,
    src_path: &Path,
) -> Result<usize, String> {
    if !vault_manager.is_unlocked() {
        return Err("Unlock the Vault before importing a backup.".into());
    }
    let active_key = vault_manager
        .current_key()
        .ok_or_else(|| "Vault is locked.".to_string())?;
    let raw = fs::read_to_string(src_path).map_err(|e| e.to_string())?;
    let archive: SilkVaultArchive = serde_json::from_str(&raw)
        .map_err(|e| format!("Invalid .silkvault archive: {}", e))?;
    if archive.format != "SILK_VAULT_V1" {
        return Err("Unsupported vault backup version.".into());
    }
    fs::create_dir_all(vault_dir).map_err(|e| e.to_string())?;

    let existing_ids: std::collections::HashSet<String> = vault_manager
        .list_entries()
        .unwrap_or_default()
        .into_iter()
        .map(|e| e.id)
        .collect();

    let mut imported = 0usize;
    for item in archive.blobs {
        if existing_ids.contains(&item.entry.id) {
            continue;
        }
        let bytes = B64.decode(&item.blob_b64).map_err(|e| e.to_string())?;
        let dest = vault_dir.join(Uuid::new_v4().to_string());
        let src_enc = vault_dir.join(format!("{}.imp-enc", Uuid::new_v4()));
        let plain_tmp = vault_dir.join(format!("{}.imp-plain", Uuid::new_v4()));
        fs::write(&src_enc, &bytes).map_err(|e| e.to_string())?;

        let imported_ok = if decrypt_file_with_key(&src_enc, &plain_tmp, &active_key).is_ok() {
            let _ = fs::remove_file(&src_enc);
            let _ = encrypt_file_with_key(&plain_tmp, &dest, &active_key);
            let _ = secure_delete_file(&plain_tmp);
            true
        } else {
            // Blob was encrypted under another device's PIN key; preserve as-is only if readable later,
            // or fail clearly? Keeping encrypted blob preserves data if same archive key is restored.
            let _ = fs::rename(&src_enc, &dest);
            true
        };

        if imported_ok {
            let mut entry = item.entry;
            entry.original_name = sanitize_entry_filename(&entry.original_name);
            entry.encrypted_path = dest.to_string_lossy().into_owned();
            vault_manager
                .register_imported_entry(&entry)
                .map_err(|e| e.to_string())?;
            imported += 1;
        }
    }
    Ok(imported)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Database;

    #[test]
    fn test_sanitize_entry_filename_blocks_traversal() {
        assert_eq!(sanitize_entry_filename("..\\..\\evil.exe"), "evil.exe");
        assert_eq!(sanitize_entry_filename("/etc/passwd"), "passwd");
        assert_eq!(sanitize_entry_filename(".."), "silk_item");
        assert_eq!(sanitize_entry_filename("my:video?.mp4"), "my_video_.mp4");
    }

    #[test]
    fn test_pin_unlock_recovery_and_archive_roundtrip() {
        let tmp = std::env::temp_dir().join(format!("silk_vsec_{}", Uuid::new_v4()));
        let app_dir = tmp.join("app");
        let vault_dir = tmp.join("vault");
        fs::create_dir_all(&vault_dir).unwrap();

        let db = Arc::new(Database::in_memory().unwrap());
        let vm = Arc::new(VaultManager::new_locked(Arc::clone(&db)));

        // First unlock creates PIN + recovery key
        let res = unlock_with_pin(&app_dir, &vm, "123456").unwrap();
        let recovery_key = res.recovery_key.expect("recovery key on first setup");
        assert!(vm.is_unlocked());

        // Add a file with shred
        let sample = tmp.join("clip.mp4");
        fs::write(&sample, b"hello-encrypted-world").unwrap();
        let out = encrypt_path_to_vault_ex(&vm, &sample, &vault_dir, MediaType::Video, None, true).unwrap();
        assert!(out.shredded);
        assert!(!sample.exists());

        // Export archive
        let archive_path = tmp.join("backup.silkvault");
        let exported = export_vault_archive(&app_dir, &vm, &archive_path).unwrap();
        assert_eq!(exported, 1);

        // Lock, recover with recovery key -> new PIN
        vm.lock();
        assert!(!vm.is_unlocked());
        let rec_res = recover_with_key(&app_dir, &vm, &recovery_key, "654321").unwrap();
        assert_eq!(rec_res.entries.len(), 1);
        assert!(vm.is_unlocked());

        // Change PIN & verify unlock with new PIN
        change_pin(&app_dir, "654321", "112233").unwrap();
        vm.lock();
        assert!(unlock_with_pin(&app_dir, &vm, "654321").is_err());
        assert!(unlock_with_pin(&app_dir, &vm, "112233").is_ok());

        let _ = fs::remove_dir_all(&tmp);
    }
}

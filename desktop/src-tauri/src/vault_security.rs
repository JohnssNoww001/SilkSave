use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use chrono::Utc;
use serde::{Deserialize, Serialize};

use snapsave_core::models::VaultEntry;
use snapsave_core::vault::{
    derive_key_argon2id, random_bytes, secure_delete_file, unwrap_master_key, wrap_master_key,
    VaultManager,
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
    pub migrated_legacy: bool,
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

pub fn legacy_pin_path(app_dir: &Path) -> PathBuf {
    app_dir.join("vault.pin")
}

pub fn preview_dir(app_dir: &Path) -> PathBuf {
    app_dir.join("vault_preview")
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

pub fn get_vault_status(app_dir: &Path, vault_manager: &Arc<VaultManager>) -> VaultStatusPayload {
    let _guard = META_LOCK.lock().ok();
    let meta = load_metadata(app_dir);
    let legacy = legacy_pin_path(app_dir).exists();
    let now = Utc::now().timestamp();
    VaultStatusPayload {
        initialized: meta.is_some() || legacy,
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
                    migrated_legacy: false,
                });
            }
            Err(_) => {
                return Err(record_failed_attempt(app_dir, &mut meta));
            }
        }
    }

    // First run OR migration from legacy vault.pin
    let legacy_path = legacy_pin_path(app_dir);
    let mut migrated = false;
    let master_key = if legacy_path.exists() {
        let saved = fs::read_to_string(&legacy_path).map_err(|e| e.to_string())?;
        if saved.trim() != pin {
            return Err("Incorrect Master PIN.".into());
        }
        migrated = true;
        // Preserve legacy static key for existing encrypted files while upgrading metadata
        [0x53u8; 32]
    } else {
        random_bytes::<32>()
    };

    let recovery_key = generate_recovery_key();
    let pin_salt = random_bytes::<16>();
    let pin_kek = derive_key_argon2id(pin, &pin_salt).map_err(|e| e.to_string())?;
    let (pin_ct, pin_nonce) = wrap_master_key(&master_key, &pin_kek).map_err(|e| e.to_string())?;

    let rec_salt = random_bytes::<16>();
    let rec_kek = derive_key_argon2id(&recovery_key, &rec_salt).map_err(|e| e.to_string())?;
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
    if migrated {
        let _ = secure_delete_file(&legacy_path);
    }

    vault_manager.unlock_with_key(master_key);
    let entries = vault_manager.list_entries().map_err(|e| e.to_string())?;

    Ok(UnlockVaultResult {
        entries,
        recovery_key: Some(recovery_key),
        migrated_legacy: migrated,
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
) -> Result<Vec<VaultEntry>, String> {
    validate_pin(new_pin)?;
    let normalized = recovery_key.trim().to_uppercase();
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
    let rec_kek = derive_key_argon2id(&normalized, &rec_salt).map_err(|e| e.to_string())?;

    let master_key = unwrap_master_key(&rec_ct, &rec_nonce, &rec_kek)
        .map_err(|_| "Invalid recovery key.".to_string())?;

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
    vault_manager.list_entries().map_err(|e| e.to_string())
}

pub fn cleanup_vault_preview(app_dir: &Path) {
    let dir = preview_dir(app_dir);
    if !dir.exists() {
        return;
    }
    if let Ok(entries) = fs::read_dir(&dir) {
        for item in entries.flatten() {
            let p = item.path();
            if p.is_file() {
                let _ = secure_delete_file(&p);
            }
        }
    }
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
    let mut blobs = Vec::with_capacity(entries.len());

    for entry in entries {
        let p = Path::new(&entry.encrypted_path);
        if p.exists() {
            let raw = fs::read(p).map_err(|e| e.to_string())?;
            blobs.push(ExportedVaultBlob {
                entry,
                blob_b64: B64.encode(raw),
            });
        }
    }

    let count = blobs.len();
    let archive = SilkVaultArchive {
        format: "silkvault-v2".into(),
        created_at: Utc::now().to_rfc3339(),
        metadata: meta,
        blobs,
    };
    let json = serde_json::to_string(&archive).map_err(|e| e.to_string())?;
    fs::write(dest_path, json).map_err(|e| e.to_string())?;
    Ok(count)
}

pub fn import_vault_archive(
    app_dir: &Path,
    vault_dir: &Path,
    vault_manager: &Arc<VaultManager>,
    src_path: &Path,
) -> Result<usize, String> {
    let raw = fs::read_to_string(src_path).map_err(|e| e.to_string())?;
    let archive: SilkVaultArchive =
        serde_json::from_str(&raw).map_err(|e| format!("Invalid backup archive: {}", e))?;
    if archive.format != "silkvault-v2" {
        return Err("Unsupported backup format version.".into());
    }

    fs::create_dir_all(vault_dir).map_err(|e| e.to_string())?;

    let existing_entries = vault_manager.list_entries().map_err(|e| e.to_string())?;
    let existing_meta = load_metadata(app_dir);

    if existing_meta.is_none() || existing_entries.is_empty() {
        save_metadata(app_dir, &archive.metadata)?;
    } else if let Some(cur) = existing_meta {
        if cur.recovery_wrapped_key_b64 != archive.metadata.recovery_wrapped_key_b64 {
            return Err(
                "Backup uses a different Vault master key. Empty or reset current vault metadata to restore a foreign backup."
                    .into(),
            );
        }
    }

    let mut existing_ids: std::collections::HashSet<String> =
        existing_entries.into_iter().map(|e| e.id).collect();
    let mut imported = 0usize;

    for item in archive.blobs {
        if existing_ids.contains(&item.entry.id) {
            continue;
        }
        let bytes = B64
            .decode(&item.blob_b64)
            .map_err(|e| format!("Corrupted blob in backup: {}", e))?;
        let new_file = vault_dir.join(uuid::Uuid::new_v4().to_string());
        fs::write(&new_file, bytes).map_err(|e| e.to_string())?;

        let mut new_entry = item.entry;
        new_entry.encrypted_path = new_file.to_string_lossy().into_owned();
        vault_manager
            .register_imported_entry(&new_entry)
            .map_err(|e| e.to_string())?;
        existing_ids.insert(new_entry.id);
        imported += 1;
    }

    Ok(imported)
}

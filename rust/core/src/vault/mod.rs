use std::fs::{self, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::{
    aead::{rand_core::RngCore, Aead, KeyInit, OsRng, Payload},
    ChaCha20Poly1305, Nonce,
};
use chrono::Utc;
use uuid::Uuid;

use crate::db::Database;
use crate::models::*;

/// Size of each plaintext chunk before encryption (1 MiB).
const CHUNK_SIZE: usize = 1024 * 1024;

/// 12-byte nonce length for ChaCha20-Poly1305.
const NONCE_LEN: usize = 12;

/// 16-byte authentication tag appended by AEAD per chunk.
const TAG_LEN: usize = 16;

/// Legacy header (v2): magic only, no length, chunks unbound to their position.
const VAULT_MAGIC_V2: &[u8; 4] = b"SVLT";

/// Current header (v3): magic + plaintext length, chunks bound to their index.
const VAULT_MAGIC_V3: &[u8; 4] = b"SVL2";

/// Derive a 32-byte key from a secret (PIN or recovery key) and 16-byte salt using Argon2id.
///
/// NOTE: the parameters are part of the on-disk format — changing them invalidates every
/// existing `vault.meta.json`. Bump `VaultMetadata::version` if they ever change.
pub fn derive_key_argon2id(secret: &str, salt: &[u8; 16]) -> Result<[u8; 32]> {
    let params = Params::new(19 * 1024, 2, 1, Some(32))
        .map_err(|e| SnapSaveError::Vault(format!("Argon2 params error: {}", e)))?;
    let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut out = [0u8; 32];
    argon2
        .hash_password_into(secret.as_bytes(), salt, &mut out)
        .map_err(|e| SnapSaveError::Vault(format!("Key derivation failed: {}", e)))?;
    Ok(out)
}

/// Generate random bytes using the OS CSPRNG.
pub fn random_bytes<const N: usize>() -> [u8; N] {
    let mut buf = [0u8; N];
    OsRng.fill_bytes(&mut buf);
    buf
}

/// Wrap a 32-byte master key under a 32-byte KEK using ChaCha20-Poly1305.
pub fn wrap_master_key(master_key: &[u8; 32], kek: &[u8; 32]) -> Result<(Vec<u8>, [u8; 12])> {
    let cipher = ChaCha20Poly1305::new_from_slice(kek)
        .map_err(|e| SnapSaveError::Vault(e.to_string()))?;
    let nonce_bytes = random_bytes::<12>();
    let nonce = Nonce::from(nonce_bytes);
    let ct = cipher
        .encrypt(&nonce, master_key.as_slice())
        .map_err(|e| SnapSaveError::Vault(format!("Key wrap error: {}", e)))?;
    Ok((ct, nonce_bytes))
}

/// Unwrap a 32-byte master key using a KEK and nonce.
pub fn unwrap_master_key(ciphertext: &[u8], nonce_bytes: &[u8; 12], kek: &[u8; 32]) -> Result<[u8; 32]> {
    let cipher = ChaCha20Poly1305::new_from_slice(kek)
        .map_err(|e| SnapSaveError::Vault(e.to_string()))?;
    let nonce = Nonce::from(*nonce_bytes);
    let pt = cipher
        .decrypt(&nonce, ciphertext)
        .map_err(|_| SnapSaveError::Vault("Invalid PIN or recovery key".into()))?;
    if pt.len() != 32 {
        return Err(SnapSaveError::Vault("Corrupted master key payload".into()));
    }
    let mut key = [0u8; 32];
    key.copy_from_slice(&pt);
    Ok(key)
}

/// Overwrite a file with random bytes and zeros before deleting it from disk.
///
/// Caveat that cannot be fixed in userspace: on SSDs with wear levelling, and on
/// copy-on-write filesystems, the overwrite may not reach the physical blocks.
/// Encryption (not deletion) is what actually protects vault contents.
pub fn secure_delete_file(path: &Path) -> Result<()> {
    if !path.exists() {
        return Ok(());
    }
    if let Ok(meta) = fs::metadata(path) {
        let mut perms = meta.permissions();
        if perms.readonly() {
            perms.set_readonly(false);
            let _ = fs::set_permissions(path, perms);
        }
    }
    let len = fs::metadata(path)
        .map_err(|e| SnapSaveError::Vault(e.to_string()))?
        .len();
    if len > 0 {
        let mut opts = OpenOptions::new();
        opts.write(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            // Allow concurrent readers/deleters (e.g. Defender/Explorer) while overwriting.
            opts.share_mode(0x7);
        }
        if let Ok(mut file) = opts.open(path) {
            let chunk_cap = 64 * 1024usize;
            let mut noise = vec![0u8; chunk_cap];
            let zeros = vec![0u8; chunk_cap];

            // Pass 1: random bytes
            let mut remaining = len;
            let _ = file.seek(SeekFrom::Start(0));
            while remaining > 0 {
                let to_write = remaining.min(chunk_cap as u64) as usize;
                OsRng.fill_bytes(&mut noise[..to_write]);
                if file.write_all(&noise[..to_write]).is_err() {
                    break;
                }
                remaining -= to_write as u64;
            }
            let _ = file.flush();

            // Pass 2: zeros
            remaining = len;
            let _ = file.seek(SeekFrom::Start(0));
            while remaining > 0 {
                let to_write = remaining.min(chunk_cap as u64) as usize;
                if file.write_all(&zeros[..to_write]).is_err() {
                    break;
                }
                remaining -= to_write as u64;
            }
            let _ = file.sync_all();
        }
    }
    let mut last_err = None;
    for attempt in 0..6 {
        match fs::remove_file(path) {
            Ok(()) => return Ok(()),
            Err(e) => {
                if !path.exists() {
                    return Ok(());
                }
                last_err = Some(e);
                if attempt < 5 {
                    std::thread::sleep(std::time::Duration::from_millis(250));
                }
            }
        }
    }
    Err(SnapSaveError::Vault(
        last_err
            .map(|e| e.to_string())
            .unwrap_or_else(|| "Failed to remove file".into()),
    ))
}

/// Build a cipher from a raw 32-byte key.
fn cipher_from_key(key: &[u8; 32]) -> ChaCha20Poly1305 {
    ChaCha20Poly1305::new_from_slice(key).expect("32-byte key is always valid for ChaCha20Poly1305")
}

/// AAD binding a chunk to its position, so chunks cannot be reordered or removed.
fn chunk_aad(index: u64) -> [u8; 8] {
    index.to_le_bytes()
}

/// Move `tmp` onto `dest`, replacing it if present.
///
/// `fs::rename` fails when the destination already exists on Windows, which would make
/// "export decrypted copy" fail whenever the user picked an existing file.
fn atomic_replace(tmp: &Path, dest: &Path) -> Result<()> {
    if dest.exists() {
        fs::remove_file(dest).map_err(|e| SnapSaveError::Vault(e.to_string()))?;
    }
    fs::rename(tmp, dest).map_err(|e| SnapSaveError::Vault(e.to_string()))
}

/// Encrypt `source_path` into `dest_path` with an explicit key, writing the current
/// (v3) container format. Used by first-run creation, legacy migration and re-keying.
pub fn encrypt_file_with_key(
    source_path: &Path,
    dest_path: &Path,
    key: &[u8; 32],
) -> Result<()> {
    let cipher = cipher_from_key(key);
    if let Some(parent) = dest_path.parent() {
        fs::create_dir_all(parent).map_err(|e| SnapSaveError::Vault(e.to_string()))?;
    }

    let total = fs::metadata(source_path)
        .map_err(|e| SnapSaveError::Vault(e.to_string()))?
        .len();

    let tmp_path = dest_path.with_extension("silk-tmp");
    let mut reader =
        fs::File::open(source_path).map_err(|e| SnapSaveError::Vault(e.to_string()))?;
    let mut writer =
        fs::File::create(&tmp_path).map_err(|e| SnapSaveError::Vault(e.to_string()))?;

    writer
        .write_all(VAULT_MAGIC_V3)
        .and_then(|_| writer.write_all(&total.to_le_bytes()))
        .map_err(|e| SnapSaveError::Vault(e.to_string()))?;

    let mut buf = vec![0u8; CHUNK_SIZE];
    let mut index: u64 = 0;
    loop {
        let n = reader
            .read(&mut buf)
            .map_err(|e| SnapSaveError::Vault(e.to_string()))?;
        if n == 0 {
            break;
        }

        let nonce_bytes = random_bytes::<12>();
        let nonce = Nonce::from(nonce_bytes);
        let aad = chunk_aad(index);
        let ciphertext = cipher
            .encrypt(
                &nonce,
                Payload {
                    msg: &buf[..n],
                    aad: &aad,
                },
            )
            .map_err(|e| SnapSaveError::Vault(e.to_string()))?;

        writer
            .write_all(&nonce_bytes)
            .and_then(|_| writer.write_all(&ciphertext))
            .map_err(|e| SnapSaveError::Vault(e.to_string()))?;

        index += 1;
    }

    writer
        .flush()
        .map_err(|e| SnapSaveError::Vault(e.to_string()))?;
    writer
        .sync_all()
        .map_err(|e| SnapSaveError::Vault(e.to_string()))?;
    drop(writer);

    atomic_replace(&tmp_path, dest_path)?;
    Ok(())
}

/// Decrypt an encrypted vault stream using `key`, writing plaintext to `writer`.
fn decrypt_stream_with_key(
    reader: &mut impl Read,
    writer: &mut impl Write,
    key: &[u8; 32],
) -> Result<()> {
    let cipher = cipher_from_key(key);

    let mut magic = [0u8; 4];
    reader
        .read_exact(&mut magic)
        .map_err(|e| SnapSaveError::Vault(e.to_string()))?;

    let (bound_chunks, declared_len) = if &magic == VAULT_MAGIC_V3 {
        let mut len_buf = [0u8; 8];
        reader
            .read_exact(&mut len_buf)
            .map_err(|e| SnapSaveError::Vault(e.to_string()))?;
        (true, Some(u64::from_le_bytes(len_buf)))
    } else if &magic == VAULT_MAGIC_V2 {
        (false, None)
    } else {
        return Err(SnapSaveError::Vault("invalid vault file header".into()));
    };

    let cipher_chunk_max = CHUNK_SIZE + TAG_LEN;
    let mut nonce_buf = [0u8; NONCE_LEN];
    let mut cipher_buf = vec![0u8; cipher_chunk_max];
    let mut index: u64 = 0;
    let mut written: u64 = 0;

    loop {
        match reader.read_exact(&mut nonce_buf) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(SnapSaveError::Vault(e.to_string())),
        }

        let nonce = Nonce::from(nonce_buf);
        let bytes_read = read_up_to(reader, &mut cipher_buf)?;
        if bytes_read == 0 {
            return Err(SnapSaveError::Vault(
                "truncated vault file: nonce without ciphertext".into(),
            ));
        }

        let aad = chunk_aad(index);
        let plaintext = if bound_chunks {
            cipher.decrypt(
                &nonce,
                Payload {
                    msg: &cipher_buf[..bytes_read],
                    aad: &aad,
                },
            )
        } else {
            cipher.decrypt(&nonce, &cipher_buf[..bytes_read])
        }
        .map_err(|_| {
            SnapSaveError::Vault(
                "vault data failed authentication (wrong key or tampered file)".into(),
            )
        })?;

        writer
            .write_all(&plaintext)
            .map_err(|e| SnapSaveError::Vault(e.to_string()))?;
        written += plaintext.len() as u64;
        index += 1;
    }

    if let Some(expected) = declared_len {
        if written != expected {
            return Err(SnapSaveError::Vault(format!(
                "vault file is truncated: expected {} bytes, recovered {}",
                expected, written
            )));
        }
    }
    Ok(())
}

/// Decrypt a vault container directly into memory without writing plaintext to disk.
pub fn decrypt_to_bytes_with_key(source_path: &Path, key: &[u8; 32]) -> Result<Vec<u8>> {
    let mut reader =
        fs::File::open(source_path).map_err(|e| SnapSaveError::Vault(e.to_string()))?;
    let mut out = Vec::new();
    decrypt_stream_with_key(&mut reader, &mut out, key)?;
    Ok(out)
}

/// Decrypt a vault container (v2 `SVLT` or v3 `SVL2`) with an explicit key.
///
/// v3 verifies the declared plaintext length, so a truncated container is rejected
/// instead of silently yielding less data.
pub fn decrypt_file_with_key(
    source_path: &Path,
    dest_path: &Path,
    key: &[u8; 32],
) -> Result<()> {
    let mut reader =
        fs::File::open(source_path).map_err(|e| SnapSaveError::Vault(e.to_string()))?;

    if let Some(parent) = dest_path.parent() {
        fs::create_dir_all(parent).map_err(|e| SnapSaveError::Vault(e.to_string()))?;
    }

    let tmp_path = dest_path.with_extension("silk-tmp");
    let mut writer =
        fs::File::create(&tmp_path).map_err(|e| SnapSaveError::Vault(e.to_string()))?;

    let result = decrypt_stream_with_key(&mut reader, &mut writer, key);

    if let Err(e) = result {
        drop(writer);
        let _ = fs::remove_file(&tmp_path);
        return Err(e);
    }

    writer
        .flush()
        .map_err(|e| SnapSaveError::Vault(e.to_string()))?;
    writer
        .sync_all()
        .map_err(|e| SnapSaveError::Vault(e.to_string()))?;
    drop(writer);

    atomic_replace(&tmp_path, dest_path)?;
    Ok(())
}

/// Manages encrypted file storage (the "Vault").
///
/// The 32-byte symmetric key is supplied externally or unwrapped via Argon2id on unlock.
/// `VaultManager` never persists the plaintext key — it lives only in memory while unlocked.
pub struct VaultManager {
    cipher: RwLock<Option<ChaCha20Poly1305>>,
    key: RwLock<Option<[u8; 32]>>,
    db: Arc<Database>,
}

impl VaultManager {
    /// Create a new unlocked vault manager with the given 32-byte key.
    pub fn new(key: [u8; 32], db: Arc<Database>) -> Self {
        Self {
            cipher: RwLock::new(Some(cipher_from_key(&key))),
            key: RwLock::new(Some(key)),
            db,
        }
    }

    /// Create a vault manager that starts locked until `unlock_with_key` is called.
    pub fn new_locked(db: Arc<Database>) -> Self {
        Self {
            cipher: RwLock::new(None),
            key: RwLock::new(None),
            db,
        }
    }

    /// Load a 32-byte master key into memory, unlocking vault operations.
    pub fn unlock_with_key(&self, key: [u8; 32]) {
        if let Ok(mut guard) = self.cipher.write() {
            *guard = Some(cipher_from_key(&key));
        }
        if let Ok(mut guard) = self.key.write() {
            *guard = Some(key);
        }
    }

    /// Clear the in-memory cipher, locking vault encryption/decryption operations.
    pub fn lock(&self) {
        if let Ok(mut guard) = self.cipher.write() {
            *guard = None;
        }
        if let Ok(mut guard) = self.key.write() {
            // Overwrite before dropping so the key does not linger in freed memory.
            if let Some(k) = guard.as_mut() {
                *k = [0u8; 32];
            }
            *guard = None;
        }
    }

    /// Check whether the vault cipher is currently loaded in memory.
    pub fn is_unlocked(&self) -> bool {
        self.cipher
            .read()
            .map(|g| g.is_some())
            .unwrap_or(false)
    }

    /// Current master key, if unlocked. Used by migration / re-keying only.
    pub fn current_key(&self) -> Option<[u8; 32]> {
        self.key.read().ok().and_then(|g| *g)
    }

    fn with_cipher<F, R>(&self, f: F) -> Result<R>
    where
        F: FnOnce(&ChaCha20Poly1305) -> Result<R>,
    {
        let guard = self
            .cipher
            .read()
            .map_err(|e| SnapSaveError::Vault(e.to_string()))?;
        let cipher = guard
            .as_ref()
            .ok_or_else(|| {
                SnapSaveError::Vault(
                    "Vault is locked — unlock it first (it auto-locks after a period of inactivity)".into(),
                )
            })?;
        f(cipher)
    }

    /// Encrypt a file and store it in `vault_dir`.
    ///
    /// Container format (v3): `SVL2` ‖ u64 plaintext length ‖ per chunk:
    /// nonce (12 B) ‖ ciphertext+tag, with the chunk index as AAD.
    ///
    /// Returns the [`VaultEntry`] metadata that was also inserted into the DB.
    pub fn encrypt_file(
        &self,
        source_path: &Path,
        vault_dir: &Path,
        media_type: MediaType,
        thumbnail: Option<String>,
    ) -> Result<VaultEntry> {
        let original_name = source_path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "unknown".into());
        self.encrypt_file_named(source_path, vault_dir, media_type, thumbnail, &original_name)
    }

    /// Encrypt a file and store it in `vault_dir` under an explicit display name.
    pub fn encrypt_file_named(
        &self,
        source_path: &Path,
        vault_dir: &Path,
        media_type: MediaType,
        thumbnail: Option<String>,
        original_name: &str,
    ) -> Result<VaultEntry> {
        fs::create_dir_all(vault_dir).map_err(|e| SnapSaveError::Vault(e.to_string()))?;

        let file_size = fs::metadata(source_path)
            .map_err(|e| SnapSaveError::Vault(e.to_string()))?
            .len();

        let encrypted_filename = Uuid::new_v4().to_string();
        let encrypted_path = vault_dir.join(&encrypted_filename);

        self.with_cipher(|_| {
            let key = self
                .current_key()
                .ok_or_else(|| SnapSaveError::Vault("Vault is locked. Unlock with PIN first.".into()))?;
            encrypt_file_with_key(source_path, &encrypted_path, &key)
        })?;

        let entry = VaultEntry {
            id: Uuid::new_v4().to_string(),
            original_name: original_name.to_string(),
            encrypted_path: encrypted_path.to_string_lossy().into_owned(),
            media_type,
            file_size,
            thumbnail,
            added_at: Utc::now(),
        };

        self.db.insert_vault_entry(&entry)?;

        Ok(entry)
    }

    /// Decrypt a vault file back to `output_path`.
    pub fn decrypt_file(&self, entry: &VaultEntry, output_path: &Path) -> Result<()> {
        self.with_cipher(|_| {
            let key = self
                .current_key()
                .ok_or_else(|| SnapSaveError::Vault("Vault is locked. Unlock with PIN first.".into()))?;
            decrypt_file_with_key(Path::new(&entry.encrypted_path), output_path, &key)
        })
    }

    /// Decrypt a vault entry directly into memory without writing plaintext to disk.
    pub fn decrypt_to_bytes(&self, entry: &VaultEntry) -> Result<Vec<u8>> {
        self.with_cipher(|_| {
            let key = self
                .current_key()
                .ok_or_else(|| SnapSaveError::Vault("Vault is locked. Unlock with PIN first.".into()))?;
            decrypt_to_bytes_with_key(Path::new(&entry.encrypted_path), &key)
        })
    }

    /// Remove a vault entry: securely delete the encrypted file on disk and remove the DB record.
    pub fn delete_entry(&self, id: &str) -> Result<()> {
        if let Some(entry) = self.db.get_vault_entry(id)? {
            let path = PathBuf::from(&entry.encrypted_path);
            if path.exists() {
                let _ = secure_delete_file(&path);
            }
            self.db.delete_vault_entry(id)?;
        }
        Ok(())
    }

    /// List all vault entries from the DB.
    pub fn list_entries(&self) -> Result<Vec<VaultEntry>> {
        self.db.list_vault_entries()
    }

    /// Insert an imported vault entry record into the DB.
    pub fn register_imported_entry(&self, entry: &VaultEntry) -> Result<()> {
        self.db.insert_vault_entry(entry)
    }
}

/// Read up to `buf.len()` bytes from `reader`, returning how many were read.
/// Unlike `read_exact`, this does *not* error on a short read.
fn read_up_to(reader: &mut impl Read, buf: &mut [u8]) -> Result<usize> {
    let mut total = 0;
    while total < buf.len() {
        match reader.read(&mut buf[total..]) {
            Ok(0) => break,
            Ok(n) => total += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(SnapSaveError::Vault(e.to_string())),
        }
    }
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_argon2id_wrap_and_unwrap() {
        let salt = random_bytes::<16>();
        let kek = derive_key_argon2id("123456", &salt).unwrap();
        let master = random_bytes::<32>();
        let (ct, nonce) = wrap_master_key(&master, &kek).unwrap();
        let unwrapped = unwrap_master_key(&ct, &nonce, &kek).unwrap();
        assert_eq!(master, unwrapped);

        let wrong_kek = derive_key_argon2id("654321", &salt).unwrap();
        assert!(unwrap_master_key(&ct, &nonce, &wrong_kek).is_err());
    }

    #[test]
    fn test_vault_lock_unlock_and_secure_delete() {
        let db = Arc::new(Database::in_memory().unwrap());
        let vault = VaultManager::new_locked(Arc::clone(&db));
        assert!(!vault.is_unlocked());

        let tmp = std::env::temp_dir().join(format!("silk_test_{}", Uuid::new_v4()));
        fs::create_dir_all(&tmp).unwrap();
        let src = tmp.join("secret.bin");
        fs::write(&src, b"top-secret-media-payload").unwrap();

        // Fails while locked
        assert!(vault.encrypt_file(&src, &tmp.join("vault"), MediaType::Video, None).is_err());

        // Unlock and roundtrip
        let key = random_bytes::<32>();
        vault.unlock_with_key(key);
        assert!(vault.is_unlocked());
        let entry = vault.encrypt_file(&src, &tmp.join("vault"), MediaType::Video, None).unwrap();

        let restored = tmp.join("restored.bin");
        vault.decrypt_file(&entry, &restored).unwrap();
        assert_eq!(fs::read(&restored).unwrap(), b"top-secret-media-payload");

        vault.lock();
        assert!(!vault.is_unlocked());
        assert!(vault.decrypt_file(&entry, &restored).is_err());

        secure_delete_file(&src).unwrap();
        assert!(!src.exists());
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_multi_chunk_roundtrip_and_truncation_detection() {
        let tmp = std::env::temp_dir().join(format!("silk_multi_{}", Uuid::new_v4()));
        fs::create_dir_all(&tmp).unwrap();

        // 2.5 MiB => three chunks, the last one short.
        let payload: Vec<u8> = (0..(CHUNK_SIZE * 2 + CHUNK_SIZE / 2))
            .map(|i| (i % 251) as u8)
            .collect();
        let src = tmp.join("big.bin");
        fs::write(&src, &payload).unwrap();

        let key = random_bytes::<32>();
        let enc = tmp.join("big.svl");
        encrypt_file_with_key(&src, &enc, &key).unwrap();

        let out = tmp.join("big.out");
        decrypt_file_with_key(&enc, &out, &key).unwrap();
        assert_eq!(fs::read(&out).unwrap(), payload);

        // Dropping the final chunk must be detected by the length check, not silently
        // accepted as a shorter but "valid" file.
        let raw = fs::read(&enc).unwrap();
        let last_chunk = NONCE_LEN + CHUNK_SIZE / 2 + TAG_LEN;
        fs::write(&enc, &raw[..raw.len() - last_chunk]).unwrap();
        let truncated = tmp.join("big.trunc");
        let err = decrypt_file_with_key(&enc, &truncated, &key).unwrap_err();
        assert!(err.to_string().contains("truncated"), "got: {}", err);
        assert!(!truncated.exists());

        // Wrong key must fail authentication.
        let wrong = random_bytes::<32>();
        assert!(decrypt_file_with_key(&enc, &tmp.join("nope"), &wrong).is_err());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_legacy_v2_container_still_reads() {
        let tmp = std::env::temp_dir().join(format!("silk_v2_{}", Uuid::new_v4()));
        fs::create_dir_all(&tmp).unwrap();

        let key = random_bytes::<32>();
        let cipher = cipher_from_key(&key);
        let payload = b"legacy v2 payload";

        // Hand-build a v2 (SVLT) container: magic, then nonce + ciphertext per chunk.
        let mut blob = Vec::new();
        blob.extend_from_slice(VAULT_MAGIC_V2);
        let nonce_bytes = random_bytes::<12>();
        let ct = cipher
            .encrypt(&Nonce::from(nonce_bytes), payload.as_slice())
            .unwrap();
        blob.extend_from_slice(&nonce_bytes);
        blob.extend_from_slice(&ct);

        let enc = tmp.join("legacy.svl");
        fs::write(&enc, &blob).unwrap();

        let out = tmp.join("legacy.out");
        decrypt_file_with_key(&enc, &out, &key).unwrap();
        assert_eq!(fs::read(&out).unwrap(), payload.as_slice());

        let _ = fs::remove_dir_all(&tmp);
    }
}

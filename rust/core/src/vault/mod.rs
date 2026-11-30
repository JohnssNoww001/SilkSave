use std::fs::{self, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::{
    aead::{rand_core::RngCore, Aead, KeyInit, OsRng},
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

/// Magic header written at the start of every vault file so we can detect format
/// changes in the future.
const VAULT_MAGIC: &[u8; 4] = b"SVLT";

/// Derive a 32-byte key from a secret (PIN or recovery key) and 16-byte salt using Argon2id.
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
pub fn secure_delete_file(path: &Path) -> Result<()> {
    if !path.exists() {
        return Ok(());
    }
    let len = fs::metadata(path)
        .map_err(|e| SnapSaveError::Vault(e.to_string()))?
        .len();
    if len > 0 {
        if let Ok(mut file) = OpenOptions::new().write(true).open(path) {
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
    fs::remove_file(path).map_err(|e| SnapSaveError::Vault(e.to_string()))
}

/// Manages encrypted file storage (the "Vault").
///
/// The 32-byte symmetric key is supplied externally or unwrapped via Argon2id on unlock.
/// `VaultManager` never persists the plaintext key — it lives only in memory while unlocked.
pub struct VaultManager {
    cipher: RwLock<Option<ChaCha20Poly1305>>,
    db: Arc<Database>,
}

impl VaultManager {
    /// Create a new unlocked vault manager with the given 32-byte key.
    pub fn new(key: [u8; 32], db: Arc<Database>) -> Self {
        let cipher = ChaCha20Poly1305::new_from_slice(&key)
            .expect("32-byte key is always valid for ChaCha20Poly1305");
        Self {
            cipher: RwLock::new(Some(cipher)),
            db,
        }
    }

    /// Create a vault manager that starts locked until `unlock_with_key` is called.
    pub fn new_locked(db: Arc<Database>) -> Self {
        Self {
            cipher: RwLock::new(None),
            db,
        }
    }

    /// Load a 32-byte master key into memory, unlocking vault operations.
    pub fn unlock_with_key(&self, key: [u8; 32]) {
        let cipher = ChaCha20Poly1305::new_from_slice(&key)
            .expect("32-byte key is always valid for ChaCha20Poly1305");
        if let Ok(mut guard) = self.cipher.write() {
            *guard = Some(cipher);
        }
    }

    /// Clear the in-memory cipher, locking vault encryption/decryption operations.
    pub fn lock(&self) {
        if let Ok(mut guard) = self.cipher.write() {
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
            .ok_or_else(|| SnapSaveError::Vault("Vault is locked. Unlock with PIN first.".into()))?;
        f(cipher)
    }

    /// Encrypt a file and store it in `vault_dir`.
    ///
    /// File format (per file):
    ///   `SVLT` (4 B magic) ‖ for each chunk: nonce (12 B) ‖ ciphertext+tag
    ///
    /// Returns the [`VaultEntry`] metadata that was also inserted into the DB.
    pub fn encrypt_file(
        &self,
        source_path: &Path,
        vault_dir: &Path,
        media_type: MediaType,
        thumbnail: Option<String>,
    ) -> Result<VaultEntry> {
        // Ensure vault directory exists.
        fs::create_dir_all(vault_dir).map_err(|e| SnapSaveError::Vault(e.to_string()))?;

        let original_name = source_path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "unknown".into());

        let file_size = fs::metadata(source_path)
            .map_err(|e| SnapSaveError::Vault(e.to_string()))?
            .len();

        // Random filename inside the vault directory.
        let encrypted_filename = Uuid::new_v4().to_string();
        let encrypted_path = vault_dir.join(&encrypted_filename);

        self.with_cipher(|cipher| {
            let mut reader =
                fs::File::open(source_path).map_err(|e| SnapSaveError::Vault(e.to_string()))?;
            let mut writer = fs::File::create(&encrypted_path)
                .map_err(|e| SnapSaveError::Vault(e.to_string()))?;

            writer
                .write_all(VAULT_MAGIC)
                .map_err(|e| SnapSaveError::Vault(e.to_string()))?;

            let mut buf = vec![0u8; CHUNK_SIZE];
            loop {
                let n = reader
                    .read(&mut buf)
                    .map_err(|e| SnapSaveError::Vault(e.to_string()))?;
                if n == 0 {
                    break;
                }

                let mut nonce_bytes = [0u8; NONCE_LEN];
                OsRng.fill_bytes(&mut nonce_bytes);
                let nonce = Nonce::from(nonce_bytes);

                let ciphertext = cipher
                    .encrypt(&nonce, &buf[..n])
                    .map_err(|e| SnapSaveError::Vault(e.to_string()))?;

                writer
                    .write_all(&nonce_bytes)
                    .map_err(|e| SnapSaveError::Vault(e.to_string()))?;
                writer
                    .write_all(&ciphertext)
                    .map_err(|e| SnapSaveError::Vault(e.to_string()))?;
            }

            writer
                .flush()
                .map_err(|e| SnapSaveError::Vault(e.to_string()))?;
            Ok(())
        })?;

        let entry = VaultEntry {
            id: Uuid::new_v4().to_string(),
            original_name,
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
    pub fn decrypt_file(
        &self,
        entry: &VaultEntry,
        output_path: &Path,
    ) -> Result<()> {
        self.with_cipher(|cipher| {
            let encrypted_path = Path::new(&entry.encrypted_path);
            let mut reader = fs::File::open(encrypted_path)
                .map_err(|e| SnapSaveError::Vault(e.to_string()))?;

            // Verify magic header.
            let mut magic = [0u8; 4];
            reader
                .read_exact(&mut magic)
                .map_err(|e| SnapSaveError::Vault(e.to_string()))?;
            if &magic != VAULT_MAGIC {
                return Err(SnapSaveError::Vault("invalid vault file header".into()));
            }

            // Create parent directory if needed.
            if let Some(parent) = output_path.parent() {
                fs::create_dir_all(parent).map_err(|e| SnapSaveError::Vault(e.to_string()))?;
            }

            let mut writer = fs::File::create(output_path)
                .map_err(|e| SnapSaveError::Vault(e.to_string()))?;

            let cipher_chunk_max = CHUNK_SIZE + TAG_LEN;
            let mut nonce_buf = [0u8; NONCE_LEN];
            let mut cipher_buf = vec![0u8; cipher_chunk_max];

            loop {
                match reader.read_exact(&mut nonce_buf) {
                    Ok(()) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
                    Err(e) => return Err(SnapSaveError::Vault(e.to_string())),
                }

                let nonce = Nonce::from(nonce_buf);

                let bytes_read = read_up_to(&mut reader, &mut cipher_buf)?;
                if bytes_read == 0 {
                    return Err(SnapSaveError::Vault(
                        "truncated vault file: nonce without ciphertext".into(),
                    ));
                }

                let plaintext = cipher
                    .decrypt(&nonce, &cipher_buf[..bytes_read])
                    .map_err(|e| SnapSaveError::Vault(e.to_string()))?;

                writer
                    .write_all(&plaintext)
                    .map_err(|e| SnapSaveError::Vault(e.to_string()))?;
            }

            writer
                .flush()
                .map_err(|e| SnapSaveError::Vault(e.to_string()))?;
            Ok(())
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
}

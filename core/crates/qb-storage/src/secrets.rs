//! Self-contained, zero-OS-dependency AES-256-GCM local secret vault (`secrets.qbvault`).
//!
//! Eliminates reliance on Apple Keychain, Windows Credential Manager, or Linux `libsecret`.
//! Each secret entry `(namespace, account) -> plaintext` is encrypted with a fresh 96-bit
//! CSPRNG nonce under a `0600` 256-bit local master key (`vault.key`), authenticated with AAD
//! `qrybase-secret-v1:<namespace>:<account>`, and persisted atomically via `0600` + `fsync` + `rename`.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use aws_lc_rs::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use aws_lc_rs::rand::{SecureRandom, SystemRandom};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use qb_core::{ErrorCode, QbError, QbResult};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::atomic_write_0600;

const SECRET_VAULT_FORMAT_VERSION: u32 = 1;
const SECRET_AAD_PREFIX: &str = "qrybase-secret-v1";

#[derive(Debug, Clone, Serialize, Deserialize)]
struct EncryptedSecretEntry {
    nonce_b64: String,
    ciphertext_b64: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct EncryptedSecretFile {
    version: u32,
    cipher: String,
    entries: BTreeMap<String, EncryptedSecretEntry>,
}

impl Default for EncryptedSecretFile {
    fn default() -> Self {
        Self {
            version: SECRET_VAULT_FORMAT_VERSION,
            cipher: "aes-256-gcm".to_owned(),
            entries: BTreeMap::new(),
        }
    }
}

fn secret_lock() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

/// Resolves QryBase's default local secret vault directory (`~/.config/qrybase` on macOS/Linux,
/// `%LOCALAPPDATA%\QryBase` on Windows, or `QRYBASE_SECRET_VAULT_DIR` override when set).
pub fn default_secret_vault_dir() -> QbResult<PathBuf> {
    if let Some(override_dir) = std::env::var_os("QRYBASE_SECRET_VAULT_DIR")
        && !override_dir.is_empty()
    {
        return Ok(PathBuf::from(override_dir));
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(local_app_data) = std::env::var_os("LOCALAPPDATA")
            && !local_app_data.is_empty()
        {
            return Ok(PathBuf::from(local_app_data).join("QryBase"));
        }
    }
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME")
        && !xdg.is_empty()
    {
        return Ok(PathBuf::from(xdg).join("qrybase"));
    }
    if let Some(home) = std::env::var_os("HOME")
        && !home.is_empty()
    {
        return Ok(PathBuf::from(home).join(".config").join("qrybase"));
    }
    if let Some(profile) = std::env::var_os("USERPROFILE")
        && !profile.is_empty()
    {
        return Ok(PathBuf::from(profile).join(".config").join("qrybase"));
    }
    Err(QbError::new(
        ErrorCode::StorageFailed,
        "unable to determine local QryBase secret vault directory",
    ))
}

/// Returns the encrypted secrets file path (`secrets.qbvault`) inside `vault_dir`.
pub fn secret_vault_path(vault_dir: &Path) -> PathBuf {
    vault_dir.join("secrets.qbvault")
}

/// Returns the `0600` 256-bit local master key file path (`vault.key`) inside `vault_dir`.
pub fn secret_master_key_path(vault_dir: &Path) -> PathBuf {
    vault_dir.join("vault.key")
}

fn composite_key(namespace: &str, account: &str) -> QbResult<String> {
    let ns = namespace.trim();
    let acct = account.trim();
    if ns.is_empty() || acct.is_empty() {
        return Err(QbError::new(
            ErrorCode::InvalidArgument,
            "secret namespace and account must be non-empty",
        ));
    }
    Ok(format!("{ns}:{acct}"))
}

fn load_or_create_master_key(vault_dir: &Path) -> QbResult<Zeroizing<[u8; 32]>> {
    let key_path = secret_master_key_path(vault_dir);
    if key_path.exists() {
        let raw = Zeroizing::new(fs::read_to_string(&key_path).map_err(|e| {
            QbError::new(
                ErrorCode::StorageFailed,
                format!("failed to read local vault master key: {e}"),
            )
        })?);
        let decoded = Zeroizing::new(STANDARD.decode(raw.trim()).map_err(|e| {
            QbError::new(
                ErrorCode::CryptoFailed,
                format!("corrupted local vault master key encoding: {e}"),
            )
        })?);
        if decoded.len() != 32 {
            return Err(QbError::new(
                ErrorCode::CryptoFailed,
                "local vault master key must be 32 bytes",
            ));
        }
        let mut key = Zeroizing::new([0u8; 32]);
        key.copy_from_slice(&decoded);
        return Ok(key);
    }

    let rng = SystemRandom::new();
    let mut key = Zeroizing::new([0u8; 32]);
    rng.fill(key.as_mut()).map_err(|_| {
        QbError::new(
            ErrorCode::CryptoFailed,
            "CSPRNG failed while creating local vault master key",
        )
    })?;
    let encoded = Zeroizing::new(STANDARD.encode(key.as_ref()));
    atomic_write_0600(&key_path, encoded.as_bytes())?;
    Ok(key)
}

fn load_secret_file(path: &Path) -> QbResult<EncryptedSecretFile> {
    if !path.exists() {
        return Ok(EncryptedSecretFile::default());
    }
    let raw = fs::read(path).map_err(|e| {
        QbError::new(
            ErrorCode::StorageFailed,
            format!("failed to read secrets.qbvault: {e}"),
        )
    })?;
    serde_json::from_slice(&raw).map_err(|e| {
        QbError::new(
            ErrorCode::StorageFailed,
            format!("failed to parse secrets.qbvault: {e}"),
        )
    })
}

fn save_secret_file(path: &Path, file: &EncryptedSecretFile) -> QbResult<()> {
    let bytes = serde_json::to_vec_pretty(file).map_err(|e| {
        QbError::new(
            ErrorCode::StorageFailed,
            format!("failed to serialize secrets.qbvault: {e}"),
        )
    })?;
    atomic_write_0600(path, &bytes)
}

fn seal_entry(key_bytes: &[u8; 32], id: &str, plaintext: &str) -> QbResult<EncryptedSecretEntry> {
    let unbound = UnboundKey::new(&AES_256_GCM, key_bytes)
        .map_err(|_| QbError::new(ErrorCode::CryptoFailed, "invalid AES-256-GCM key"))?;
    let key = LessSafeKey::new(unbound);
    let mut nonce_bytes = [0u8; 12];
    SystemRandom::new()
        .fill(&mut nonce_bytes)
        .map_err(|_| QbError::new(ErrorCode::CryptoFailed, "CSPRNG nonce generation failed"))?;
    let nonce = Nonce::assume_unique_for_key(nonce_bytes);
    let aad_str = format!("{SECRET_AAD_PREFIX}:{id}");
    let mut buf = Zeroizing::new(plaintext.as_bytes().to_vec());
    key.seal_in_place_append_tag(nonce, Aad::from(aad_str.as_bytes()), &mut *buf)
        .map_err(|_| QbError::new(ErrorCode::CryptoFailed, "AES-256-GCM seal failed"))?;
    Ok(EncryptedSecretEntry {
        nonce_b64: STANDARD.encode(nonce_bytes),
        ciphertext_b64: STANDARD.encode(buf.as_slice()),
    })
}

fn open_entry(
    key_bytes: &[u8; 32],
    id: &str,
    entry: &EncryptedSecretEntry,
) -> QbResult<Zeroizing<String>> {
    let unbound = UnboundKey::new(&AES_256_GCM, key_bytes)
        .map_err(|_| QbError::new(ErrorCode::CryptoFailed, "invalid AES-256-GCM key"))?;
    let key = LessSafeKey::new(unbound);
    let nonce_vec = STANDARD
        .decode(&entry.nonce_b64)
        .map_err(|_| QbError::new(ErrorCode::CryptoFailed, "invalid secret nonce"))?;
    let nonce_arr: [u8; 12] = nonce_vec
        .try_into()
        .map_err(|_| QbError::new(ErrorCode::CryptoFailed, "secret nonce must be 12 bytes"))?;
    let nonce = Nonce::assume_unique_for_key(nonce_arr);
    let mut ct = Zeroizing::new(
        STANDARD
            .decode(&entry.ciphertext_b64)
            .map_err(|_| QbError::new(ErrorCode::CryptoFailed, "invalid secret ciphertext"))?,
    );
    let aad_str = format!("{SECRET_AAD_PREFIX}:{id}");
    let pt = key
        .open_in_place(nonce, Aad::from(aad_str.as_bytes()), &mut ct)
        .map_err(|_| {
            QbError::new(
                ErrorCode::CryptoFailed,
                "secret authentication tag verification failed",
            )
        })?;
    let text = String::from_utf8(pt.to_vec()).map_err(|_| {
        QbError::new(
            ErrorCode::CryptoFailed,
            "decrypted secret is not valid UTF-8",
        )
    })?;
    Ok(Zeroizing::new(text))
}

/// Encrypts and atomically stores a secret under `(namespace, account)` in QryBase's
/// self-contained AES-256-GCM `secrets.qbvault` store inside `vault_dir`.
pub fn save_local_secret(
    vault_dir: &Path,
    namespace: &str,
    account: &str,
    value: &str,
) -> QbResult<()> {
    let id = composite_key(namespace, account)?;
    let _guard = secret_lock()
        .lock()
        .map_err(|_| QbError::new(ErrorCode::StorageFailed, "secret vault lock poisoned"))?;
    let key = load_or_create_master_key(vault_dir)?;
    let sec_path = secret_vault_path(vault_dir);
    let mut doc = load_secret_file(&sec_path)?;
    let sealed = seal_entry(&key, &id, value)?;
    doc.entries.insert(id, sealed);
    save_secret_file(&sec_path, &doc)
}

/// Decrypts and returns a secret from QryBase's self-contained `secrets.qbvault` store,
/// returning `Ok(None)` if no entry exists for `(namespace, account)`.
pub fn load_local_secret(
    vault_dir: &Path,
    namespace: &str,
    account: &str,
) -> QbResult<Option<Zeroizing<String>>> {
    let id = composite_key(namespace, account)?;
    let _guard = secret_lock()
        .lock()
        .map_err(|_| QbError::new(ErrorCode::StorageFailed, "secret vault lock poisoned"))?;
    let sec_path = secret_vault_path(vault_dir);
    if !sec_path.exists() {
        return Ok(None);
    }
    let key_path = secret_master_key_path(vault_dir);
    if !key_path.exists() {
        return Ok(None);
    }
    let key = load_or_create_master_key(vault_dir)?;
    let doc = load_secret_file(&sec_path)?;
    let Some(entry) = doc.entries.get(&id) else {
        return Ok(None);
    };
    open_entry(&key, &id, entry).map(Some)
}

/// Deletes a secret entry from QryBase's self-contained `secrets.qbvault` store.
pub fn delete_local_secret(vault_dir: &Path, namespace: &str, account: &str) -> QbResult<()> {
    let id = composite_key(namespace, account)?;
    let _guard = secret_lock()
        .lock()
        .map_err(|_| QbError::new(ErrorCode::StorageFailed, "secret vault lock poisoned"))?;
    let sec_path = secret_vault_path(vault_dir);
    if !sec_path.exists() {
        return Ok(());
    }
    let mut doc = load_secret_file(&sec_path)?;
    if doc.entries.remove(&id).is_some() {
        save_secret_file(&sec_path, &doc)?;
    }
    Ok(())
}

/// Lists all stored account identifiers in `namespace` inside `secrets.qbvault` (never returns secret values).
pub fn list_local_secret_accounts(vault_dir: &Path, namespace: &str) -> QbResult<Vec<String>> {
    let ns = namespace.trim();
    if ns.is_empty() {
        return Err(QbError::new(
            ErrorCode::InvalidArgument,
            "secret namespace must be non-empty",
        ));
    }
    let _guard = secret_lock()
        .lock()
        .map_err(|_| QbError::new(ErrorCode::StorageFailed, "secret vault lock poisoned"))?;
    let sec_path = secret_vault_path(vault_dir);
    if !sec_path.exists() {
        return Ok(Vec::new());
    }
    let doc = load_secret_file(&sec_path)?;
    let prefix = format!("{ns}:");
    Ok(doc
        .entries
        .keys()
        .filter_map(|k| k.strip_prefix(&prefix).map(str::to_owned))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aes_gcm_qrybase_secret_vault_roundtrips_lists_deletes_and_rejects_tamper()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();

        assert!(load_local_secret(root, "connections", "conn-1")?.is_none());

        save_local_secret(root, "connections", "conn-1", "pg-super-secret!")?;
        save_local_secret(
            root,
            "cloudsync",
            "bearer:https://api.qrybase.dev",
            "tok_abc",
        )?;

        let loaded = load_local_secret(root, "connections", "conn-1")?;
        assert_eq!(
            loaded.as_deref().map(String::as_str),
            Some("pg-super-secret!")
        );

        // Raw encrypted vault file must never contain plaintext secrets.
        let raw = fs::read_to_string(secret_vault_path(root))?;
        assert!(!raw.contains("pg-super-secret!"));
        assert!(!raw.contains("tok_abc"));

        let conn_accounts = list_local_secret_accounts(root, "connections")?;
        assert_eq!(conn_accounts, vec!["conn-1".to_owned()]);

        // Swapping ciphertext across accounts must fail AAD authentication.
        let mut doc = load_secret_file(&secret_vault_path(root))?;
        let Some(c1) = doc.entries.get("connections:conn-1").cloned() else {
            return Err("expected conn-1 entry".into());
        };
        doc.entries.insert("connections:conn-2".to_owned(), c1);
        save_secret_file(&secret_vault_path(root), &doc)?;
        assert!(load_local_secret(root, "connections", "conn-2").is_err());

        delete_local_secret(root, "connections", "conn-1")?;
        assert!(load_local_secret(root, "connections", "conn-1")?.is_none());
        Ok(())
    }
}

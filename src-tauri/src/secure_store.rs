use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use serde::de::DeserializeOwned;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

const MAGIC: &[u8; 8] = b"BLE_SDAT";
const HEADER_LEN: usize = 8 + 12 + 32; // magic + nonce + sha256(plaintext)
const SEED_MATERIAL: &str = "ble-secure-store-v1-com.ble.app-gaurav-patil-2026";
static NONCE_SEQ: AtomicU64 = AtomicU64::new(1);

pub fn state_dir(data_dir: &Path) -> PathBuf {
    data_dir.join(".sys")
}

#[cfg(target_os = "windows")]
pub fn hide_system_path(path: &Path) {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        SetFileAttributesW, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_SYSTEM,
    };

    let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    wide.push(0);
    unsafe {
        let _ = SetFileAttributesW(wide.as_ptr(), FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM);
    }
}

#[cfg(not(target_os = "windows"))]
pub fn hide_system_path(_path: &Path) {}

pub fn ensure_state_dir(data_dir: &Path) -> PathBuf {
    let dir = state_dir(data_dir);
    let _ = std::fs::create_dir_all(&dir);
    hide_system_path(&dir);
    dir
}

pub fn state_file(data_dir: &Path, name: &str) -> PathBuf {
    state_dir(data_dir).join(name)
}

fn derive_key(label: &str) -> [u8; 32] {
    let comp = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "BLE-PC".to_string());
    let mut hasher = Sha256::new();
    hasher.update(SEED_MATERIAL.as_bytes());
    hasher.update(comp.as_bytes());
    hasher.update(label.as_bytes());
    hasher.finalize().into()
}

pub fn write_encrypted_bytes(data_dir: &Path, name: &str, plaintext: &[u8]) -> Result<(), String> {
    let dir = ensure_state_dir(data_dir);
    let target = dir.join(name);
    let tmp = dir.join(format!("{}.tmp", name));

    let key = derive_key(name);
    let cipher = Aes256Gcm::new_from_slice(&key).map_err(|e| format!("Key error: {}", e))?;

    let seq = NONCE_SEQ.fetch_add(1, Ordering::Relaxed);
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64;

    let mut n_hasher = Sha256::new();
    n_hasher.update(ts.to_le_bytes());
    n_hasher.update(seq.to_le_bytes());
    n_hasher.update(std::process::id().to_le_bytes());
    let n_digest = n_hasher.finalize();
    let nonce_bytes: [u8; 12] = n_digest[..12].try_into().unwrap_or([0u8; 12]);
    let nonce = Nonce::from_slice(&nonce_bytes);

    let ciphertext = cipher
        .encrypt(nonce, plaintext)
        .map_err(|e| format!("Encrypt error: {}", e))?;

    let mut p_hasher = Sha256::new();
    p_hasher.update(plaintext);
    let p_hash: [u8; 32] = p_hasher.finalize().into();

    let mut out = Vec::with_capacity(HEADER_LEN + ciphertext.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&nonce_bytes);
    out.extend_from_slice(&p_hash);
    out.extend_from_slice(&ciphertext);

    std::fs::write(&tmp, &out).map_err(|e| format!("Write {} failed: {}", tmp.display(), e))?;
    let _ = std::fs::rename(&tmp, &target).or_else(|_| {
        std::fs::copy(&tmp, &target)?;
        let _ = std::fs::remove_file(&tmp);
        Ok::<(), std::io::Error>(())
    });
    hide_system_path(&target);
    Ok(())
}

pub fn read_encrypted_bytes(
    data_dir: &Path,
    name: &str,
    legacy_fallback: Option<&str>,
) -> Option<Vec<u8>> {
    let target = state_file(data_dir, name);
    if let Ok(raw) = std::fs::read(&target)
        && raw.len() >= HEADER_LEN
        && &raw[..8] == MAGIC
    {
        let nonce_bytes = &raw[8..20];
        let expected_hash = &raw[20..52];
        let ciphertext = &raw[52..];

        let key = derive_key(name);
        if let Ok(cipher) = Aes256Gcm::new_from_slice(&key)
            && let Ok(plaintext) = cipher.decrypt(Nonce::from_slice(nonce_bytes), ciphertext)
        {
            let mut h = Sha256::new();
            h.update(&plaintext);
            let actual: [u8; 32] = h.finalize().into();
            if actual == expected_hash {
                return Some(plaintext);
            }
        }
    }

    if let Some(legacy_name) = legacy_fallback {
        let lp = data_dir.join(legacy_name);
        if let Ok(bytes) = std::fs::read(&lp) {
            let _ = write_encrypted_bytes(data_dir, name, &bytes);
            let _ = std::fs::remove_file(&lp);
            return Some(bytes);
        }
    }
    None
}

pub fn write_encrypted_json<T: Serialize>(
    data_dir: &Path,
    name: &str,
    val: &T,
) -> Result<(), String> {
    let bytes = serde_json::to_vec(val).map_err(|e| format!("Serialize error: {}", e))?;
    write_encrypted_bytes(data_dir, name, &bytes)
}

pub fn read_encrypted_json<T: DeserializeOwned>(
    data_dir: &Path,
    name: &str,
    legacy_fallback: Option<&str>,
) -> Option<T> {
    let bytes = read_encrypted_bytes(data_dir, name, legacy_fallback)?;
    serde_json::from_slice(&bytes).ok()
}

pub fn write_encrypted_text(data_dir: &Path, name: &str, text: &str) -> Result<(), String> {
    write_encrypted_bytes(data_dir, name, text.as_bytes())
}

pub fn read_encrypted_text(
    data_dir: &Path,
    name: &str,
    legacy_fallback: Option<&str>,
) -> Option<String> {
    let bytes = read_encrypted_bytes(data_dir, name, legacy_fallback)?;
    String::from_utf8(bytes).ok()
}

pub fn remove_encrypted_file(data_dir: &Path, name: &str, legacy_fallback: Option<&str>) {
    let _ = std::fs::remove_file(state_file(data_dir, name));
    if let Some(leg) = legacy_fallback {
        let _ = std::fs::remove_file(data_dir.join(leg));
    }
}

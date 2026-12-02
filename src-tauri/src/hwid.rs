use crate::secure_store;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::Path;
use std::sync::OnceLock;

static CACHED_HWID: OnceLock<HardwareIdentity> = OnceLock::new();

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HardwareIdentity {
    pub hwid: String,
    pub fingerprint: String,
    pub machine_name: String,
    pub os_arch: String,
    pub cpu_cores: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct HardwareBanStatus {
    pub is_banned: bool,
    pub reason: Option<String>,
    pub banned_at_epoch_ms: Option<u64>,
    pub source: Option<String>, // "ota_manifest" | "remote_directive" | "tamper_guard"
}

fn read_registry_str(root: winreg::HKEY, subkey: &str, value: &str) -> String {
    use winreg::RegKey;
    RegKey::predef(root)
        .open_subkey(subkey)
        .and_then(|k| k.get_value::<String, _>(value))
        .unwrap_or_default()
        .trim()
        .to_string()
}

#[cfg(target_os = "windows")]
fn system_volume_serial() -> u32 {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetVolumeInformationW;

    let sys_drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".to_string());
    let root_path = format!("{}\\", sys_drive.trim_end_matches('\\'));
    let mut wide: Vec<u16> = std::ffi::OsStr::new(&root_path).encode_wide().collect();
    wide.push(0);

    let mut serial: u32 = 0;
    let ok = unsafe {
        GetVolumeInformationW(
            wide.as_ptr(),
            std::ptr::null_mut(),
            0,
            &mut serial,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            0,
        )
    };
    if ok != 0 {
        serial
    } else {
        0
    }
}

#[cfg(not(target_os = "windows"))]
fn system_volume_serial() -> u32 {
    0
}

pub fn get_hardware_identity() -> HardwareIdentity {
    CACHED_HWID
        .get_or_init(|| {
            let machine_guid = read_registry_str(
                winreg::enums::HKEY_LOCAL_MACHINE,
                "SOFTWARE\\Microsoft\\Cryptography",
                "MachineGuid",
            );
            let bios_vendor = read_registry_str(
                winreg::enums::HKEY_LOCAL_MACHINE,
                "HARDWARE\\DESCRIPTION\\System\\BIOS",
                "SystemManufacturer",
            );
            let bios_product = read_registry_str(
                winreg::enums::HKEY_LOCAL_MACHINE,
                "HARDWARE\\DESCRIPTION\\System\\BIOS",
                "SystemProductName",
            );
            let machine_name =
                std::env::var("COMPUTERNAME").unwrap_or_else(|_| "WINDOWS-PC".to_string());
            let os_arch = std::env::consts::ARCH.to_string();
            let cpu_cores = std::thread::available_parallelism()
                .map(|n| n.get() as u32)
                .unwrap_or(1);
            let vol_serial = system_volume_serial();

            let mut hasher = Sha256::new();
            hasher.update(b"BLE-HWID-V1|");
            hasher.update(machine_guid.as_bytes());
            hasher.update(b"|");
            hasher.update(bios_vendor.as_bytes());
            hasher.update(b"|");
            hasher.update(bios_product.as_bytes());
            hasher.update(b"|");
            hasher.update(vol_serial.to_le_bytes());
            hasher.update(b"|");
            hasher.update(os_arch.as_bytes());
            let digest = hasher.finalize();

            let hex_full: String = digest.iter().map(|b| format!("{:02X}", b)).collect();
            let hwid = format!(
                "BLE-{}-{}-{}-{}",
                &hex_full[0..4],
                &hex_full[4..8],
                &hex_full[8..12],
                &hex_full[12..16]
            );

            HardwareIdentity {
                hwid,
                fingerprint: hex_full,
                machine_name,
                os_arch,
                cpu_cores,
            }
        })
        .clone()
}

pub fn get_ban_status_in(data_dir: &Path) -> HardwareBanStatus {
    secure_store::read_encrypted_json::<HardwareBanStatus>(data_dir, "hwid_ban.dat", None)
        .unwrap_or_default()
}

pub fn set_ban_status_in(data_dir: &Path, status: &HardwareBanStatus) -> Result<(), String> {
    secure_store::write_encrypted_json(data_dir, "hwid_ban.dat", status)
}

pub fn matches_this_device(candidate: &str) -> bool {
    let trimmed = candidate.trim();
    if trimmed.is_empty() {
        return false;
    }
    let id = get_hardware_identity();
    trimmed.eq_ignore_ascii_case(&id.hwid) || trimmed.eq_ignore_ascii_case(&id.fingerprint)
}

/// Evaluates whether the global OTA manifest or remote directive bans this machine's HWID.
pub fn sync_ban_from_list(data_dir: &Path, banned_hwids: &[String], reason: Option<&str>, source: &str) -> HardwareBanStatus {
    let mut current = get_ban_status_in(data_dir);
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;

    if banned_hwids.iter().any(|h| matches_this_device(h)) {
        current = HardwareBanStatus {
            is_banned: true,
            reason: Some(
                reason
                    .unwrap_or("Hardware ID revoked by publisher for policy/tampering violation.")
                    .to_string(),
            ),
            banned_at_epoch_ms: Some(current.banned_at_epoch_ms.unwrap_or(now_ms)),
            source: Some(source.to_string()),
        };
        let _ = set_ban_status_in(data_dir, &current);
    } else if current.source.as_deref() == Some("ota_manifest") && source == "ota_manifest" && current.is_banned {
        // Publisher removed HWID from remote ban list -> unban cleanly
        current = HardwareBanStatus::default();
        let _ = set_ban_status_in(data_dir, &current);
    }
    current
}

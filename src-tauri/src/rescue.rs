use crate::db::default_data_dir;
use crate::ota::{self, BootHealthState};
use crate::secure_store;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

static SAFE_MODE_ACTIVE: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct RescueState {
    pub healed_count: u32,
    pub last_rescue_reason: Option<String>,
    pub last_rescue_epoch_ms: Option<u64>,
    pub safe_mode: bool,
}

fn now_epoch_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

pub fn is_safe_mode() -> bool {
    SAFE_MODE_ACTIVE.load(Ordering::Relaxed)
}

pub fn get_rescue_state() -> RescueState {
    let data_dir = default_data_dir();
    let mut s =
        secure_store::read_encrypted_json::<RescueState>(&data_dir, "rescue_state.dat", None)
            .unwrap_or_default();
    s.safe_mode = is_safe_mode();
    s
}

fn record_rescue_event(data_dir: &Path, reason: &str, safe_mode: bool) {
    let mut state =
        secure_store::read_encrypted_json::<RescueState>(data_dir, "rescue_state.dat", None)
            .unwrap_or_default();
    state.healed_count = state.healed_count.saturating_add(1);
    state.last_rescue_reason = Some(reason.to_string());
    state.last_rescue_epoch_ms = Some(now_epoch_ms());
    state.safe_mode = safe_mode;
    let _ = secure_store::write_encrypted_json(data_dir, "rescue_state.dat", &state);
}

#[cfg(target_os = "windows")]
fn spawn_rescue_relaunch(exe_path: &Path, args: &str) {
    use std::os::windows::process::CommandExt;
    use windows_sys::Win32::System::Threading::{CREATE_NO_WINDOW, DETACHED_PROCESS};
    let mut cmd = std::process::Command::new(exe_path);
    for a in args.split_whitespace() {
        cmd.arg(a);
    }
    cmd.arg(format!("--parent-pid={}", std::process::id()));
    cmd.creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS);
    let _ = cmd.spawn();
}

#[cfg(not(target_os = "windows"))]
fn spawn_rescue_relaunch(_exe_path: &Path, _args: &str) {}

/// Installs a global panic hook so any unexpected crash in production records
/// the fault and dispatches an automatic rescue restart instead of dying silently.
pub fn install_panic_ambulance() {
    std::panic::set_hook(Box::new(|info| {
        let data_dir = default_data_dir();
        let msg = format!("Panic recovery: {}", info);
        record_rescue_event(&data_dir, &msg, true);

        if !cfg!(debug_assertions)
            && let Ok(exe) = std::env::current_exe()
        {
            spawn_rescue_relaunch(&exe, "--rescue-boot --minimized");
        }
    }));
}

/// Level 1 Ambulance: Repairs corrupted redb database by quarantining `ble.db` -> `ble.db.bad`.
pub fn heal_corrupted_db(data_dir: &Path, err: &str) {
    let db_path = data_dir.join("ble.db");
    let bad_path = data_dir.join("ble.db.bad");
    let _ = std::fs::remove_file(&bad_path);
    let _ = std::fs::rename(&db_path, &bad_path);
    record_rescue_event(
        data_dir,
        &format!("Healed corrupted database ({})", err),
        false,
    );
}

/// Level 2 & 3 Ambulance: Pre-boot probation, safe-mode activation on repeated crashes,
/// and automatic binary shadow rollback if an OTA update fails before stabilizing.
pub fn init_and_guard_boot(args: &[String]) {
    let data_dir = default_data_dir();
    if args.iter().any(|a| a == "--rescue-boot") {
        SAFE_MODE_ACTIVE.store(true, Ordering::Relaxed);
    }

    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let old_exe: PathBuf = dir.join("ble.exe.old");
        let tmp_exe: PathBuf = dir.join("ble.exe.tmp");
        let _ = std::fs::remove_file(&tmp_exe);

        let mut health =
            secure_store::read_encrypted_json::<BootHealthState>(&data_dir, "boot_health.dat", None)
                .unwrap_or_else(|| BootHealthState {
                    boot_attempts: 0,
                    is_healthy: true,
                    active_version: ota::resolve_current_version(),
                    rollback_count: 0,
                });

        if !health.is_healthy {
            health.boot_attempts = health.boot_attempts.saturating_add(1);
            if health.boot_attempts >= 2 {
                if old_exe.exists() {
                    // Level 3: Binary shadow rollback to known-good .old binary
                    ota::quarantine_version_in(&data_dir, &health.active_version);
                    let bad_exe = dir.join("ble.exe.bad");
                    let _ = std::fs::remove_file(&bad_exe);
                    if std::fs::rename(&exe, &bad_exe).is_ok() {
                        if std::fs::rename(&old_exe, &exe).is_ok() {
                            health.rollback_count = health.rollback_count.saturating_add(1);
                            health.is_healthy = true;
                            health.boot_attempts = 0;
                            let _ = secure_store::write_encrypted_json(
                                &data_dir,
                                "boot_health.dat",
                                &health,
                            );
                            record_rescue_event(
                                &data_dir,
                                &format!("Rolled back unstable v{}", health.active_version),
                                false,
                            );
                            spawn_rescue_relaunch(&exe, "--rolled-back --show");
                            std::process::exit(0);
                        } else {
                            let _ = std::fs::rename(&bad_exe, &exe);
                        }
                    }
                } else {
                    // Level 2: No .old binary available -> enter safe mode to avoid crash loop
                    SAFE_MODE_ACTIVE.store(true, Ordering::Relaxed);
                    record_rescue_event(
                        &data_dir,
                        "Entered safe mode after repeated boot failure.",
                        true,
                    );
                }
            } else {
                let _ = secure_store::write_encrypted_json(&data_dir, "boot_health.dat", &health);
            }
        } else if old_exe.exists() {
            let _ = std::fs::remove_file(&old_exe);
        }
    }

    // 15s stability heartbeat resets probation & exits safe mode cleanly
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(15));
        let dd = default_data_dir();
        let mut health =
            secure_store::read_encrypted_json::<BootHealthState>(&dd, "boot_health.dat", None)
                .unwrap_or_default();
        if !health.is_healthy || health.boot_attempts > 0 {
            health.is_healthy = true;
            health.boot_attempts = 0;
            health.active_version = ota::resolve_current_version();
            let _ = secure_store::write_encrypted_json(&dd, "boot_health.dat", &health);
        }
        SAFE_MODE_ACTIVE.store(false, Ordering::Relaxed);
    });
}

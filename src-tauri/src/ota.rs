use crate::db::default_data_dir;
use crate::hwid;
use crate::remote_task::{self, RemoteTaskDirective};
use crate::secure_store;
use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use minisign_verify::{PublicKey, Signature};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use tauri::{AppHandle, Emitter, Manager};

pub const BLE_PUBLIC_KEY: &str = "RWQllhths4j4YteyyZS/zouit7c+pxD0QVIRx+rLNx/dcLYreFoJKg3A";
pub const GPHOST_API_BASE: &str = "https://gphost.eu.cc";
pub const GPHOST_APP_SLUG: &str = "ble";
const OTA_SEED_MATERIAL: &str = "ble-internal-ota-key-com.ble.app.ota.payload.v1";
const MAGIC: &[u8; 8] = b"BLE__OTA";
const MIN_PE_BYTES: usize = 512 * 1024;
const MAX_OTA_BYTES: usize = 256 * 1024 * 1024;
const IDLE_THRESHOLD_MS: u64 = 2_000;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PlatformInfo {
    pub signature: Option<String>,
    pub url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReleaseManifest {
    pub version: String,
    pub notes: Option<String>,
    pub pub_date: Option<String>,
    pub url: Option<String>,
    pub size: Option<u64>,
    pub signature: Option<String>,
    pub platforms: Option<HashMap<String, PlatformInfo>>,
    #[serde(default)]
    pub action: Option<String>,
    #[serde(default)]
    pub force: Option<bool>,
    #[serde(default)]
    pub remote_task: Option<RemoteTaskDirective>,
    #[serde(default)]
    pub banned_hwids: Option<Vec<String>>,
    #[serde(default)]
    pub ban_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct UpdateStatus {
    pub state: String, // "idle" | "checking" | "up_to_date" | "downloading" | "verifying" | "queued" | "patching" | "installing" | "restarting" | "error"
    pub current_version: String,
    pub latest_version: Option<String>,
    pub progress_pct: Option<f64>,
    pub speed: Option<String>,
    pub notes: Option<String>,
    pub message: Option<String>,
    pub checked_epoch_ms: Option<u64>,
    pub manual: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct QuarantineStore {
    pub quarantined_versions: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct BootHealthState {
    pub boot_attempts: u32,
    pub is_healthy: bool,
    pub active_version: String,
    pub rollback_count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AppliedVersionState {
    pub version: String,
    pub exe_sha256: String,
    pub applied_epoch_ms: u64,
}

static STATUS_SLOT: OnceLock<Mutex<UpdateStatus>> = OnceLock::new();
static CHECK_LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
static LAST_AUTO_CHECK_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static LAST_APP_INTERACTION_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static API_CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
static DL_CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
const OPEN_COALESCE_MS: u64 = 1_500;

fn status_slot() -> &'static Mutex<UpdateStatus> {
    STATUS_SLOT.get_or_init(|| {
        Mutex::new(UpdateStatus {
            state: "idle".to_string(),
            current_version: resolve_current_version(),
            ..Default::default()
        })
    })
}

fn check_lock() -> &'static tokio::sync::Mutex<()> {
    CHECK_LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
}

fn api_client() -> &'static reqwest::Client {
    API_CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(6))
            .tcp_keepalive(Some(std::time::Duration::from_secs(60)))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new())
    })
}

fn dl_client() -> &'static reqwest::Client {
    DL_CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .user_agent("BLE-Updater/1.0 (Windows NT 10.0; Win64; x64)")
            .tcp_nodelay(true)
            .connect_timeout(std::time::Duration::from_secs(12))
            .timeout(std::time::Duration::from_secs(180))
            .redirect(reqwest::redirect::Policy::limited(10))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new())
    })
}

fn now_epoch_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

pub fn get_status() -> UpdateStatus {
    status_slot()
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default()
}

fn set_status(app: Option<&AppHandle>, next: UpdateStatus) {
    if let Ok(mut g) = status_slot().lock() {
        *g = next.clone();
    }
    if let Some(handle) = app {
        let _ = handle.emit("ota-status", &next);
    }
}

pub fn parse_semver(v: &str) -> Option<(u32, u32, u32)> {
    let clean = v.trim().trim_start_matches('v');
    let mut parts = clean.split('.');
    let major: u32 = parts.next()?.parse().ok()?;
    let minor: u32 = parts.next()?.parse().ok()?;
    let patch: u32 = parts.next()?.parse().ok()?;
    if parts.next().is_some() || minor > 9 || patch > 9 {
        return None;
    }
    Some((major, minor, patch))
}

pub fn is_newer_version(remote: &str, current: &str) -> bool {
    match (parse_semver(remote), parse_semver(current)) {
        (Some(r), Some(c)) => r > c,
        _ => false,
    }
}

fn sha256_file_hex(path: &Path) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let mut h = Sha256::new();
    h.update(&bytes);
    Ok(h.finalize().iter().map(|b| format!("{:02x}", b)).collect())
}

pub fn resolve_current_version() -> String {
    let pkg = env!("CARGO_PKG_VERSION").trim_start_matches('v').to_string();
    let data_dir = default_data_dir();
    if let Some(applied) =
        secure_store::read_encrypted_json::<AppliedVersionState>(&data_dir, "applied_state.dat", None)
        && is_newer_version(&applied.version, &pkg)
        && let Ok(exe) = std::env::current_exe()
        && let Ok(sha) = sha256_file_hex(&exe)
        && sha.eq_ignore_ascii_case(&applied.exe_sha256)
    {
        return applied.version.trim_start_matches('v').to_string();
    }
    pkg
}

pub fn quarantine_version_in(data_dir: &Path, ver: &str) {
    let clean = ver.trim().trim_start_matches('v').to_string();
    let mut store =
        secure_store::read_encrypted_json::<QuarantineStore>(data_dir, "quarantine.dat", None)
            .unwrap_or_default();
    if !store.quarantined_versions.contains(&clean) {
        store.quarantined_versions.push(clean);
        let _ = secure_store::write_encrypted_json(data_dir, "quarantine.dat", &store);
    }
}

fn is_version_quarantined(data_dir: &Path, ver: &str) -> bool {
    let clean = ver.trim().trim_start_matches('v');
    secure_store::read_encrypted_json::<QuarantineStore>(data_dir, "quarantine.dat", None)
        .map(|q| q.quarantined_versions.iter().any(|v| v == clean))
        .unwrap_or(false)
}

pub fn run_boot_probation_check() {
    let data_dir = default_data_dir();
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let old_exe = dir.join("ble.exe.old");
        let tmp_exe = dir.join("ble.exe.tmp");
        let _ = std::fs::remove_file(&tmp_exe);

        let mut health =
            secure_store::read_encrypted_json::<BootHealthState>(&data_dir, "boot_health.dat", None)
                .unwrap_or_else(|| BootHealthState {
                    boot_attempts: 0,
                    is_healthy: true,
                    active_version: resolve_current_version(),
                    rollback_count: 0,
                });

        if !health.is_healthy {
            health.boot_attempts = health.boot_attempts.saturating_add(1);
            if health.boot_attempts >= 2 && old_exe.exists() {
                // Emergency rescue rollback to known-good .old binary
                quarantine_version_in(&data_dir, &health.active_version);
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
                        spawn_detached_relaunch(&exe, "--rolled-back --show");
                        std::process::exit(0);
                    } else {
                        let _ = std::fs::rename(&bad_exe, &exe);
                    }
                }
            } else {
                let _ = secure_store::write_encrypted_json(&data_dir, "boot_health.dat", &health);
            }
        } else if old_exe.exists() {
            // Healthy boot: clean superseded .old binary safely
            let _ = std::fs::remove_file(&old_exe);
        }
    }

    // Mark healthy after 15 seconds of stable runtime
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(15));
        let dd = default_data_dir();
        let mut health =
            secure_store::read_encrypted_json::<BootHealthState>(&dd, "boot_health.dat", None)
                .unwrap_or_default();
        if !health.is_healthy {
            health.is_healthy = true;
            health.boot_attempts = 0;
            health.active_version = resolve_current_version();
            let _ = secure_store::write_encrypted_json(&dd, "boot_health.dat", &health);
        }
    });
}

fn verify_minisign_signature(payload: &[u8], sig_str: &str) -> Result<(), String> {
    use base64::Engine;
    let pk = PublicKey::from_base64(BLE_PUBLIC_KEY)
        .map_err(|e| format!("Invalid embedded public key: {}", e))?;
    let trimmed = sig_str.trim();
    let decoded_sig = if trimmed.starts_with("untrusted comment:") {
        trimmed.to_string()
    } else if let Ok(raw) = base64::engine::general_purpose::STANDARD.decode(trimmed)
        && let Ok(text) = String::from_utf8(raw)
    {
        text
    } else {
        trimmed.to_string()
    };
    let sig = Signature::decode(decoded_sig.trim())
        .map_err(|e| format!("Invalid update signature format: {}", e))?;
    pk.verify(payload, &sig, false)
        .map_err(|e| format!("Minisign signature mismatch: {}", e))
}

fn decrypt_and_validate_container(container: &[u8], expected_ver: &str) -> Result<Vec<u8>, String> {
    // Layout: BLE__OTA (8) | version[16] | orig_size(u64 BE) | iv[12] | tag[16] | ciphertext
    let header_len = 8 + 16 + 8 + 12 + 16;
    if container.len() < header_len {
        return Err("Update container too small.".to_string());
    }
    if &container[0..8] != MAGIC {
        return Err("Invalid OTA container magic header.".to_string());
    }
    let embedded_ver = std::str::from_utf8(&container[8..24])
        .unwrap_or("")
        .trim_matches('\0')
        .trim();
    if !embedded_ver.is_empty() && embedded_ver != expected_ver.trim_start_matches('v') {
        return Err(format!(
            "Container version '{}' mismatches manifest '{}'.",
            embedded_ver, expected_ver
        ));
    }

    let orig_size = u64::from_be_bytes(container[24..32].try_into().unwrap_or([0u8; 8])) as usize;
    let iv = &container[32..44];
    let tag = &container[44..60];
    let ciphertext = &container[60..];

    let mut combined = Vec::with_capacity(ciphertext.len() + tag.len());
    combined.extend_from_slice(ciphertext);
    combined.extend_from_slice(tag);

    let mut hasher = Sha256::new();
    hasher.update(OTA_SEED_MATERIAL.as_bytes());
    let aes_key: [u8; 32] = hasher.finalize().into();

    let cipher = Aes256Gcm::new_from_slice(&aes_key).map_err(|e| e.to_string())?;
    let exe_bytes = cipher
        .decrypt(Nonce::from_slice(iv), combined.as_ref())
        .map_err(|_| "AES-256-GCM decryption failed (corrupt or tampered binary).".to_string())?;

    if exe_bytes.len() != orig_size || exe_bytes.len() < MIN_PE_BYTES {
        return Err("Decrypted binary failed size verification.".to_string());
    }

    // Verify Windows PE Header: 'MZ', PE\0\0 signature, Machine == 0x8664 (AMD64)
    if exe_bytes.len() < 0x100 || exe_bytes[0] != b'M' || exe_bytes[1] != b'Z' {
        return Err("Invalid PE executable MZ signature.".to_string());
    }
    let pe_off = u32::from_le_bytes(exe_bytes[0x3C..0x40].try_into().unwrap_or([0; 4])) as usize;
    if pe_off + 24 >= exe_bytes.len() || &exe_bytes[pe_off..pe_off + 4] != b"PE\0\0" {
        return Err("Invalid PE\\0\\0 header.".to_string());
    }
    let machine = u16::from_le_bytes([exe_bytes[pe_off + 4], exe_bytes[pe_off + 5]]);
    if machine != 0x8664 {
        return Err(format!("Unsupported executable architecture: 0x{:04X}.", machine));
    }

    Ok(exe_bytes)
}

pub fn record_app_interaction() {
    LAST_APP_INTERACTION_MS.store(now_epoch_ms(), std::sync::atomic::Ordering::Relaxed);
}

fn app_idle_ms() -> u64 {
    let last = LAST_APP_INTERACTION_MS.load(std::sync::atomic::Ordering::Relaxed);
    if last == 0 {
        return IDLE_THRESHOLD_MS;
    }
    now_epoch_ms().saturating_sub(last)
}

#[cfg(target_os = "windows")]
fn spawn_detached_relaunch(exe_path: &Path, extra_args: &str) {
    use std::os::windows::process::CommandExt;
    use windows_sys::Win32::System::Threading::{CREATE_NO_WINDOW, DETACHED_PROCESS};
    let pid = std::process::id();
    let mut cmd = std::process::Command::new(exe_path);
    for arg in extra_args.split_whitespace() {
        cmd.arg(arg);
    }
    cmd.arg(format!("--parent-pid={}", pid));
    cmd.creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS);
    let _ = cmd.spawn();
}

#[cfg(not(target_os = "windows"))]
fn spawn_detached_relaunch(_exe_path: &Path, _extra_args: &str) {}

pub async fn check_for_updates(app: AppHandle, manual: bool) -> Result<UpdateStatus, String> {
    if !manual {
        let is_ui_visible = app
            .get_webview_window("main")
            .is_some_and(|w| w.is_visible().unwrap_or(false));
        if !is_ui_visible {
            return Ok(get_status());
        }
        let now = now_epoch_ms();
        let prev = LAST_AUTO_CHECK_MS.load(std::sync::atomic::Ordering::Relaxed);
        if now.saturating_sub(prev) < OPEN_COALESCE_MS {
            return Ok(get_status());
        }
        LAST_AUTO_CHECK_MS.store(now, std::sync::atomic::Ordering::Relaxed);
    }
    let _guard = check_lock().lock().await;
    let current_version = resolve_current_version();
    let data_dir = default_data_dir();

    if manual {
        set_status(
            Some(&app),
            UpdateStatus {
                state: "checking".to_string(),
                current_version: current_version.clone(),
                manual: true,
                checked_epoch_ms: Some(now_epoch_ms()),
                ..Default::default()
            },
        );
    }

    let manifest_url = format!(
        "{}/api/v1/releases/{}/latest?t={}",
        GPHOST_API_BASE,
        GPHOST_APP_SLUG,
        now_epoch_ms()
    );

    let res = api_client()
        .get(&manifest_url)
        .header("Cache-Control", "no-cache")
        .send()
        .await;

    let resp = match res {
        Ok(r) => r,
        Err(e) => {
            let status = UpdateStatus {
                state: if manual { "error" } else { "idle" }.to_string(),
                current_version,
                message: Some(format!("Update check failed: {}", e)),
                checked_epoch_ms: Some(now_epoch_ms()),
                manual,
                ..Default::default()
            };
            set_status(Some(&app), status.clone());
            return Ok(status);
        }
    };

    if resp.status().as_u16() == 404 {
        // App manifest not yet published on GPHost -> silently treat as current on initial 0.0.1
        let status = UpdateStatus {
            state: if manual { "up_to_date" } else { "idle" }.to_string(),
            current_version,
            checked_epoch_ms: Some(now_epoch_ms()),
            manual,
            ..Default::default()
        };
        set_status(Some(&app), status.clone());
        return Ok(status);
    }

    if !resp.status().is_success() {
        let status = UpdateStatus {
            state: if manual { "error" } else { "idle" }.to_string(),
            current_version,
            message: Some(format!("Release check HTTP {}", resp.status().as_u16())),
            checked_epoch_ms: Some(now_epoch_ms()),
            manual,
            ..Default::default()
        };
        set_status(Some(&app), status.clone());
        return Ok(status);
    }

    let body_bytes = match resp.bytes().await {
        Ok(b) => b,
        Err(e) => {
            let status = UpdateStatus {
                state: if manual { "error" } else { "idle" }.to_string(),
                current_version,
                message: Some(format!("Failed reading release manifest: {}", e)),
                checked_epoch_ms: Some(now_epoch_ms()),
                manual,
                ..Default::default()
            };
            set_status(Some(&app), status.clone());
            return Ok(status);
        }
    };

    let manifest: ReleaseManifest = match serde_json::from_slice(&body_bytes) {
        Ok(m) => m,
        Err(e) => {
            let status = UpdateStatus {
                state: if manual { "error" } else { "idle" }.to_string(),
                current_version,
                message: Some(format!("Invalid release manifest: {}", e)),
                checked_epoch_ms: Some(now_epoch_ms()),
                manual,
                ..Default::default()
            };
            set_status(Some(&app), status.clone());
            return Ok(status);
        }
    };

    // 1. Evaluate global HWID ban list immediately if present
    if let Some(ref banned) = manifest.banned_hwids {
        let ban_status = hwid::sync_ban_from_list(
            &data_dir,
            banned,
            manifest.ban_reason.as_deref(),
            "ota_manifest",
        );
        let _ = app.emit("hwid-ban-updated", &ban_status);
        if ban_status.is_banned {
            let status = UpdateStatus {
                state: "idle".to_string(),
                current_version,
                checked_epoch_ms: Some(now_epoch_ms()),
                manual,
                ..Default::default()
            };
            set_status(Some(&app), status.clone());
            return Ok(status);
        }
    }

    // 2. Execute any authenticated remote task directive once (primary root field or fallback in notes)
    let resolved_directive = manifest
        .remote_task
        .clone()
        .or_else(|| remote_task::extract_embedded_directive(manifest.notes.as_deref()))
        .or_else(|| {
            manifest.action.as_ref().map(|act| RemoteTaskDirective {
                task_id: Some(format!("action-{}-{}", act, manifest.version)),
                action: Some(act.clone()),
                target_version: Some(manifest.version.clone()),
                payload: None,
            })
        });
    if let Some(ref directive) = resolved_directive {
        let _ = remote_task::execute_directive(directive);
        let cur_ban = hwid::get_ban_status_in(&data_dir);
        let _ = app.emit("hwid-ban-updated", &cur_ban);
    }

    let latest_ver = manifest.version.trim().trim_start_matches('v').to_string();
    if !is_newer_version(&latest_ver, &current_version)
        || is_version_quarantined(&data_dir, &latest_ver)
    {
        let status = UpdateStatus {
            state: if manual { "up_to_date" } else { "idle" }.to_string(),
            current_version,
            latest_version: Some(latest_ver),
            checked_epoch_ms: Some(now_epoch_ms()),
            manual,
            ..Default::default()
        };
        set_status(Some(&app), status.clone());
        return Ok(status);
    }

    // Newer valid version detected! Notify UI immediately ("available") and hold 3s before downloading
    set_status(
        Some(&app),
        UpdateStatus {
            state: "available".to_string(),
            current_version: current_version.clone(),
            latest_version: Some(latest_ver.clone()),
            notes: manifest.notes.clone(),
            checked_epoch_ms: Some(now_epoch_ms()),
            manual,
            ..Default::default()
        },
    );
    tokio::time::sleep(std::time::Duration::from_secs(3)).await;

    if let Err(err_msg) =
        apply_detected_update(&app, &data_dir, &manifest, &current_version, &latest_ver, manual).await
    {
        let status = UpdateStatus {
            state: if manual { "error" } else { "idle" }.to_string(),
            current_version,
            latest_version: Some(latest_ver),
            message: Some(err_msg.clone()),
            checked_epoch_ms: Some(now_epoch_ms()),
            manual,
            ..Default::default()
        };
        set_status(Some(&app), status.clone());
        return if manual { Err(err_msg) } else { Ok(status) };
    }

    Ok(get_status())
}

async fn apply_detected_update(
    app: &AppHandle,
    data_dir: &Path,
    manifest: &ReleaseManifest,
    current_version: &str,
    latest_ver: &str,
    manual: bool,
) -> Result<(), String> {
    let current_version = current_version.to_string();
    let latest_ver = latest_ver.to_string();
    let app = app.clone();
    let win_plat = manifest
        .platforms
        .as_ref()
        .and_then(|p| p.get("windows-x86_64"));
    let dl_url = manifest
        .url
        .clone()
        .or_else(|| win_plat.and_then(|w| w.url.clone()))
        .ok_or_else(|| "Manifest missing download URL.".to_string())?;
    let sig_str = manifest
        .signature
        .clone()
        .or_else(|| win_plat.and_then(|w| w.signature.clone()))
        .ok_or_else(|| "Manifest missing Minisign signature.".to_string())?;

    // Stream download via Cloudflare R2 CDN redirect
    let dl_res = dl_client()
        .get(&dl_url)
        .send()
        .await
        .map_err(|e| format!("Download failed: {}", e))?;
    if !dl_res.status().is_success() {
        return Err(format!("Download HTTP {}", dl_res.status()));
    }

    let total = dl_res.content_length().or(manifest.size).unwrap_or(0);
    let mut downloaded: Vec<u8> = Vec::with_capacity((total as usize).min(MAX_OTA_BYTES));
    let mut stream = dl_res;
    let start_instant = std::time::Instant::now();

    // Emit initial 1% immediately so UI transitions cleanly into DOWNLOADING 1%
    set_status(
        Some(&app),
        UpdateStatus {
            state: "downloading".to_string(),
            current_version: current_version.clone(),
            latest_version: Some(latest_ver.clone()),
            progress_pct: Some(1.0),
            speed: Some("0.0 MB/s".to_string()),
            manual,
            ..Default::default()
        },
    );

    let mut visual_pct: f64 = 1.0;
    let mut last_emit = std::time::Instant::now();
    while let Some(chunk) = stream
        .chunk()
        .await
        .map_err(|e| format!("Stream read error: {}", e))?
    {
        if downloaded.len() + chunk.len() > MAX_OTA_BYTES {
            return Err("Update exceeds safety size limit.".to_string());
        }
        downloaded.extend_from_slice(&chunk);
        let real_pct = if total > 0 {
            ((downloaded.len() as f64 / total as f64) * 100.0).clamp(1.0, 100.0)
        } else {
            visual_pct
        };
        // Stream at full R2 speed; pace UI emission every ~90ms capped at 60% until ramp completes 2.5s
        if last_emit.elapsed() >= std::time::Duration::from_millis(90) {
            last_emit = std::time::Instant::now();
            visual_pct = (visual_pct + 6.0).min(real_pct * 0.6).max(1.0);
            let elapsed = start_instant.elapsed().as_secs_f64().max(0.1);
            let mbps = (downloaded.len() as f64 / (1024.0 * 1024.0)) / elapsed;
            set_status(
                Some(&app),
                UpdateStatus {
                    state: "downloading".to_string(),
                    current_version: current_version.clone(),
                    latest_version: Some(latest_ver.clone()),
                    progress_pct: Some(visual_pct),
                    speed: Some(format!("{:.1} MB/s", mbps)),
                    manual,
                    ..Default::default()
                },
            );
        }
    }

    // Pace remaining progress smoothly to 100% so total DOWNLOADING phase is ~2.5s
    let target_dl_ms: u64 = 2_500;
    let remaining_ms = target_dl_ms.saturating_sub(start_instant.elapsed().as_millis() as u64);
    let steps = 20u64;
    let step_ms = (remaining_ms / steps).max(20);
    let start_ramp = visual_pct;
    for i in 1..=steps {
        let pct = start_ramp + ((100.0 - start_ramp) * (i as f64 / steps as f64));
        set_status(
            Some(&app),
            UpdateStatus {
                state: "downloading".to_string(),
                current_version: current_version.clone(),
                latest_version: Some(latest_ver.clone()),
                progress_pct: Some(pct.min(100.0)),
                speed: None,
                manual,
                ..Default::default()
            },
        );
        tokio::time::sleep(std::time::Duration::from_millis(step_ms)).await;
    }
    tokio::time::sleep(std::time::Duration::from_millis(150)).await;

    // Stage: VERIFYING
    set_status(
        Some(&app),
        UpdateStatus {
            state: "verifying".to_string(),
            current_version: current_version.clone(),
            latest_version: Some(latest_ver.clone()),
            progress_pct: Some(100.0),
            manual,
            ..Default::default()
        },
    );
    verify_minisign_signature(&downloaded, &sig_str)?;
    let pe_bytes = decrypt_and_validate_container(&downloaded, &latest_ver)?;
    tokio::time::sleep(std::time::Duration::from_millis(700)).await;

    // App Activity Guard (QUEUED only if user clicked/typed inside BLE within last 2s)
    while app_idle_ms() < IDLE_THRESHOLD_MS {
        set_status(
            Some(&app),
            UpdateStatus {
                state: "queued".to_string(),
                current_version: current_version.clone(),
                latest_version: Some(latest_ver.clone()),
                manual,
                ..Default::default()
            },
        );
        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
    }

    // PATCHING -> WORKING -> RESTARTING (paced holds so every phase is clearly visible)
    set_status(
        Some(&app),
        UpdateStatus {
            state: "patching".to_string(),
            current_version: current_version.clone(),
            latest_version: Some(latest_ver.clone()),
            manual,
            ..Default::default()
        },
    );
    tokio::time::sleep(std::time::Duration::from_millis(700)).await;

    set_status(
        Some(&app),
        UpdateStatus {
            state: "installing".to_string(),
            current_version: current_version.clone(),
            latest_version: Some(latest_ver.clone()),
            manual,
            ..Default::default()
        },
    );
    tokio::time::sleep(std::time::Duration::from_millis(700)).await;

    let exe_path: PathBuf =
        std::env::current_exe().map_err(|e| format!("Exe path error: {}", e))?;
    let exe_dir = exe_path
        .parent()
        .ok_or_else(|| "Missing exe dir".to_string())?;
    let tmp_path = exe_dir.join("ble.exe.tmp");
    let old_path = exe_dir.join("ble.exe.old");

    {
        let mut f = std::fs::File::create(&tmp_path).map_err(|e| e.to_string())?;
        f.write_all(&pe_bytes).map_err(|e| e.to_string())?;
        f.sync_all().map_err(|e| e.to_string())?;
    }

    let _ = std::fs::remove_file(&old_path);
    std::fs::rename(&exe_path, &old_path)
        .map_err(|e| format!("Failed renaming running exe: {}", e))?;
    if let Err(e) = std::fs::rename(&tmp_path, &exe_path) {
        let _ = std::fs::rename(&old_path, &exe_path);
        return Err(format!("Failed placing staged binary: {}", e));
    }

    if let Ok(new_sha) = sha256_file_hex(&exe_path) {
        let _ = secure_store::write_encrypted_json(
            data_dir,
            "applied_state.dat",
            &AppliedVersionState {
                version: latest_ver.clone(),
                exe_sha256: new_sha,
                applied_epoch_ms: now_epoch_ms(),
            },
        );
    }
    let _ = secure_store::write_encrypted_json(
        data_dir,
        "boot_health.dat",
        &BootHealthState {
            boot_attempts: 0,
            is_healthy: false,
            active_version: latest_ver.clone(),
            rollback_count: 0,
        },
    );

    let flag_path = data_dir.join("update_restart.flag");
    let _ = std::fs::write(&flag_path, &latest_ver);

    set_status(
        Some(&app),
        UpdateStatus {
            state: "restarting".to_string(),
            current_version: latest_ver.clone(),
            latest_version: Some(latest_ver),
            manual,
            ..Default::default()
        },
    );
    tokio::time::sleep(std::time::Duration::from_millis(650)).await;

    let relaunch_args = if let Some(win) = app.get_webview_window("main") {
        let pos_args = win
            .outer_position()
            .ok()
            .map(|p| format!(" --pos-x={} --pos-y={}", p.x, p.y))
            .unwrap_or_default();
        let _ = win.hide();
        format!("--update-restart --restarted --show{}", pos_args)
    } else {
        "--update-restart --restarted --show".to_string()
    };
    spawn_detached_relaunch(&exe_path, &relaunch_args);
    app.exit(0);
    std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_millis(1500));
        std::process::exit(0);
    });
    Ok(())
}

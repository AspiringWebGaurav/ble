pub mod autostart;
pub mod battery;
pub mod db;
pub mod hwid;
pub mod ota;
pub mod remote_task;
pub mod rescue;
pub mod secure_store;
pub mod suite_tray_order;
pub mod tray;
pub mod windows_ui;

use battery::BatterySnapshot;
use db::{AppSettings, BleDb};
use hwid::{HardwareBanStatus, HardwareIdentity};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State, WindowEvent};

#[derive(Debug, Clone, Serialize)]
pub struct AppBootstrap {
    pub version: String,
    pub hwid: HardwareIdentity,
    pub ban_status: HardwareBanStatus,
    pub autostart_registered: bool,
    pub settings: AppSettings,
    pub battery: BatterySnapshot,
    pub update_status: ota::UpdateStatus,
    pub rescue: rescue::RescueState,
    pub agreement_text: String,
}

pub fn build_bootstrap_data(db: &BleDb) -> Result<AppBootstrap, String> {
    let settings = db.get_settings()?;
    let hwid = hwid::get_hardware_identity();
    let ban_status = hwid::get_ban_status_in(&db.data_dir);
    let battery = battery::read_battery_snapshot();

    Ok(AppBootstrap {
        version: ota::resolve_current_version(),
        hwid,
        ban_status,
        autostart_registered: autostart::is_autostart_registered(),
        settings,
        battery,
        update_status: ota::get_status(),
        rescue: rescue::get_rescue_state(),
        agreement_text: include_str!("../agreement.txt").to_string(),
    })
}

pub fn toggle_charge_lock_internal(app: &AppHandle) -> Result<BatterySnapshot, String> {
    let db = app
        .try_state::<BleDb>()
        .ok_or_else(|| "Database unavailable.".to_string())?;
    let ban = hwid::get_ban_status_in(&db.data_dir);
    if ban.is_banned {
        return Err(ban
            .reason
            .unwrap_or_else(|| "Hardware ID has been banned.".to_string()));
    }
    let current = battery::read_battery_snapshot();
    if !current.lock_supported {
        return Err(current.lock_note);
    }
    let next_enabled = !current.lock_enabled.unwrap_or(false);
    let updated = battery::set_charge_lock(next_enabled)?;
    if let Ok(mut settings) = db.get_settings() {
        settings.desired_lock_enabled = updated.lock_enabled.unwrap_or(next_enabled);
        let _ = db.save_settings(&settings);
    }
    tray::update_tray(app, &updated);
    let _ = app.emit("battery-updated", &updated);
    Ok(updated)
}

#[tauri::command]
fn get_bootstrap(db: State<'_, BleDb>) -> Result<AppBootstrap, String> {
    build_bootstrap_data(&db)
}

#[tauri::command]
fn get_battery_status(app: AppHandle) -> BatterySnapshot {
    let snap = battery::read_battery_snapshot();
    tray::update_tray(&app, &snap);
    snap
}

#[tauri::command]
fn refresh_hardware_backend(app: AppHandle) -> BatterySnapshot {
    let snap = battery::refresh_hardware_probe();
    tray::update_tray(&app, &snap);
    snap
}

#[tauri::command]
fn set_charge_lock(
    app: AppHandle,
    enabled: bool,
    db: State<'_, BleDb>,
) -> Result<BatterySnapshot, String> {
    let ban = hwid::get_ban_status_in(&db.data_dir);
    if ban.is_banned {
        return Err(ban
            .reason
            .unwrap_or_else(|| "Hardware ID banned.".to_string()));
    }
    let mut settings = db.get_settings()?;
    let updated = battery::set_charge_lock(enabled)?;
    settings.desired_lock_enabled = updated.lock_enabled.unwrap_or(enabled);
    db.save_settings(&settings)?;
    tray::update_tray(&app, &updated);
    let _ = app.emit("battery-updated", &updated);
    Ok(updated)
}

#[tauri::command]
fn accept_agreement(db: State<'_, BleDb>) -> Result<AppSettings, String> {
    let mut settings = db.get_settings()?;
    let id = hwid::get_hardware_identity();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    settings.agreement_accepted = true;
    settings.agreement_accepted_hwid = Some(id.hwid);
    settings.agreement_accepted_at = Some(now);
    db.save_settings(&settings)?;
    Ok(settings)
}

#[tauri::command]
fn update_settings(
    app: AppHandle,
    mut next: AppSettings,
    db: State<'_, BleDb>,
) -> Result<AppSettings, String> {
    let current = db.get_settings()?;
    if current.agreement_accepted && !next.agreement_accepted {
        next.agreement_accepted = true;
        next.agreement_accepted_hwid = current.agreement_accepted_hwid;
        next.agreement_accepted_at = current.agreement_accepted_at;
    }
    if next.autostart_enabled != current.autostart_enabled {
        let _ = autostart::sync_autostart(next.autostart_enabled);
    }
    next.target_lock_percent = next.target_lock_percent.clamp(1, 90);
    db.save_settings(&next)?;
    if let Some(updated) =
        battery::reconcile_dynamic_lock(next.desired_lock_enabled, next.target_lock_percent)
    {
        tray::update_tray(&app, &updated);
        let _ = app.emit("battery-updated", &updated);
    }
    Ok(next)
}

#[tauri::command]
async fn check_updates_now(app: AppHandle, manual: Option<bool>) -> Result<ota::UpdateStatus, String> {
    ota::check_for_updates(app, manual.unwrap_or(true)).await
}

#[tauri::command]
fn record_app_activity() {
    ota::record_app_interaction();
}

#[tauri::command]
fn wipe_local_data(db: State<'_, BleDb>) -> Result<AppSettings, String> {
    db.wipe_user_data()?;
    db.get_settings()
}

#[tauri::command]
fn set_flyout_expanded(app: AppHandle, expanded: bool) {
    if let Some(win) = app.get_webview_window("main") {
        windows_ui::resize_flyout_anchored(&win, expanded);
    }
}

#[cfg(target_os = "windows")]
fn wait_for_exiting_parent(args: &[String]) {
    let Some(pid_arg) = args.iter().find(|a| a.starts_with("--parent-pid=")) else {
        return;
    };
    let Ok(pid) = pid_arg.strip_prefix("--parent-pid=").unwrap_or("").parse::<u32>() else {
        return;
    };
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenProcess, WaitForSingleObject};
    const PROCESS_SYNCHRONIZE: u32 = 0x0010_0000;
    unsafe {
        let handle = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if !handle.is_null() {
            let _ = WaitForSingleObject(handle, 5000);
            let _ = CloseHandle(handle);
        }
    }
    std::thread::sleep(std::time::Duration::from_millis(150));
}

#[cfg(not(target_os = "windows"))]
fn wait_for_exiting_parent(args: &[String]) {
    if args.iter().any(|a| a.starts_with("--parent-pid=")) {
        std::thread::sleep(std::time::Duration::from_millis(750));
    }
}

pub fn run() {
    rescue::install_panic_ambulance();
    let args: Vec<String> = std::env::args().collect();

    // If launched after OTA/rescue restart, wait for exiting parent so single_instance & file locks clear
    if args
        .iter()
        .any(|a| a == "--update-restart" || a == "--restarted" || a.starts_with("--parent-pid="))
    {
        wait_for_exiting_parent(&args);
    }

    rescue::init_and_guard_boot(&args);

    let start_minimized = args.iter().any(|a| a == "--minimized" || a == "--tray");
    let db = match BleDb::open_default() {
        Ok(d) => d,
        Err(err) => {
            rescue::heal_corrupted_db(&db::default_data_dir(), &err);
            BleDb::open_default().unwrap_or_else(|_| {
                BleDb::open_in(&std::env::temp_dir().join("BLE-Fallback"))
                    .expect("Failed opening fallback BLE storage")
            })
        }
    };

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            windows_ui::open_or_focus_main(app);
        }))
        .manage(db)
        .setup(move |app| {
            let handle = app.handle().clone();
            if !cfg!(debug_assertions) {
                let _ = autostart::sync_autostart(true);
            }
            suite_tray_order::wait_turn_for_rank_one(start_minimized);
            tray::setup_tray(&handle)?;

            // Post-boot global Rank #1 guarantee: re-mount once after suite & third-party startup apps settle
            // so BLE always occupies top-left (index 0) in the Windows 11 system tray.
            let rank_handle = handle.clone();
            std::thread::spawn(move || {
                if start_minimized {
                    let _ = suite_tray_order::wait_for_suite_settled(6_500);
                    std::thread::sleep(std::time::Duration::from_millis(450));
                    tray::remount_tray_rank_one(&rank_handle);
                    // Secondary late-boot pass for slower third-party tray utilities
                    std::thread::sleep(std::time::Duration::from_secs(10));
                    tray::remount_tray_rank_one(&rank_handle);
                } else {
                    std::thread::sleep(std::time::Duration::from_millis(1_200));
                    tray::remount_tray_rank_one(&rank_handle);
                }
            });

            if start_minimized {
                windows_ui::prewarm_hidden_main(&handle);
            } else {
                windows_ui::open_or_focus_main(&handle);
            }

            // Adaptive low-overhead polling supervised against unexpected driver panics
            // Zero SSD writes during normal polling; detects sleep/wake gaps for lock enforcement
            let poll_handle = handle.clone();
            std::thread::spawn(move || {
                let mut last_tick_epoch = std::time::Instant::now();
                loop {
                    let ui_visible = poll_handle
                        .get_webview_window("main")
                        .is_some_and(|w| w.is_visible().unwrap_or(false));
                    let sleep_secs = if ui_visible { 3 } else { 10 };
                    std::thread::sleep(std::time::Duration::from_secs(sleep_secs));

                    let elapsed_secs = last_tick_epoch.elapsed().as_secs();
                    last_tick_epoch = std::time::Instant::now();
                    let woke_from_sleep = elapsed_secs > sleep_secs + 20;

                    let tick = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        let mut snap = battery::read_battery_snapshot_mode(ui_visible);
                        if !rescue::is_safe_mode()
                            && let Some(db_state) = poll_handle.try_state::<BleDb>()
                            && let Ok(mut s) = db_state.get_settings()
                        {
                            if snap.health_severity == "critical" && s.desired_lock_enabled {
                                s.desired_lock_enabled = false;
                                let _ = db_state.save_settings(&s);
                            } else if s.desired_lock_enabled
                                && (!woke_from_sleep || s.enforce_lock_on_wake)
                                && let Some(updated) = battery::reconcile_dynamic_lock_from(
                                    &snap,
                                    s.desired_lock_enabled,
                                    s.target_lock_percent,
                                )
                            {
                                snap = updated;
                            }
                        }
                        if woke_from_sleep {
                            tray::remount_tray_rank_one(&poll_handle);
                        } else {
                            tray::update_tray(&poll_handle, &snap);
                        }
                        if ui_visible {
                            let _ = poll_handle.emit("battery-updated", &snap);
                        }
                    }));
                    if tick.is_err() {
                        std::thread::sleep(std::time::Duration::from_secs(10));
                    }
                }
            });

            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() == "main" {
                match event {
                    WindowEvent::Focused(false) => {
                        if !windows_ui::was_just_opened(1_200) {
                            let _ = window.emit("flyout-reset", ());
                            let _ = window.hide();
                        }
                    }
                    WindowEvent::CloseRequested { api, .. } => {
                        let minimize_to_tray = window
                            .app_handle()
                            .try_state::<BleDb>()
                            .and_then(|db| db.get_settings().ok())
                            .map(|s| s.minimize_to_tray)
                            .unwrap_or(true);
                        if minimize_to_tray {
                            api.prevent_close();
                            let _ = window.hide();
                        }
                    }
                    _ => {}
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_bootstrap,
            get_battery_status,
            refresh_hardware_backend,
            set_charge_lock,
            accept_agreement,
            update_settings,
            check_updates_now,
            record_app_activity,
            wipe_local_data,
            set_flyout_expanded
        ])
        .run(tauri::generate_context!())
        .expect("error while running BLE application");
}

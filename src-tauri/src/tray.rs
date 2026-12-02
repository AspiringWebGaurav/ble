use crate::battery::{self, BatterySnapshot};
use crate::ota;
use crate::windows_ui;
use std::sync::{Mutex, OnceLock};
use tauri::image::Image;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Wry};

pub const TRAY_ID: &str = "ble-tray";
pub const MENU_STATUS: &str = "tray_status";
pub const MENU_TOGGLE_LOCK: &str = "tray_toggle_lock";
pub const MENU_OPEN: &str = "tray_open";
pub const MENU_EXIT: &str = "tray_exit";

const ICON_NORMAL: &[u8] = include_bytes!("../icons/32x32.png");
const ICON_LOCKED: &[u8] = include_bytes!("../icons/32x32-locked.png");

type TraySig = (bool, bool, bool, u8, bool, String);
static LAST_TRAY_SIG: OnceLock<Mutex<TraySig>> = OnceLock::new();

fn build_tooltip(_snap: &BatterySnapshot) -> String {
    format!("BLE v{}", ota::resolve_current_version())
}

fn build_tray_menu(app: &AppHandle, snap: &BatterySnapshot) -> tauri::Result<Menu<Wry>> {
    let pwr = if snap.ac_plugged { "Plugged In" } else { "On Battery" };
    let level_label = if snap.battery_present {
        format!("Battery: {}% ({})", snap.level_percent, pwr)
    } else {
        "Power: AC Connected (No Battery)".to_string()
    };

    let status_item = MenuItem::with_id(app, MENU_STATUS, level_label, false, None::<&str>)?;

    let toggle_label = if !snap.lock_supported {
        "Charge Lock: Unavailable".to_string()
    } else if snap.lock_enabled == Some(true) {
        "Unlock Charging (Currently Locked)".to_string()
    } else {
        "Lock Charging".to_string()
    };
    let toggle_item =
        MenuItem::with_id(app, MENU_TOGGLE_LOCK, toggle_label, snap.lock_supported, None::<&str>)?;

    let sep1 = PredefinedMenuItem::separator(app)?;
    let open_item = MenuItem::with_id(app, MENU_OPEN, "Open BLE", true, None::<&str>)?;
    let sep2 = PredefinedMenuItem::separator(app)?;
    let exit_item = MenuItem::with_id(app, MENU_EXIT, "Exit BLE", true, None::<&str>)?;

    Menu::with_items(
        app,
        &[
            &status_item,
            &toggle_item,
            &sep1,
            &open_item,
            &sep2,
            &exit_item,
        ],
    )
}

pub fn setup_tray(app: &AppHandle) -> tauri::Result<()> {
    let snap = battery::read_battery_snapshot();
    let locked = snap.lock_enabled == Some(true);
    let img_bytes = if locked { ICON_LOCKED } else { ICON_NORMAL };
    let icon = Image::from_bytes(img_bytes)?;
    let menu = build_tray_menu(app, &snap)?;
    let tip = build_tooltip(&snap);

    TrayIconBuilder::with_id(TRAY_ID)
        .icon(icon)
        .tooltip(&tip)
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| {
            let app_h = app.clone();
            match event.id().as_ref() {
                MENU_OPEN => {
                    windows_ui::open_or_focus_main(&app_h);
                }
                MENU_TOGGLE_LOCK => {
                    std::thread::spawn(move || {
                        let _ = crate::toggle_charge_lock_internal(&app_h);
                    });
                }
                MENU_EXIT => {
                    app_h.exit(0);
                }
                _ => {}
            }
        })
        .on_tray_icon_event(|tray, event| {
            match event {
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
                | TrayIconEvent::DoubleClick {
                    button: MouseButton::Left,
                    ..
                } => {
                    windows_ui::toggle_or_open_flyout(tray.app_handle());
                }
                _ => {}
            }
        })
        .build(app)?;

    let sig: TraySig = (
        locked,
        snap.lock_supported,
        snap.battery_present,
        snap.level_percent,
        snap.ac_plugged,
        tip,
    );
    if let Ok(mut g) = LAST_TRAY_SIG
        .get_or_init(|| Mutex::new(sig.clone()))
        .lock()
    {
        *g = sig;
    }
    crate::suite_tray_order::signal_ble_tray_ready();
    Ok(())
}

/// Re-mounts BLE's tray icon cleanly so Windows 11 places it back at index 0 (Rank #1, top-left)
/// after Explorer restarts or sleep/wake transitions.
pub fn remount_tray_rank_one(app: &AppHandle) {
    let _ = app.remove_tray_by_id(TRAY_ID);
    let _ = setup_tray(app);
}

pub fn update_tray(app: &AppHandle, snap: &BatterySnapshot) {
    let locked = snap.lock_enabled == Some(true);
    let tip = build_tooltip(snap);
    let next: TraySig = (
        locked,
        snap.lock_supported,
        snap.battery_present,
        snap.level_percent,
        snap.ac_plugged,
        tip.clone(),
    );

    let changed = LAST_TRAY_SIG
        .get_or_init(|| Mutex::new((!locked, false, false, 0, false, String::new())))
        .lock()
        .map(|mut g| {
            if *g != next {
                *g = next;
                true
            } else {
                false
            }
        })
        .unwrap_or(true);

    if !changed {
        return;
    }

    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        let _ = tray.set_tooltip(Some(&tip));
        let img_bytes = if locked { ICON_LOCKED } else { ICON_NORMAL };
        if let Ok(icon) = Image::from_bytes(img_bytes) {
            let _ = tray.set_icon(Some(icon));
        }
        if let Ok(menu) = build_tray_menu(app, snap) {
            let _ = tray.set_menu(Some(menu));
        }
    }
}

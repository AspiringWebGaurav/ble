use std::sync::atomic::{AtomicIsize, Ordering};

#[cfg(target_os = "windows")]
const SUITE_READY_EVENTS: [&str; 5] = [
    "Local\\GP_Suite_TrayReady_cp",
    "Local\\GP_Suite_TrayReady_send2me",
    "Local\\GP_Suite_TrayReady_scheduleme",
    "Local\\GP_Suite_TrayReady_gpn",
    "Local\\GP_Suite_TrayReady_downex",
];

#[cfg(target_os = "windows")]
const BLE_TRAY_EVENT: &str = "Local\\GP_Suite_TrayReady_ble";

#[cfg(target_os = "windows")]
static BLE_EVENT_HANDLE: AtomicIsize = AtomicIsize::new(0);

#[cfg(target_os = "windows")]
fn to_wide(s: &str) -> Vec<u16> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

/// Windows 11 inserts newly created tray icons at index 0 (top-left, Rank #1).
/// During `--minimized` Windows startup, wait briefly for earlier suite apps
/// (`Downex`, `Gpn`, `ScheduleMe`, `Send2Me`, `Cp`) to mount first so BLE mounts
/// last and claims Rank #1 (top-left) cleanly.
#[cfg(target_os = "windows")]
pub fn wait_turn_for_rank_one(is_autostart: bool) {
    use windows_sys::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
    use windows_sys::Win32::System::Threading::{OpenEventW, WaitForSingleObject};
    const SYNCHRONIZE_RIGHT: u32 = 0x0010_0000;

    if !is_autostart {
        return;
    }

    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(4_500);
    for ev_name in SUITE_READY_EVENTS {
        let remaining = deadline.saturating_duration_since(std::time::Instant::now());
        if remaining.is_zero() {
            break;
        }
        let wide = to_wide(ev_name);
        let h = unsafe { OpenEventW(SYNCHRONIZE_RIGHT, 0, wide.as_ptr()) };
        if !h.is_null() {
            let ms = (remaining.as_millis() as u32).min(1_500);
            let res = unsafe { WaitForSingleObject(h, ms) };
            unsafe {
                let _ = CloseHandle(h);
            }
            if res == WAIT_OBJECT_0 {
                continue;
            }
        }
    }
    // Small settle pause after suite siblings finish mounting
    std::thread::sleep(std::time::Duration::from_millis(120));
}

#[cfg(not(target_os = "windows"))]
pub fn wait_turn_for_rank_one(_is_autostart: bool) {}

/// Signals `Local\GP_Suite_TrayReady_ble` so suite coordinators know BLE mounted.
#[cfg(target_os = "windows")]
pub fn signal_ble_tray_ready() {
    use windows_sys::Win32::System::Threading::{CreateEventW, SetEvent};

    let existing = BLE_EVENT_HANDLE.load(Ordering::Relaxed);
    if existing != 0 {
        unsafe {
            let _ = SetEvent(existing as _);
        }
        return;
    }

    let wide = to_wide(BLE_TRAY_EVENT);
    let h = unsafe { CreateEventW(std::ptr::null(), 1, 1, wide.as_ptr()) };
    if !h.is_null() {
        let _ = BLE_EVENT_HANDLE.compare_exchange(
            0,
            h as isize,
            Ordering::SeqCst,
            Ordering::Relaxed,
        );
        unsafe {
            let _ = SetEvent(h);
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub fn signal_ble_tray_ready() {}

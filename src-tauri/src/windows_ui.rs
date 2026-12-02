use crate::db::BleDb;
use tauri::window::Color;
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

pub const FLYOUT_W: i32 = 292;
pub const FLYOUT_H: i32 = 172;
pub const SETTINGS_W: i32 = 424;
pub const SETTINGS_H: i32 = 424;

#[cfg(target_os = "windows")]
fn force_foreground_window(win: &WebviewWindow) {
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        BringWindowToTop, GetForegroundWindow, GetWindowThreadProcessId, IsIconic,
        SetForegroundWindow, ShowWindow, SW_RESTORE, SW_SHOW,
    };

    if let Ok(hwnd) = win.hwnd() {
        let raw_hwnd = hwnd.0 as HWND;
        unsafe {
            if IsIconic(raw_hwnd) != 0 {
                let _ = ShowWindow(raw_hwnd, SW_RESTORE);
            } else {
                let _ = ShowWindow(raw_hwnd, SW_SHOW);
            }
            let fg = GetForegroundWindow();
            if !fg.is_null() && fg != raw_hwnd {
                let mut pid = 0u32;
                let fg_thread = GetWindowThreadProcessId(fg, &mut pid);
                let cur_thread = GetCurrentThreadId();
                if fg_thread != 0 && fg_thread != cur_thread {
                    let _ = AttachThreadInput(cur_thread, fg_thread, 1);
                    let _ = BringWindowToTop(raw_hwnd);
                    let _ = SetForegroundWindow(raw_hwnd);
                    let _ = AttachThreadInput(cur_thread, fg_thread, 0);
                } else {
                    let _ = BringWindowToTop(raw_hwnd);
                    let _ = SetForegroundWindow(raw_hwnd);
                }
            } else {
                let _ = SetForegroundWindow(raw_hwnd);
            }
        }
    }
}

#[cfg(not(target_os = "windows"))]
fn force_foreground_window(_win: &WebviewWindow) {}

#[cfg(target_os = "windows")]
fn find_visible_overflow_rect() -> Option<windows_sys::Win32::Foundation::RECT> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FindWindowW, GetWindowRect, IsWindowVisible,
    };

    for class_name in [
        "TopLevelWindowForOverflowXamlIsland",
        "NotifyIconOverflowWindow",
    ] {
        let wide: Vec<u16> = OsStr::new(class_name)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let hwnd = unsafe { FindWindowW(wide.as_ptr(), std::ptr::null()) };
        if !hwnd.is_null() && unsafe { IsWindowVisible(hwnd) } != 0 {
            let mut r = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            if unsafe { GetWindowRect(hwnd, &mut r) } != 0 && (r.right - r.left) > 40 {
                return Some(r);
            }
        }
    }
    None
}

static RESTART_POS_CONSUMED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

#[cfg(target_os = "windows")]
fn take_restart_pos_arg() -> Option<(i32, i32)> {
    use std::sync::atomic::Ordering;
    if RESTART_POS_CONSUMED.swap(true, Ordering::SeqCst) {
        return None;
    }
    let args: Vec<String> = std::env::args().collect();
    let px = args
        .iter()
        .find_map(|a| a.strip_prefix("--pos-x="))
        .and_then(|s| s.parse::<i32>().ok())?;
    let py = args
        .iter()
        .find_map(|a| a.strip_prefix("--pos-y="))
        .and_then(|s| s.parse::<i32>().ok())?;
    Some((px, py))
}

#[cfg(target_os = "windows")]
fn position_above_system_tray(win: &WebviewWindow, width: i32, height: i32) {
    use std::sync::atomic::Ordering;
    use windows_sys::Win32::Foundation::{POINT, RECT};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetCursorPos, SetWindowPos, SystemParametersInfoW, HWND_TOPMOST, SPI_GETWORKAREA,
        SWP_NOACTIVATE,
    };

    // Cancel any in-flight resize animation so flyout snaps cleanly to exact target
    RESIZE_ANIM_GEN.fetch_add(1, Ordering::SeqCst);

    if let Ok(hwnd) = win.hwnd() {
        unsafe {
            let mut work = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            if SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut work as *mut _ as *mut _, 0) != 0 {
                let scale = win.scale_factor().unwrap_or(1.0);
                let phys_w = (width as f64 * scale).round() as i32;
                let phys_h = (height as f64 * scale).round() as i32;
                let gap = (8.0 * scale).round() as i32;

                let (x, y) = if let Some((rx, ry)) = take_restart_pos_arg() {
                    (
                        rx.clamp(work.left + gap, (work.right - phys_w - gap).max(work.left)),
                        ry.clamp(work.top + gap, (work.bottom - phys_h - gap).max(work.top)),
                    )
                } else if let Some(ov) = find_visible_overflow_rect() {
                    // Anchor directly centered above the opened system tray overflow flyout
                    let ov_center = ov.left + (ov.right - ov.left) / 2;
                    let target_x = (ov_center - phys_w / 2)
                        .clamp(work.left + gap, (work.right - phys_w - gap).max(work.left));
                    let target_y = (ov.top - phys_h - gap).max(work.top + gap);
                    (target_x, target_y)
                } else {
                    // Anchor above cursor/taskbar tray on bottom-right
                    let mut pt = POINT { x: 0, y: 0 };
                    let has_pt = GetCursorPos(&mut pt) != 0;
                    let anchor_x = if has_pt && pt.y >= work.bottom - (80.0 * scale) as i32 {
                        pt.x - phys_w / 2
                    } else {
                        work.right - phys_w - gap
                    };
                    let target_x = anchor_x
                        .clamp(work.left + gap, (work.right - phys_w - gap).max(work.left));
                    let target_y = (work.bottom - phys_h - gap).max(work.top + gap);
                    (target_x, target_y)
                };

                let _ = SetWindowPos(
                    hwnd.0 as _,
                    HWND_TOPMOST,
                    x,
                    y,
                    phys_w,
                    phys_h,
                    SWP_NOACTIVATE,
                );
            }
        }
    }
}

#[cfg(not(target_os = "windows"))]
fn position_above_system_tray(_win: &WebviewWindow, _width: i32, _height: i32) {}

fn prepare_init_payload(app: &AppHandle) -> (String, Color) {
    let boot = app
        .try_state::<BleDb>()
        .and_then(|db| crate::build_bootstrap_data(&db).ok());
    let dark = boot.as_ref().map(|b| b.settings.dark_mode).unwrap_or(false);
    let bg = if dark {
        Color(9, 9, 11, 255)
    } else {
        Color(255, 255, 255, 255)
    };
    let bg_hex = if dark { "#09090b" } else { "#ffffff" };
    let scheme = if dark { "dark" } else { "light" };

    let script = if let Some(b) = boot {
        if let Ok(json) = serde_json::to_string(&b) {
            let safe = json.replace("</", "<\\/");
            format!(
                "window.__BLE_BOOT__={};document.documentElement.style.backgroundColor='{}';document.documentElement.style.colorScheme='{}';document.documentElement.classList.toggle('dark',{});",
                safe, bg_hex, scheme, dark
            )
        } else {
            format!(
                "document.documentElement.style.backgroundColor='{}';document.documentElement.style.colorScheme='{}';document.documentElement.classList.toggle('dark',{});",
                bg_hex, scheme, dark
            )
        }
    } else {
        format!(
            "document.documentElement.style.backgroundColor='{}';document.documentElement.style.colorScheme='{}';document.documentElement.classList.toggle('dark',{});",
            bg_hex, scheme, dark
        )
    };
    (script, bg)
}

#[cfg(target_os = "windows")]
static RESIZE_ANIM_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

#[cfg(target_os = "windows")]
pub fn resize_flyout_anchored(win: &WebviewWindow, expanded: bool) {
    use std::sync::atomic::Ordering;
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::Graphics::Dwm::DwmFlush;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetWindowRect, SetWindowPos, SystemParametersInfoW, HWND_TOPMOST, SPI_GETWORKAREA,
        SWP_NOACTIVATE, SWP_NOZORDER,
    };

    let (w, h) = if expanded {
        (SETTINGS_W, SETTINGS_H)
    } else {
        (FLYOUT_W, FLYOUT_H)
    };

    let Ok(hwnd) = win.hwnd() else { return };
    let hwnd_raw = hwnd.0 as isize;
    let scale = win.scale_factor().unwrap_or(1.0);
    let anim_gen = RESIZE_ANIM_GEN.fetch_add(1, Ordering::SeqCst) + 1;

    std::thread::spawn(move || unsafe {
        let mut cur = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        let mut work = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        if GetWindowRect(hwnd_raw as _, &mut cur) == 0
            || SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut work as *mut _ as *mut _, 0) == 0
        {
            return;
        }

        let start_w = cur.right - cur.left;
        let start_h = cur.bottom - cur.top;
        let target_w = (w as f64 * scale).round() as i32;
        let target_h = (h as f64 * scale).round() as i32;
        let gap = (8.0 * scale).round() as i32;

        // Anchor bottom-right corner so the bubble expands/contracts smoothly in place
        let anchor_right = cur.right.clamp(work.left + gap + 100, work.right - gap);
        let anchor_bottom = cur.bottom.clamp(work.top + gap + 100, work.bottom - gap);

        let duration = std::time::Duration::from_millis(170);
        let started = std::time::Instant::now();

        loop {
            if RESIZE_ANIM_GEN.load(Ordering::SeqCst) != anim_gen {
                return;
            }
            let elapsed = started.elapsed();
            let raw_t = (elapsed.as_secs_f64() / duration.as_secs_f64()).min(1.0);
            // Smooth cubic ease-out synchronized to monitor hardware refresh via DwmFlush()
            let ease = 1.0 - (1.0 - raw_t).powi(3);

            let cur_w = (start_w as f64 + (target_w - start_w) as f64 * ease).round() as i32;
            let cur_h = (start_h as f64 + (target_h - start_h) as f64 * ease).round() as i32;
            let x = (anchor_right - cur_w)
                .clamp(work.left + gap, (work.right - cur_w - gap).max(work.left));
            let y = (anchor_bottom - cur_h)
                .clamp(work.top + gap, (work.bottom - cur_h - gap).max(work.top));

            let _ = SetWindowPos(
                hwnd_raw as _,
                HWND_TOPMOST,
                x,
                y,
                cur_w,
                cur_h,
                SWP_NOACTIVATE | SWP_NOZORDER,
            );

            if raw_t >= 1.0 {
                break;
            }
            // Wait for exact hardware DWM VSync (60Hz / 120Hz / 144Hz / 240Hz)
            if DwmFlush() != 0 {
                std::thread::sleep(std::time::Duration::from_millis(7));
            }
        }
    });
}

#[cfg(not(target_os = "windows"))]
pub fn resize_flyout_anchored(_win: &WebviewWindow, _expanded: bool) {}

pub fn toggle_or_open_flyout(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("main")
        && win.is_visible().unwrap_or(false)
    {
        if was_just_opened(400) {
            return;
        }
        let _ = win.hide();
        return;
    }
    open_or_focus_main(app);
}

use std::sync::atomic::{AtomicU64, Ordering};

static LAST_OPEN_MS: AtomicU64 = AtomicU64::new(0);

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

pub fn was_just_opened(grace_ms: u64) -> bool {
    let last = LAST_OPEN_MS.load(Ordering::Relaxed);
    last != 0 && now_ms().saturating_sub(last) < grace_ms
}

fn build_hidden_main(app: &AppHandle) -> Option<WebviewWindow> {
    let (init_script, bg_color) = prepare_init_payload(app);
    WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
        .title("BLE")
        .inner_size(FLYOUT_W as f64, FLYOUT_H as f64)
        .resizable(false)
        .visible(false)
        .decorations(false)
        .skip_taskbar(true)
        .always_on_top(true)
        .background_color(bg_color)
        .initialization_script(&init_script)
        .build()
        .ok()
}

/// Pre-warms the hidden WebView2 window on tray startup so 1st tray click opens instantaneously.
pub fn prewarm_hidden_main(app: &AppHandle) {
    if app.get_webview_window("main").is_some() {
        return;
    }
    let _ = build_hidden_main(app);
}

pub fn open_or_focus_main(app: &AppHandle) {
    use tauri::Emitter;
    LAST_OPEN_MS.store(now_ms(), Ordering::Relaxed);

    if let Some(win) = app.get_webview_window("main") {
        let _ = win.emit("flyout-reset", ());
        position_above_system_tray(&win, FLYOUT_W, FLYOUT_H);
        let _ = win.show();
        let _ = win.set_focus();
        force_foreground_window(&win);
        LAST_OPEN_MS.store(now_ms(), Ordering::Relaxed);
        let _ = win.emit("ui-opened", ());
        let bg_win = win.clone();
        std::thread::spawn(move || {
            let snap = crate::battery::read_battery_snapshot();
            let _ = bg_win.emit("battery-updated", &snap);
        });
        return;
    }

    if let Some(win) = build_hidden_main(app) {
        position_above_system_tray(&win, FLYOUT_W, FLYOUT_H);
        let _ = win.show();
        let _ = win.set_focus();
        force_foreground_window(&win);
        LAST_OPEN_MS.store(now_ms(), Ordering::Relaxed);
        let _ = win.emit("ui-opened", ());
    }
}

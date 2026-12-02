use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::{Mutex, OnceLock};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HardwareSystemInfo {
    pub manufacturer: String,
    pub model: String,
    pub family: String,
    pub bios_version: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BatterySnapshot {
    pub battery_present: bool,
    pub level_percent: u8,
    pub ac_plugged: bool,
    pub is_charging: bool,
    pub is_discharging: bool,
    pub battery_saver: bool,
    pub remaining_seconds: Option<u32>,
    pub design_capacity_mwh: Option<u32>,
    pub full_charged_capacity_mwh: Option<u32>,
    pub remaining_capacity_mwh: Option<u32>,
    pub health_percent: Option<u8>,
    pub cycle_count: Option<u32>,
    pub rate_mw: Option<i32>,
    pub voltage_mv: Option<u32>,
    pub chemistry: Option<String>,
    pub battery_name: Option<String>,
    pub battery_vendor: Option<String>,
    pub system: HardwareSystemInfo,
    pub lock_supported: bool,
    pub lock_enabled: Option<bool>,
    pub lock_target_percent: u8,
    pub lock_backend: String,
    pub lock_backend_label: String,
    pub lock_note: String,
    pub connection_phase: String, // "connected" | "disconnected" | "error" | "unsupported"
    pub connection_error: Option<String>,
    pub health_severity: String, // "ok" | "warn" | "critical"
    pub health_alert: Option<String>,
    pub updated_epoch_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ChargeLockBackend {
    LenovoEnergyDrv,
    LenovoThinkPadWmi,
    AsusAtkAcpi,
    DellCommandWmi,
    Unsupported,
}

#[derive(Debug, Clone)]
struct DetectedBackend {
    kind: ChargeLockBackend,
    label: String,
    note: String,
    target_percent: u8,
}

static CACHED_SYS_INFO: OnceLock<HardwareSystemInfo> = OnceLock::new();
static BACKEND_CACHE: OnceLock<Mutex<Option<DetectedBackend>>> = OnceLock::new();
static STATIC_BATTERY_CACHE: OnceLock<Mutex<Option<StaticBatteryInfo>>> = OnceLock::new();

#[derive(Debug, Clone, Default)]
struct StaticBatteryInfo {
    design_capacity_mwh: Option<u32>,
    full_charged_capacity_mwh: Option<u32>,
    cycle_count: Option<u32>,
    chemistry: Option<String>,
    battery_name: Option<String>,
    battery_vendor: Option<String>,
}

fn now_epoch_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

pub fn get_hardware_system_info() -> HardwareSystemInfo {
    CACHED_SYS_INFO
        .get_or_init(|| {
            #[cfg(target_os = "windows")]
            {
                use winreg::enums::HKEY_LOCAL_MACHINE;
                use winreg::RegKey;
                let key = RegKey::predef(HKEY_LOCAL_MACHINE)
                    .open_subkey("HARDWARE\\DESCRIPTION\\System\\BIOS");
                let read = |name: &str| -> String {
                    key.as_ref()
                        .ok()
                        .and_then(|k| k.get_value::<String, _>(name).ok())
                        .unwrap_or_default()
                        .trim()
                        .to_string()
                };
                HardwareSystemInfo {
                    manufacturer: non_empty_or(read("SystemManufacturer"), "Unknown Vendor"),
                    model: non_empty_or(read("SystemProductName"), "Unknown Model"),
                    family: non_empty_or(read("SystemFamily"), "Standard PC"),
                    bios_version: non_empty_or(read("BIOSVersion"), "Unknown"),
                }
            }
            #[cfg(not(target_os = "windows"))]
            {
                HardwareSystemInfo {
                    manufacturer: "Unknown".to_string(),
                    model: "Unknown".to_string(),
                    family: "Unknown".to_string(),
                    bios_version: "Unknown".to_string(),
                }
            }
        })
        .clone()
}

fn non_empty_or(val: String, fallback: &str) -> String {
    if val.is_empty() {
        fallback.to_string()
    } else {
        val
    }
}

#[cfg(target_os = "windows")]
mod win_impl {
    use super::*;
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::process::Command;
    use windows_sys::core::GUID;
    use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
        SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW,
        SetupDiGetDeviceInterfaceDetailW, DIGCF_DEVICEINTERFACE, DIGCF_PRESENT,
        SP_DEVICE_INTERFACE_DATA, SP_DEVICE_INTERFACE_DETAIL_DATA_W,
    };
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    use windows_sys::Win32::System::Power::{
        BatteryDeviceName, BatteryInformation, BatteryManufactureName, GetSystemPowerStatus,
        BATTERY_INFORMATION, BATTERY_QUERY_INFORMATION, BATTERY_STATUS, BATTERY_WAIT_STATUS,
        IOCTL_BATTERY_QUERY_INFORMATION, IOCTL_BATTERY_QUERY_STATUS, IOCTL_BATTERY_QUERY_TAG,
        SYSTEM_POWER_STATUS,
    };
    use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
    use windows_sys::Win32::System::IO::DeviceIoControl;

    // Microsoft standard battery interface class GUID: {72631e54-78a4-11d0-bcf7-00aa00b7b32a}
    const GUID_DEVINTERFACE_BATTERY: GUID = GUID {
        data1: 0x72631e54,
        data2: 0x78a4,
        data3: 0x11d0,
        data4: [0xbc, 0xf7, 0x00, 0xaa, 0x00, 0xb7, 0xb3, 0x2a],
    };

    const GENERIC_READ_ACCESS: u32 = 0x8000_0000;
    const GENERIC_WRITE_ACCESS: u32 = 0x4000_0000;
    const LENOVO_IOCTL_ENERGY_MANAGEMENT: u32 = 0x8310_20F8;
    const ASUS_ATK_METHOD_ID_BATTERY_LIMIT: u32 = 0x0012_0057;
    const ASUS_IOCTL_DEVID_SET: u32 = 0x0022_240C;

    #[derive(Default)]
    pub struct DeepBatteryTelemetry {
        pub design_capacity_mwh: Option<u32>,
        pub full_charged_capacity_mwh: Option<u32>,
        pub remaining_capacity_mwh: Option<u32>,
        pub cycle_count: Option<u32>,
        pub rate_mw: Option<i32>,
        pub voltage_mv: Option<u32>,
        pub chemistry: Option<String>,
        pub battery_name: Option<String>,
        pub battery_vendor: Option<String>,
        pub power_state: u32,
    }

    fn to_wide(s: &str) -> Vec<u16> {
        OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    fn open_device_rw(path: &str) -> Option<HANDLE> {
        let wide = to_wide(path);
        let handle = unsafe {
            CreateFileW(
                wide.as_ptr(),
                GENERIC_READ_ACCESS | GENERIC_WRITE_ACCESS,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                std::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE || handle.is_null() {
            None
        } else {
            Some(handle)
        }
    }

    fn open_device_ro(path: &str) -> Option<HANDLE> {
        let wide = to_wide(path);
        let handle = unsafe {
            CreateFileW(
                wide.as_ptr(),
                GENERIC_READ_ACCESS,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                std::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE || handle.is_null() {
            None
        } else {
            Some(handle)
        }
    }

    fn run_hidden_powershell(script: &str) -> Option<String> {
        use std::os::windows::process::CommandExt;
        let out = Command::new("powershell")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-Command",
                script,
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
    }

    pub fn query_system_power_status() -> Option<SYSTEM_POWER_STATUS> {
        let mut sps: SYSTEM_POWER_STATUS = unsafe { std::mem::zeroed() };
        let ok = unsafe { GetSystemPowerStatus(&mut sps) };
        if ok != 0 {
            Some(sps)
        } else {
            None
        }
    }

    pub fn query_deep_battery_telemetry() -> DeepBatteryTelemetry {
        let mut result = DeepBatteryTelemetry::default();
        let cached_static = STATIC_BATTERY_CACHE
            .get_or_init(|| Mutex::new(None))
            .lock()
            .ok()
            .and_then(|g| g.clone());

        if let Some(ref st) = cached_static {
            result.design_capacity_mwh = st.design_capacity_mwh;
            result.full_charged_capacity_mwh = st.full_charged_capacity_mwh;
            result.cycle_count = st.cycle_count;
            result.chemistry = st.chemistry.clone();
            result.battery_name = st.battery_name.clone();
            result.battery_vendor = st.battery_vendor.clone();
        }

        let h_dev_info = unsafe {
            SetupDiGetClassDevsW(
                &GUID_DEVINTERFACE_BATTERY,
                std::ptr::null(),
                std::ptr::null_mut(),
                DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
            )
        };
        if h_dev_info == INVALID_HANDLE_VALUE as isize || h_dev_info == 0 {
            return result;
        }

        let mut index = 0u32;
        while index < 8 {
            let mut did: SP_DEVICE_INTERFACE_DATA = unsafe { std::mem::zeroed() };
            did.cbSize = std::mem::size_of::<SP_DEVICE_INTERFACE_DATA>() as u32;
            let enum_ok = unsafe {
                SetupDiEnumDeviceInterfaces(
                    h_dev_info,
                    std::ptr::null(),
                    &GUID_DEVINTERFACE_BATTERY,
                    index,
                    &mut did,
                )
            };
            index += 1;
            if enum_ok == 0 {
                break;
            }

            let mut required_size = 0u32;
            unsafe {
                SetupDiGetDeviceInterfaceDetailW(
                    h_dev_info,
                    &did,
                    std::ptr::null_mut(),
                    0,
                    &mut required_size,
                    std::ptr::null_mut(),
                );
            }
            if required_size == 0 || required_size > 4096 {
                continue;
            }

            let mut buf = vec![0u8; required_size as usize];
            let detail_ptr = buf.as_mut_ptr() as *mut SP_DEVICE_INTERFACE_DETAIL_DATA_W;
            unsafe {
                // cbSize is 8 on 64-bit Windows, 6 on 32-bit Windows
                (*detail_ptr).cbSize = if cfg!(target_pointer_width = "64") { 8 } else { 6 };
            }
            let detail_ok = unsafe {
                SetupDiGetDeviceInterfaceDetailW(
                    h_dev_info,
                    &did,
                    detail_ptr,
                    required_size,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                )
            };
            if detail_ok == 0 {
                continue;
            }

            let path_offset = std::mem::offset_of!(SP_DEVICE_INTERFACE_DETAIL_DATA_W, DevicePath);
            let wide_slice = unsafe {
                std::slice::from_raw_parts(
                    buf.as_ptr().add(path_offset) as *const u16,
                    (buf.len() - path_offset) / 2,
                )
            };
            let h_bat = unsafe {
                CreateFileW(
                    wide_slice.as_ptr(),
                    GENERIC_READ_ACCESS | GENERIC_WRITE_ACCESS,
                    FILE_SHARE_READ | FILE_SHARE_WRITE,
                    std::ptr::null(),
                    OPEN_EXISTING,
                    FILE_ATTRIBUTE_NORMAL,
                    std::ptr::null_mut(),
                )
            };
            if h_bat == INVALID_HANDLE_VALUE || h_bat.is_null() {
                continue;
            }

            let mut wait_timeout: u32 = 0;
            let mut bat_tag: u32 = 0;
            let mut bytes_ret: u32 = 0;
            let tag_ok = unsafe {
                DeviceIoControl(
                    h_bat,
                    IOCTL_BATTERY_QUERY_TAG,
                    &mut wait_timeout as *mut u32 as *mut _,
                    std::mem::size_of::<u32>() as u32,
                    &mut bat_tag as *mut u32 as *mut _,
                    std::mem::size_of::<u32>() as u32,
                    &mut bytes_ret,
                    std::ptr::null_mut(),
                )
            };

            if tag_ok != 0 && bat_tag != 0 {
                if cached_static.is_none() {
                    let mut bqi: BATTERY_QUERY_INFORMATION = unsafe { std::mem::zeroed() };
                    bqi.BatteryTag = bat_tag;
                    bqi.InformationLevel = BatteryInformation;

                    let mut bi: BATTERY_INFORMATION = unsafe { std::mem::zeroed() };
                    let bi_ok = unsafe {
                        DeviceIoControl(
                            h_bat,
                            IOCTL_BATTERY_QUERY_INFORMATION,
                            &mut bqi as *mut _ as *mut _,
                            std::mem::size_of::<BATTERY_QUERY_INFORMATION>() as u32,
                            &mut bi as *mut _ as *mut _,
                            std::mem::size_of::<BATTERY_INFORMATION>() as u32,
                            &mut bytes_ret,
                            std::ptr::null_mut(),
                        )
                    };
                    if bi_ok != 0 {
                        if bi.DesignedCapacity != 0 && bi.DesignedCapacity != u32::MAX {
                            result.design_capacity_mwh = Some(bi.DesignedCapacity);
                        }
                        if bi.FullChargedCapacity != 0 && bi.FullChargedCapacity != u32::MAX {
                            result.full_charged_capacity_mwh = Some(bi.FullChargedCapacity);
                        }
                        if bi.CycleCount > 0 {
                            result.cycle_count = Some(bi.CycleCount);
                        }
                        let chem = String::from_utf8_lossy(&bi.Chemistry)
                            .trim_matches('\0')
                            .trim()
                            .to_string();
                        if !chem.is_empty() {
                            result.chemistry = Some(chem);
                        }
                    }

                    bqi.InformationLevel = BatteryDeviceName;
                    let mut wbuf = [0u16; 128];
                    let name_ok = unsafe {
                        DeviceIoControl(
                            h_bat,
                            IOCTL_BATTERY_QUERY_INFORMATION,
                            &mut bqi as *mut _ as *mut _,
                            std::mem::size_of::<BATTERY_QUERY_INFORMATION>() as u32,
                            wbuf.as_mut_ptr() as *mut _,
                            (wbuf.len() * 2) as u32,
                            &mut bytes_ret,
                            std::ptr::null_mut(),
                        )
                    };
                    if name_ok != 0 && bytes_ret >= 2 {
                        let count = (bytes_ret as usize / 2).min(wbuf.len());
                        let s = String::from_utf16_lossy(&wbuf[..count])
                            .trim_matches('\0')
                            .trim()
                            .to_string();
                        if !s.is_empty() {
                            result.battery_name = Some(s);
                        }
                    }

                    bqi.InformationLevel = BatteryManufactureName;
                    let mut vbuf = [0u16; 128];
                    let ven_ok = unsafe {
                        DeviceIoControl(
                            h_bat,
                            IOCTL_BATTERY_QUERY_INFORMATION,
                            &mut bqi as *mut _ as *mut _,
                            std::mem::size_of::<BATTERY_QUERY_INFORMATION>() as u32,
                            vbuf.as_mut_ptr() as *mut _,
                            (vbuf.len() * 2) as u32,
                            &mut bytes_ret,
                            std::ptr::null_mut(),
                        )
                    };
                    if ven_ok != 0 && bytes_ret >= 2 {
                        let count = (bytes_ret as usize / 2).min(vbuf.len());
                        let s = String::from_utf16_lossy(&vbuf[..count])
                            .trim_matches('\0')
                            .trim()
                            .to_string();
                        if !s.is_empty() {
                            result.battery_vendor = Some(s);
                        }
                    }

                    if let Ok(mut cache) =
                        STATIC_BATTERY_CACHE.get_or_init(|| Mutex::new(None)).lock()
                    {
                        *cache = Some(StaticBatteryInfo {
                            design_capacity_mwh: result.design_capacity_mwh,
                            full_charged_capacity_mwh: result.full_charged_capacity_mwh,
                            cycle_count: result.cycle_count,
                            chemistry: result.chemistry.clone(),
                            battery_name: result.battery_name.clone(),
                            battery_vendor: result.battery_vendor.clone(),
                        });
                    }
                }

                let mut bws: BATTERY_WAIT_STATUS = unsafe { std::mem::zeroed() };
                bws.BatteryTag = bat_tag;
                let mut bs: BATTERY_STATUS = unsafe { std::mem::zeroed() };
                let bs_ok = unsafe {
                    DeviceIoControl(
                        h_bat,
                        IOCTL_BATTERY_QUERY_STATUS,
                        &mut bws as *mut _ as *mut _,
                        std::mem::size_of::<BATTERY_WAIT_STATUS>() as u32,
                        &mut bs as *mut _ as *mut _,
                        std::mem::size_of::<BATTERY_STATUS>() as u32,
                        &mut bytes_ret,
                        std::ptr::null_mut(),
                    )
                };
                if bs_ok != 0 {
                    result.power_state = bs.PowerState;
                    if bs.Capacity != u32::MAX {
                        result.remaining_capacity_mwh = Some(bs.Capacity);
                    }
                    if bs.Voltage != u32::MAX {
                        result.voltage_mv = Some(bs.Voltage);
                    }
                    if bs.Rate != i32::MIN {
                        result.rate_mw = Some(bs.Rate);
                    }
                }
            }

            unsafe {
                let _ = CloseHandle(h_bat);
            }

            if result.design_capacity_mwh.is_some() || result.remaining_capacity_mwh.is_some() {
                break;
            }
        }

        unsafe {
            let _ = SetupDiDestroyDeviceInfoList(h_dev_info);
        }
        result
    }

    // =========================================================================
    // Lenovo Energy Management (AcpiVpc.sys / \\.\EnergyDrv) — IOCTL 0x831020F8
    // Verified from installed Vantage PowerBattery.dll (CConservationMode):
    //   Query  : in = [0xFF], out = u32 -> conservation active if (out & 0x20) != 0
    //   Enable : in = [0x03]
    //   Disable: in = [0x05]
    // =========================================================================
    fn lenovo_energydrv_query() -> Option<bool> {
        let handle = open_device_rw("\\\\.\\EnergyDrv")
            .or_else(|| open_device_ro("\\\\.\\EnergyDrv"))?;
        let mut in_buf: [u8; 1] = [0xFF];
        let mut out_val: u32 = 0;
        let mut bytes_ret: u32 = 0;
        let ok = unsafe {
            DeviceIoControl(
                handle,
                LENOVO_IOCTL_ENERGY_MANAGEMENT,
                in_buf.as_mut_ptr() as *mut _,
                1,
                &mut out_val as *mut u32 as *mut _,
                4,
                &mut bytes_ret,
                std::ptr::null_mut(),
            )
        };
        unsafe {
            let _ = CloseHandle(handle);
        }
        if ok != 0 && bytes_ret >= 4 {
            Some((out_val & 0x20) != 0)
        } else {
            None
        }
    }

    fn lenovo_energydrv_set(enable: bool) -> Result<bool, String> {
        let handle = open_device_rw("\\\\.\\EnergyDrv").ok_or_else(|| {
            "Could not open Lenovo EnergyDrv (\\\\.\\EnergyDrv). Ensure Lenovo ACPI Power Driver is active."
                .to_string()
        })?;
        let mut in_buf: [u8; 1] = [if enable { 0x03 } else { 0x05 }];
        let mut out_val: u32 = 0;
        let mut bytes_ret: u32 = 0;
        let ok = unsafe {
            DeviceIoControl(
                handle,
                LENOVO_IOCTL_ENERGY_MANAGEMENT,
                in_buf.as_mut_ptr() as *mut _,
                1,
                &mut out_val as *mut u32 as *mut _,
                4,
                &mut bytes_ret,
                std::ptr::null_mut(),
            )
        };
        unsafe {
            let _ = CloseHandle(handle);
        }
        if ok == 0 {
            return Err("Lenovo EnergyDrv rejected the charge-lock IOCTL.".to_string());
        }
        // Small EC settle pause before reading hardware truth back
        std::thread::sleep(std::time::Duration::from_millis(80));
        Ok(lenovo_energydrv_query().unwrap_or(enable))
    }

    // =========================================================================
    // Lenovo ThinkPad WMI (`root\WMI` Lenovo_BiosSetting / Lenovo_SetBiosSetting)
    // =========================================================================
    fn thinkpad_wmi_available() -> bool {
        let script = r#"
$s = Get-CimInstance -Namespace root\WMI -ClassName Lenovo_BiosSetting -ErrorAction SilentlyContinue |
  Where-Object { $_.CurrentSetting -match 'Charge|Threshold' } | Select-Object -First 1
if ($s) { 'OK' }
"#;
        run_hidden_powershell(script).as_deref() == Some("OK")
    }

    fn thinkpad_wmi_query() -> Option<bool> {
        let script = r#"
$s = Get-CimInstance -Namespace root\WMI -ClassName Lenovo_BiosSetting -ErrorAction SilentlyContinue |
  Where-Object { $_.CurrentSetting -match 'BatteryChargeThreshold|ChargeStopControl' } | Select-Object -First 1
if ($s) { $s.CurrentSetting }
"#;
        let out = run_hidden_powershell(script)?;
        Some(out.contains("60") || out.to_ascii_lowercase().contains("enable"))
    }

    // =========================================================================
    // ASUS ATK ACPI (`\\.\ATKACPI`) — Battery Health Charging RSOC 60% / 100%
    // =========================================================================
    fn asus_atk_available() -> bool {
        open_device_rw("\\\\.\\ATKACPI").map(|h| {
            unsafe { let _ = CloseHandle(h); }
            true
        }).unwrap_or(false)
    }

    fn asus_atk_set_limit(enable_60: bool) -> Result<bool, String> {
        let handle = open_device_rw("\\\\.\\ATKACPI")
            .ok_or_else(|| "ASUS ATKACPI interface is unavailable (elevated privileges may be required).".to_string())?;
        // DEVID = 0x00120057 (RSOC battery limit), arg0 = 60 or 100
        let limit: u32 = if enable_60 { 60 } else { 100 };
        let mut in_buf = [0u8; 16];
        in_buf[0..4].copy_from_slice(&0x5354_5344u32.to_le_bytes()); // 'DSTS'/'DEVS'
        in_buf[4..8].copy_from_slice(&8u32.to_le_bytes());
        in_buf[8..12].copy_from_slice(&ASUS_ATK_METHOD_ID_BATTERY_LIMIT.to_le_bytes());
        in_buf[12..16].copy_from_slice(&limit.to_le_bytes());
        let mut out_buf = [0u8; 16];
        let mut bytes_ret: u32 = 0;
        let ok = unsafe {
            DeviceIoControl(
                handle,
                ASUS_IOCTL_DEVID_SET,
                in_buf.as_mut_ptr() as *mut _,
                in_buf.len() as u32,
                out_buf.as_mut_ptr() as *mut _,
                out_buf.len() as u32,
                &mut bytes_ret,
                std::ptr::null_mut(),
            )
        };
        unsafe { let _ = CloseHandle(handle); }
        if ok == 0 {
            return Err("ASUS ATKACPI charge-limit call failed.".to_string());
        }
        Ok(enable_60)
    }

    // =========================================================================
    // Dell Command | Monitor WMI (`root\dcim\sysman`)
    // =========================================================================
    fn dell_wmi_query() -> Option<bool> {
        let script = r#"
$c = Get-CimInstance -Namespace root\dcim\sysman -ClassName DCIM_BIOSEnumeration -ErrorAction SilentlyContinue |
  Where-Object { $_.AttributeName -eq 'Primary Battery Charge Configuration' } | Select-Object -First 1
if ($c) { ($c.CurrentValue -join ',') }
"#;
        let val = run_hidden_powershell(script)?;
        if val.is_empty() {
            return None;
        }
        Some(val.contains("Custom") || val.contains("PrimarilyACUse"))
    }

    pub fn detect_backend_fresh(sys: &HardwareSystemInfo) -> DetectedBackend {
        let vendor_upper = sys.manufacturer.to_ascii_uppercase();
        let family_upper = sys.family.to_ascii_uppercase();

        // 1. Direct Lenovo EnergyDrv kernel driver check (works on IdeaPad/Legion/Yoga worldwide)
        if let Some(_state) = lenovo_energydrv_query() {
            return DetectedBackend {
                kind: ChargeLockBackend::LenovoEnergyDrv,
                label: "Lenovo EnergyDrv ACPI".to_string(),
                note: format!(
                    "Connected directly to Lenovo Virtual Power Controller (\\\\.\\EnergyDrv) on {} {}.",
                    sys.manufacturer, sys.model
                ),
                target_percent: 60,
            };
        }

        // 2. ThinkPad WMI BIOS check
        if vendor_upper.contains("LENOVO")
            && (family_upper.contains("THINKPAD") || thinkpad_wmi_available())
        {
            if thinkpad_wmi_available() {
                return DetectedBackend {
                    kind: ChargeLockBackend::LenovoThinkPadWmi,
                    label: "Lenovo ThinkPad WMI".to_string(),
                    note: "Connected to ThinkPad BIOS charge threshold interface.".to_string(),
                    target_percent: 60,
                };
            }
            return DetectedBackend {
                kind: ChargeLockBackend::Unsupported,
                label: "Lenovo (Driver Needed)".to_string(),
                note: "Lenovo hardware detected, but neither EnergyDrv nor ThinkPad PowerMgr WMI is installed on this Windows setup."
                    .to_string(),
                target_percent: 60,
            };
        }

        // 3. ASUS ATKACPI check
        if vendor_upper.contains("ASUS") && asus_atk_available() {
            return DetectedBackend {
                kind: ChargeLockBackend::AsusAtkAcpi,
                label: "ASUS ATKACPI".to_string(),
                note: "Connected to ASUS ATKACPI Battery Health Charging interface.".to_string(),
                target_percent: 60,
            };
        }

        // 4. Dell Command WMI check
        if vendor_upper.contains("DELL") && dell_wmi_query().is_some() {
            return DetectedBackend {
                kind: ChargeLockBackend::DellCommandWmi,
                label: "Dell SMBIOS WMI".to_string(),
                note: "Connected to Dell Command | Monitor BIOS charge configuration.".to_string(),
                target_percent: 60,
            };
        }

        DetectedBackend {
            kind: ChargeLockBackend::Unsupported,
            label: "Read-Only Telemetry".to_string(),
            note: format!(
                "{} {} detected. Live battery monitoring works globally; 60% hardware charge lock requires vendor ACPI/driver support (Lenovo EnergyDrv, ASUS ATKACPI, or Dell Command).",
                sys.manufacturer, sys.model
            ),
            target_percent: 60,
        }
    }

    pub fn query_lock_state(backend: &DetectedBackend) -> Result<Option<bool>, String> {
        match backend.kind {
            ChargeLockBackend::LenovoEnergyDrv => {
                lenovo_energydrv_query().map(Some).ok_or_else(|| {
                    "Lenovo EnergyDrv disconnected or not responding.".to_string()
                })
            }
            ChargeLockBackend::LenovoThinkPadWmi => {
                thinkpad_wmi_query().map(Some).ok_or_else(|| {
                    "ThinkPad WMI charge interface unavailable.".to_string()
                })
            }
            ChargeLockBackend::AsusAtkAcpi => Ok(None),
            ChargeLockBackend::DellCommandWmi => {
                dell_wmi_query().map(Some).ok_or_else(|| {
                    "Dell BIOS WMI interface disconnected.".to_string()
                })
            }
            ChargeLockBackend::Unsupported => Ok(None),
        }
    }

    pub fn apply_lock_state(backend: &DetectedBackend, enable: bool) -> Result<bool, String> {
        match backend.kind {
            ChargeLockBackend::LenovoEnergyDrv => {
                let actual = lenovo_energydrv_set(enable)?;
                if actual != enable {
                    return Err(format!(
                        "Hardware firmware did not confirm {} state.",
                        if enable { "LOCK" } else { "UNLOCK" }
                    ));
                }
                Ok(actual)
            }
            ChargeLockBackend::AsusAtkAcpi => asus_atk_set_limit(enable),
            ChargeLockBackend::LenovoThinkPadWmi => Err(
                "ThinkPad BIOS threshold changes via WMI require elevated/Lenovo Power Manager access.".to_string(),
            ),
            ChargeLockBackend::DellCommandWmi => Err(
                "Dell BIOS charge configuration requires Dell Command | Configure privileges.".to_string(),
            ),
            ChargeLockBackend::Unsupported => Err(backend.note.clone()),
        }
    }
}

fn backend_slot() -> &'static Mutex<Option<DetectedBackend>> {
    BACKEND_CACHE.get_or_init(|| Mutex::new(None))
}

fn get_or_detect_backend(sys: &HardwareSystemInfo) -> DetectedBackend {
    if let Ok(mut guard) = backend_slot().lock() {
        if let Some(ref b) = *guard {
            return b.clone();
        }
        #[cfg(target_os = "windows")]
        let detected = win_impl::detect_backend_fresh(sys);
        #[cfg(not(target_os = "windows"))]
        let detected = DetectedBackend {
            kind: ChargeLockBackend::Unsupported,
            label: "Unsupported OS".to_string(),
            note: "Windows required.".to_string(),
            target_percent: 60,
        };
        *guard = Some(detected.clone());
        return detected;
    }
    #[cfg(target_os = "windows")]
    {
        win_impl::detect_backend_fresh(sys)
    }
    #[cfg(not(target_os = "windows"))]
    {
        DetectedBackend {
            kind: ChargeLockBackend::Unsupported,
            label: "Unsupported OS".to_string(),
            note: "Windows required.".to_string(),
            target_percent: 60,
        }
    }
}

pub fn refresh_hardware_probe() -> BatterySnapshot {
    if let Ok(mut guard) = backend_slot().lock() {
        *guard = None;
    }
    if let Ok(mut st) = STATIC_BATTERY_CACHE.get_or_init(|| Mutex::new(None)).lock() {
        *st = None;
    }
    read_battery_snapshot()
}

static SAMPLE_HISTORY: OnceLock<Mutex<VecDeque<(u64, u8)>>> = OnceLock::new();

fn evaluate_health_anomaly(
    now_ms: u64,
    battery_present: bool,
    level_percent: u8,
    ac_plugged: bool,
    critical_flag: bool,
    voltage_mv: Option<u32>,
    health_percent: Option<u8>,
) -> (String, Option<String>) {
    if !battery_present {
        return ("ok".to_string(), None);
    }

    let hist = SAMPLE_HISTORY.get_or_init(|| Mutex::new(VecDeque::with_capacity(12)));
    let mut sudden_drop = false;
    if let Ok(mut q) = hist.lock() {
        for &(ts, prev_pct) in q.iter() {
            if now_ms.saturating_sub(ts) <= 45_000 && prev_pct >= level_percent.saturating_add(15) {
                sudden_drop = true;
                break;
            }
        }
        q.push_back((now_ms, level_percent));
        if q.len() > 12 {
            q.pop_front();
        }
    }

    if sudden_drop {
        return (
            "critical".to_string(),
            Some("Sudden battery drop detected (cell/calibration fault) — auto-lock paused.".to_string()),
        );
    }
    if critical_flag && (ac_plugged || level_percent > 15) {
        return (
            "critical".to_string(),
            Some("Critical battery hardware fault signaled — auto-lock paused.".to_string()),
        );
    }
    if voltage_mv == Some(0) {
        return (
            "warn".to_string(),
            Some("Battery voltage reported 0 mV (BMS sensor anomaly).".to_string()),
        );
    }
    if health_percent.is_some_and(|h| h < 50) {
        return (
            "warn".to_string(),
            Some("Severe battery wear detected (<50% design capacity remaining).".to_string()),
        );
    }
    ("ok".to_string(), None)
}

pub fn read_battery_snapshot() -> BatterySnapshot {
    read_battery_snapshot_mode(true)
}

/// Fast lightweight read (`GetSystemPowerStatus` + 1-byte driver query) for background ticks;
/// pass `include_deep = true` when UI is visible or on full refresh.
pub fn read_battery_snapshot_mode(include_deep: bool) -> BatterySnapshot {
    let sys = get_hardware_system_info();
    let mut backend = get_or_detect_backend(&sys);
    let now_ms = now_epoch_ms();

    #[cfg(target_os = "windows")]
    {
        let sps = win_impl::query_system_power_status();
        let deep = if include_deep {
            win_impl::query_deep_battery_telemetry()
        } else {
            win_impl::DeepBatteryTelemetry::default()
        };

        let (
            battery_present,
            level_percent,
            ac_plugged,
            battery_saver,
            remaining_seconds,
            charging_flag,
            critical_flag,
        ) = if let Some(s) = sps {
            let no_sys_bat = (s.BatteryFlag & 128) != 0 || s.BatteryLifePercent == 255;
            let pct = if s.BatteryLifePercent <= 100 {
                s.BatteryLifePercent
            } else {
                0
            };
            let ac = s.ACLineStatus == 1;
            let chg = (s.BatteryFlag & 8) != 0 || (deep.power_state & 0x0000_0002) != 0;
            let crit = (s.BatteryFlag & 4) != 0;
            let rem = if s.BatteryLifeTime != u32::MAX {
                Some(s.BatteryLifeTime)
            } else {
                None
            };
            (!no_sys_bat, pct, ac, (s.SystemStatusFlag & 1) != 0, rem, chg, crit)
        } else {
            (false, 0, true, false, None, false, false)
        };

        let is_discharging = !ac_plugged && (deep.power_state & 0x0000_0004) != 0;
        let health_percent = match (deep.design_capacity_mwh, deep.full_charged_capacity_mwh) {
            (Some(d), Some(f)) if d > 0 => Some(((f as f64 / d as f64) * 100.0).clamp(1.0, 100.0).round() as u8),
            _ => None,
        };

        let (health_severity, health_alert) = evaluate_health_anomaly(
            now_ms,
            battery_present,
            level_percent,
            ac_plugged,
            critical_flag,
            deep.voltage_mv,
            health_percent,
        );

        let mut lock_supported = backend.kind != ChargeLockBackend::Unsupported;
        let (lock_enabled, mut connection_phase, mut connection_error) = if !lock_supported {
            (None, "unsupported".to_string(), None)
        } else {
            match win_impl::query_lock_state(&backend) {
                Ok(state) => (state, "connected".to_string(), None),
                Err(first_err) => {
                    // Failsafe fallback: invalidate backend cache once and re-probe hardware
                    if let Ok(mut guard) = backend_slot().lock() {
                        *guard = None;
                    }
                    backend = get_or_detect_backend(&sys);
                    lock_supported = backend.kind != ChargeLockBackend::Unsupported;
                    if !lock_supported {
                        (None, "disconnected".to_string(), Some(first_err))
                    } else {
                        match win_impl::query_lock_state(&backend) {
                            Ok(state) => (state, "connected".to_string(), None),
                            Err(err) => (None, "disconnected".to_string(), Some(err)),
                        }
                    }
                }
            }
        };

        if sps.is_none() {
            connection_phase = "error".to_string();
            connection_error = Some("Windows Power Status API failed to respond.".to_string());
        } else if health_severity == "critical" {
            connection_phase = "error".to_string();
            connection_error = health_alert.clone();
        }

        BatterySnapshot {
            battery_present,
            level_percent,
            ac_plugged,
            is_charging: charging_flag,
            is_discharging,
            battery_saver,
            remaining_seconds,
            design_capacity_mwh: deep.design_capacity_mwh,
            full_charged_capacity_mwh: deep.full_charged_capacity_mwh,
            remaining_capacity_mwh: deep.remaining_capacity_mwh,
            health_percent,
            cycle_count: deep.cycle_count,
            rate_mw: deep.rate_mw,
            voltage_mv: deep.voltage_mv,
            chemistry: deep.chemistry,
            battery_name: deep.battery_name,
            battery_vendor: deep.battery_vendor,
            system: sys,
            lock_supported,
            lock_enabled,
            lock_target_percent: backend.target_percent,
            lock_backend: format!("{:?}", backend.kind),
            lock_backend_label: backend.label,
            lock_note: backend.note,
            connection_phase,
            connection_error,
            health_severity,
            health_alert,
            updated_epoch_ms: now_ms,
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        BatterySnapshot {
            battery_present: false,
            level_percent: 0,
            ac_plugged: true,
            is_charging: false,
            is_discharging: false,
            battery_saver: false,
            remaining_seconds: None,
            design_capacity_mwh: None,
            full_charged_capacity_mwh: None,
            remaining_capacity_mwh: None,
            health_percent: None,
            cycle_count: None,
            rate_mw: None,
            voltage_mv: None,
            chemistry: None,
            battery_name: None,
            battery_vendor: None,
            system: sys,
            lock_supported: false,
            lock_enabled: None,
            lock_target_percent: 60,
            lock_backend: "Unsupported".to_string(),
            lock_backend_label: backend.label,
            lock_note: backend.note,
            connection_phase: "unsupported".to_string(),
            connection_error: None,
            health_severity: "ok".to_string(),
            health_alert: None,
            updated_epoch_ms: now_ms,
        }
    }
}

pub fn set_charge_lock(enable: bool) -> Result<BatterySnapshot, String> {
    let sys = get_hardware_system_info();
    let backend = get_or_detect_backend(&sys);
    #[cfg(target_os = "windows")]
    {
        let _applied = win_impl::apply_lock_state(&backend, enable)?;
        Ok(read_battery_snapshot())
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = enable;
        let _ = backend;
        Err("Battery lock is only supported on Windows.".to_string())
    }
}

/// Zero-duplicate-poll dynamic charge-threshold reconciler using an already-read snapshot.
pub fn reconcile_dynamic_lock_from(
    snap: &BatterySnapshot,
    desired_enabled: bool,
    target_percent: u8,
) -> Option<BatterySnapshot> {
    if !desired_enabled
        || !snap.lock_supported
        || !snap.battery_present
        || snap.health_severity == "critical"
    {
        return None;
    }
    let cur_lock = snap.lock_enabled?;
    let target = target_percent.clamp(1, 90);

    if target <= 60 {
        if !cur_lock {
            return set_charge_lock(true).ok();
        }
    } else if snap.level_percent >= target && !cur_lock {
        return set_charge_lock(true).ok();
    } else if snap.ac_plugged && snap.level_percent <= target.saturating_sub(3) && cur_lock {
        return set_charge_lock(false).ok();
    }
    None
}

pub fn reconcile_dynamic_lock(desired_enabled: bool, target_percent: u8) -> Option<BatterySnapshot> {
    if !desired_enabled {
        return None;
    }
    let snap = read_battery_snapshot_mode(false);
    reconcile_dynamic_lock_from(&snap, desired_enabled, target_percent)
}

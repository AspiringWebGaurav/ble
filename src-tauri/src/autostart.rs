#[cfg(target_os = "windows")]
use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_WRITE};
#[cfg(target_os = "windows")]
use winreg::RegKey;

const RUN_KEY_PATH: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const RUN_VALUE_NAME: &str = "BLE";

pub fn is_autostart_registered() -> bool {
    #[cfg(target_os = "windows")]
    {
        if let Ok(key) = RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(RUN_KEY_PATH, KEY_READ)
            && let Ok(val) = key.get_value::<String, _>(RUN_VALUE_NAME)
        {
            return !val.trim().is_empty();
        }
    }
    false
}

pub fn sync_autostart(enabled: bool) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        let (key, _) = RegKey::predef(HKEY_CURRENT_USER)
            .create_subkey_with_flags(RUN_KEY_PATH, KEY_WRITE)
            .map_err(|e| format!("Failed opening Run registry key: {}", e))?;

        if enabled {
            let exe = std::env::current_exe()
                .map_err(|e| format!("Failed resolving current exe: {}", e))?;
            let cmd = format!("\"{}\" --minimized", exe.display());
            key.set_value(RUN_VALUE_NAME, &cmd)
                .map_err(|e| format!("Failed setting autostart value: {}", e))?;
        } else {
            let _ = key.delete_value(RUN_VALUE_NAME);
        }
    }
    Ok(())
}

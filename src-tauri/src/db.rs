use redb::{Database, ReadableDatabase, TableDefinition};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const SETTINGS_TABLE: TableDefinition<&str, &str> = TableDefinition::new("settings");
const META_TABLE: TableDefinition<&str, &str> = TableDefinition::new("meta");

fn default_target_lock_percent() -> u8 {
    60
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    pub dark_mode: bool,
    pub autostart_enabled: bool,
    pub minimize_to_tray: bool,
    pub enforce_lock_on_wake: bool,
    pub desired_lock_enabled: bool,
    #[serde(default = "default_target_lock_percent")]
    pub target_lock_percent: u8,
    pub agreement_accepted: bool,
    pub agreement_accepted_hwid: Option<String>,
    pub agreement_accepted_at: Option<u64>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            dark_mode: detect_windows_dark_theme(),
            autostart_enabled: true,
            minimize_to_tray: true,
            enforce_lock_on_wake: true,
            desired_lock_enabled: false,
            target_lock_percent: 60,
            agreement_accepted: false,
            agreement_accepted_hwid: None,
            agreement_accepted_at: None,
        }
    }
}

fn detect_windows_dark_theme() -> bool {
    #[cfg(target_os = "windows")]
    {
        use winreg::enums::HKEY_CURRENT_USER;
        use winreg::RegKey;
        if let Ok(key) = RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize")
            && let Ok(val) = key.get_value::<u32, _>("AppsUseLightTheme")
        {
            return val == 0;
        }
    }
    false
}

pub fn default_data_dir() -> PathBuf {
    if let Ok(local) = std::env::var("LOCALAPPDATA")
        && !local.trim().is_empty()
    {
        return PathBuf::from(local).join("BLE");
    }
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
        .join("BLEData")
}

#[derive(Clone)]
pub struct BleDb {
    db: Arc<Database>,
    pub data_dir: PathBuf,
}

impl BleDb {
    pub fn open_default() -> Result<Self, String> {
        let dir = default_data_dir();
        Self::open_in(&dir)
    }

    pub fn open_in(data_dir: &Path) -> Result<Self, String> {
        std::fs::create_dir_all(data_dir)
            .map_err(|e| format!("Failed creating data dir {}: {}", data_dir.display(), e))?;
        let db_path = data_dir.join("ble.db");
        let db = Database::create(&db_path)
            .map_err(|e| format!("Failed opening redb database {}: {}", db_path.display(), e))?;

        let write_txn = db.begin_write().map_err(|e| e.to_string())?;
        {
            let _ = write_txn.open_table(SETTINGS_TABLE).map_err(|e| e.to_string())?;
            let _ = write_txn.open_table(META_TABLE).map_err(|e| e.to_string())?;
        }
        write_txn.commit().map_err(|e| e.to_string())?;

        Ok(Self {
            db: Arc::new(db),
            data_dir: data_dir.to_path_buf(),
        })
    }

    pub fn get_settings(&self) -> Result<AppSettings, String> {
        let read_txn = self.db.begin_read().map_err(|e| e.to_string())?;
        let table = read_txn.open_table(SETTINGS_TABLE).map_err(|e| e.to_string())?;
        if let Some(guard) = table.get("app_settings").map_err(|e| e.to_string())?
            && let Ok(parsed) = serde_json::from_str::<AppSettings>(guard.value())
        {
            return Ok(parsed);
        }
        Ok(AppSettings::default())
    }

    pub fn save_settings(&self, settings: &AppSettings) -> Result<(), String> {
        let json = serde_json::to_string(settings).map_err(|e| e.to_string())?;
        let write_txn = self.db.begin_write().map_err(|e| e.to_string())?;
        {
            let mut table = write_txn.open_table(SETTINGS_TABLE).map_err(|e| e.to_string())?;
            table.insert("app_settings", json.as_str()).map_err(|e| e.to_string())?;
        }
        write_txn.commit().map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn get_meta(&self, key: &str) -> Option<String> {
        let read_txn = self.db.begin_read().ok()?;
        let table = read_txn.open_table(META_TABLE).ok()?;
        let guard = table.get(key).ok()??;
        Some(guard.value().to_string())
    }

    pub fn set_meta(&self, key: &str, value: &str) -> Result<(), String> {
        let write_txn = self.db.begin_write().map_err(|e| e.to_string())?;
        {
            let mut table = write_txn.open_table(META_TABLE).map_err(|e| e.to_string())?;
            table.insert(key, value).map_err(|e| e.to_string())?;
        }
        write_txn.commit().map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn wipe_user_data(&self) -> Result<(), String> {
        let defaults = AppSettings::default();
        self.save_settings(&defaults)
    }
}

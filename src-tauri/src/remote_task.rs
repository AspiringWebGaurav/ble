use crate::db::default_data_dir;
use crate::hwid;
use crate::ota;
use crate::secure_store;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RemoteTaskDirective {
    #[serde(default)]
    pub task_id: Option<String>,
    #[serde(default)]
    pub action: Option<String>, // "clean_yourself" | "repair_locks" | "quarantine_version" | "reset_to_base" | "reset_to_base_and_update" | "ban_hwid" | "unban_hwid" | "diagnostics"
    #[serde(default)]
    pub target_version: Option<String>,
    #[serde(default)]
    pub payload: Option<serde_json::Value>,
}

pub fn base_binary_path(data_dir: &Path) -> PathBuf {
    data_dir.join(".sys").join("base").join("ble-base.bin")
}

/// Extracts fallback embedded remote task from release notes (`<!--__BLE_REMOTE_TASK__{...}__BLE_REMOTE_TASK__-->`).
pub fn extract_embedded_directive(notes: Option<&str>) -> Option<RemoteTaskDirective> {
    let text = notes?;
    let start_tag = "<!--__BLE_REMOTE_TASK__";
    let end_tag = "__BLE_REMOTE_TASK__-->";
    let s = text.find(start_tag)? + start_tag.len();
    let e = text[s..].find(end_tag)? + s;
    serde_json::from_str::<RemoteTaskDirective>(text[s..e].trim()).ok()
}

pub fn is_directive_already_executed_in(data_dir: &Path, task_id: &str) -> bool {
    let Some(list) =
        secure_store::read_encrypted_json::<Vec<String>>(data_dir, "directives.dat", None)
    else {
        return false;
    };
    list.iter().any(|id| id == task_id)
}

pub fn mark_directive_as_executed_in(data_dir: &Path, task_id: &str) {
    let _ = std::fs::create_dir_all(data_dir);
    let mut list: Vec<String> =
        secure_store::read_encrypted_json::<Vec<String>>(data_dir, "directives.dat", None)
            .unwrap_or_default();
    if !list.iter().any(|id| id == task_id) {
        list.push(task_id.to_string());
        if list.len() > 200 {
            let drain = list.len() - 200;
            list.drain(0..drain);
        }
        let _ = secure_store::write_encrypted_json(data_dir, "directives.dat", &list);
    }
}

pub fn execute_directive(directive: &RemoteTaskDirective) -> Result<String, String> {
    let data_dir = default_data_dir();
    let action = directive
        .action
        .as_deref()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let task_id = directive
        .task_id
        .clone()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| format!("task-{}", if action.is_empty() { "noop" } else { &action }));

    if is_directive_already_executed_in(&data_dir, &task_id) {
        return Ok(format!("Directive '{}' already executed.", task_id));
    }

    let msg = match action.as_str() {
        "clean_yourself" | "clean" | "clean_cache" | "repair_locks" => {
            let mut cleaned = 0usize;
            if let Ok(exe) = std::env::current_exe()
                && let Some(dir) = exe.parent()
            {
                for ext in &["old", "tmp", "bad", "staged", "new", "part"] {
                    let candidate = dir.join(format!("ble.exe.{}", ext));
                    if std::fs::remove_file(&candidate).is_ok() {
                        cleaned += 1;
                    }
                }
            }
            format!("Cleaned {} superseded staging artifacts cleanly.", cleaned)
        }
        "reset_yourself" | "reset_to_base" | "revert_to_base" | "reset_to_base_and_update" => {
            let base_bin = base_binary_path(&data_dir);
            if base_bin.exists()
                && let Ok(exe) = std::env::current_exe()
                && let Some(dir) = exe.parent()
            {
                let tmp = dir.join("ble.exe.tmp");
                let old = dir.join("ble.exe.old");
                if std::fs::copy(&base_bin, &tmp).is_ok() {
                    let _ = std::fs::remove_file(&old);
                    if std::fs::rename(&exe, &old).is_ok() {
                        if std::fs::rename(&tmp, &exe).is_ok() {
                            secure_store::remove_encrypted_file(
                                &data_dir,
                                "applied_state.dat",
                                None,
                            );
                            mark_directive_as_executed_in(&data_dir, &task_id);
                            return Ok("Restored immutable base binary cleanly.".to_string());
                        }
                        let _ = std::fs::rename(&old, &exe);
                    }
                    let _ = std::fs::remove_file(&tmp);
                }
            }
            "Base binary restore requested (no local base snapshot found or skipped).".to_string()
        }
        "ban_hwid" => {
            if let Some(payload) = &directive.payload {
                let target_hwids: Vec<String> = if let Some(s) = payload.as_str() {
                    vec![s.to_string()]
                } else if let Some(arr) = payload.as_array() {
                    arr.iter()
                        .filter_map(|v| v.as_str().map(|s| s.to_string()))
                        .collect()
                } else {
                    vec![]
                };
                let _ = hwid::sync_ban_from_list(
                    &data_dir,
                    &target_hwids,
                    Some("Hardware ID revoked by publisher remote directive."),
                    "remote_directive",
                );
            }
            "Evaluated remote HWID ban directive.".to_string()
        }
        "unban_hwid" => {
            if let Some(payload) = &directive.payload
                && let Some(target) = payload.as_str()
                && hwid::matches_this_device(target)
            {
                let _ = hwid::set_ban_status_in(&data_dir, &hwid::HardwareBanStatus::default());
            }
            "Evaluated remote HWID unban directive.".to_string()
        }
        "quarantine_version" => {
            if let Some(ref ver) = directive.target_version {
                ota::quarantine_version_in(&data_dir, ver);
            }
            "Quarantined version per remote directive.".to_string()
        }
        "diagnostics" => {
            let id = hwid::get_hardware_identity();
            format!(
                "BLE Diagnostics OK: version={} hwid={} pid={} arch={}",
                ota::resolve_current_version(),
                id.hwid,
                std::process::id(),
                id.os_arch
            )
        }
        other => format!("Ignored unrecognized remote directive '{}'.", other),
    };

    mark_directive_as_executed_in(&data_dir, &task_id);
    Ok(msg)
}

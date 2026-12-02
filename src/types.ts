export interface HardwareSystemInfo {
  manufacturer: string;
  model: string;
  family: string;
  bios_version: string;
}

export interface BatterySnapshot {
  battery_present: boolean;
  level_percent: number;
  ac_plugged: boolean;
  is_charging: boolean;
  is_discharging: boolean;
  battery_saver: boolean;
  remaining_seconds: number | null;
  design_capacity_mwh: number | null;
  full_charged_capacity_mwh: number | null;
  remaining_capacity_mwh: number | null;
  health_percent: number | null;
  cycle_count: number | null;
  rate_mw: number | null;
  voltage_mv: number | null;
  chemistry: string | null;
  battery_name: string | null;
  battery_vendor: string | null;
  system: HardwareSystemInfo;
  lock_supported: boolean;
  lock_enabled: boolean | null;
  lock_target_percent: number;
  lock_backend: string;
  lock_backend_label: string;
  lock_note: string;
  connection_phase: 'connected' | 'disconnected' | 'error' | 'unsupported';
  connection_error: string | null;
  health_severity: 'ok' | 'warn' | 'critical';
  health_alert: string | null;
  updated_epoch_ms: number;
}

export interface HardwareIdentity {
  hwid: string;
  fingerprint: string;
  machine_name: string;
  os_arch: string;
  cpu_cores: number;
}

export interface HardwareBanStatus {
  is_banned: boolean;
  reason: string | null;
  banned_at_epoch_ms: number | null;
  source: string | null;
}

export interface AppSettings {
  dark_mode: boolean;
  autostart_enabled: boolean;
  minimize_to_tray: boolean;
  enforce_lock_on_wake: boolean;
  desired_lock_enabled: boolean;
  target_lock_percent: number;
  agreement_accepted: boolean;
  agreement_accepted_hwid: string | null;
  agreement_accepted_at: number | null;
}

export interface UpdateStatus {
  state:
    | 'idle'
    | 'checking'
    | 'available'
    | 'up_to_date'
    | 'downloading'
    | 'verifying'
    | 'queued'
    | 'patching'
    | 'installing'
    | 'restarting'
    | 'error';
  current_version: string;
  latest_version: string | null;
  progress_pct: number | null;
  speed: string | null;
  notes: string | null;
  message: string | null;
  checked_epoch_ms: number | null;
  manual: boolean;
}

export interface RescueState {
  healed_count: number;
  last_rescue_reason: string | null;
  last_rescue_epoch_ms: number | null;
  safe_mode: boolean;
}

export interface AppBootstrap {
  version: string;
  hwid: HardwareIdentity;
  ban_status: HardwareBanStatus;
  autostart_registered: boolean;
  settings: AppSettings;
  battery: BatterySnapshot;
  update_status: UpdateStatus;
  rescue: RescueState;
  agreement_text: string;
}

export type ActiveTab = 'battery' | 'agreement' | 'settings';

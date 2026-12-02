import { invoke } from '@tauri-apps/api/core';
import type { AppBootstrap, AppSettings, BatterySnapshot, UpdateStatus } from './types';

declare global {
  interface Window {
    __BLE_BOOT__?: AppBootstrap;
    __TAURI_INTERNALS__?: unknown;
  }
}

export function isTauriRuntime(): boolean {
  return typeof window !== 'undefined' && Boolean(window.__TAURI_INTERNALS__);
}

export async function getBootstrap(): Promise<AppBootstrap> {
  if (typeof window !== 'undefined' && window.__BLE_BOOT__) {
    const boot = window.__BLE_BOOT__;
    delete window.__BLE_BOOT__;
    return boot;
  }
  return invoke<AppBootstrap>('get_bootstrap');
}

export async function getBatteryStatus(): Promise<BatterySnapshot> {
  return invoke<BatterySnapshot>('get_battery_status');
}

export async function refreshHardwareBackend(): Promise<BatterySnapshot> {
  return invoke<BatterySnapshot>('refresh_hardware_backend');
}

export async function setChargeLock(enabled: boolean): Promise<BatterySnapshot> {
  return invoke<BatterySnapshot>('set_charge_lock', { enabled });
}

export async function acceptAgreement(): Promise<AppSettings> {
  return invoke<AppSettings>('accept_agreement');
}

export async function updateSettings(next: AppSettings): Promise<AppSettings> {
  return invoke<AppSettings>('update_settings', { next });
}

export async function checkUpdatesNow(manual = true): Promise<UpdateStatus> {
  return invoke<UpdateStatus>('check_updates_now', { manual });
}

export async function wipeLocalData(): Promise<AppSettings> {
  return invoke<AppSettings>('wipe_local_data');
}

export async function setFlyoutExpanded(expanded: boolean): Promise<void> {
  if (!isTauriRuntime()) return;
  return invoke<void>('set_flyout_expanded', { expanded });
}

export function recordAppActivity(): void {
  if (!isTauriRuntime()) return;
  void invoke<void>('record_app_activity').catch(() => {});
}

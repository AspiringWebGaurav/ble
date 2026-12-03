#!/usr/bin/env node
import { spawn } from 'node:child_process';
import { createRequire } from 'node:module';
import path from 'node:path';
import process from 'node:process';
import { fileURLToPath } from 'node:url';

const require = createRequire(import.meta.url);
const { chromium } = require('c:/GITHUB/scheduleme/node_modules/playwright/index.js');

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const rootDir = path.resolve(__dirname, '..');

async function waitForServer(url, timeoutMs = 15000) {
  const start = Date.now();
  while (Date.now() - start < timeoutMs) {
    try {
      const res = await fetch(url);
      if (res.ok) return;
    } catch {}
    await new Promise((r) => setTimeout(r, 250));
  }
  throw new Error(`Vite dev server did not start on ${url}`);
}

const vite = spawn(process.execPath, [path.join(rootDir, 'node_modules', 'vite', 'bin', 'vite.js')], {
  cwd: rootDir,
  stdio: 'ignore',
  shell: false,
});

async function launchChromium() {
  for (const opts of [{ headless: true }, { headless: true, channel: 'msedge' }, { headless: true, channel: 'chrome' }]) {
    try {
      return await chromium.launch(opts);
    } catch {}
  }
  throw new Error('No Chromium/Edge browser binary available for Playwright');
}

try {
  await waitForServer('http://127.0.0.1:1422');
  const browser = await launchChromium();
  const context = await browser.newContext({ viewport: { width: 424, height: 424 } });
  const page = await context.newPage();

  await page.addInitScript(() => {
    const listeners = new Map();
    const state = {
      settings: {
        dark_mode: false,
        autostart_enabled: true,
        minimize_to_tray: true,
        enforce_lock_on_wake: true,
        desired_lock_enabled: true,
        target_lock_percent: 60,
        agreement_accepted: true,
        agreement_accepted_hwid: 'BLE-TEST-0001-0002-0003',
        agreement_accepted_at: 1700000000,
      },
      battery: {
        battery_present: true,
        level_percent: 86,
        ac_plugged: true,
        is_charging: false,
        is_discharging: false,
        battery_saver: false,
        remaining_seconds: null,
        design_capacity_mwh: 52500,
        full_charged_capacity_mwh: 44600,
        remaining_capacity_mwh: 38356,
        health_percent: 85,
        cycle_count: 846,
        rate_mw: 0,
        voltage_mv: 12270,
        chemistry: 'LION',
        battery_name: 'TestBattery',
        battery_vendor: 'LGC',
        system: {
          manufacturer: 'LENOVO',
          model: '81SY',
          family: 'Legion',
          bios_version: 'BHCN45WW',
        },
        lock_supported: true,
        lock_enabled: true,
        lock_target_percent: 60,
        lock_backend: 'LenovoEnergyDrv',
        lock_backend_label: 'Lenovo EnergyDrv ACPI',
        lock_note: 'Connected',
        connection_phase: 'connected',
        connection_error: null,
        health_severity: 'ok',
        health_alert: null,
        updated_epoch_ms: Date.now(),
      },
    };

    window.__BLE_TEST_EMIT__ = (eventName, payload) => {
      const list = listeners.get(eventName) || [];
      for (const cb of list) cb({ event: eventName, payload });
    };

    window.__BLE_BOOT__ = {
      version: '0.0.1',
      hwid: {
        hwid: 'BLE-TEST-0001-0002-0003',
        fingerprint: 'ABCD',
        machine_name: 'TEST-PC',
        os_arch: 'x86_64',
        cpu_cores: 8,
      },
      ban_status: { is_banned: false, reason: null, banned_at_epoch_ms: null, source: null },
      autostart_registered: true,
      settings: state.settings,
      battery: state.battery,
      update_status: {
        state: 'idle',
        current_version: '0.0.1',
        latest_version: null,
        progress_pct: null,
        speed: null,
        notes: null,
        message: null,
        checked_epoch_ms: null,
        manual: false,
      },
      rescue: { healed_count: 0, last_rescue_reason: null, last_rescue_epoch_ms: null, safe_mode: false },
      agreement_text: 'Agreement',
    };

    window.__BLE_BOOT_ORIG__ = window.__BLE_BOOT__;
    window.__TAURI_INTERNALS__ = {
      transformCallback: (cb) => {
        const id = Math.floor(Math.random() * 1e9);
        window[`__cb_${id}`] = cb;
        return id;
      },
      invoke: async (cmd, args = {}) => {
        if (cmd === 'get_bootstrap') {
          return { ...window.__BLE_BOOT_ORIG__, settings: state.settings, battery: state.battery };
        }
        if (cmd === 'plugin:event|listen') {
          const cb = window[`__cb_${args.handler}`];
          if (!listeners.has(args.event)) listeners.set(args.event, []);
          listeners.get(args.event).push(cb);
          return Math.floor(Math.random() * 1e9);
        }
        if (cmd === 'set_charge_lock') {
          state.battery = { ...state.battery, lock_enabled: Boolean(args.enabled) };
          state.settings = { ...state.settings, desired_lock_enabled: Boolean(args.enabled) };
          return state.battery;
        }
        if (cmd === 'update_settings') {
          state.settings = { ...args.next };
          return state.settings;
        }
        if (cmd === 'wipe_local_data') {
          state.settings = { ...state.settings, target_lock_percent: 60 };
          return state.settings;
        }
        if (cmd === 'check_updates_now') {
          return {
            state: 'up_to_date',
            current_version: '0.0.1',
            latest_version: '0.0.1',
            manual: Boolean(args.manual),
          };
        }
        return null;
      },
    };
  });

  await page.goto('http://127.0.0.1:1422', { waitUntil: 'networkidle' });

  // 1. Landing checks (86% > 60% target -> dynamic "Will lock at 60%")
  await page.getByText('86').waitFor({ state: 'visible' });
  await page.getByRole('button', { name: /Locked.*Will lock at 60%/i }).waitFor({ state: 'visible' });
  console.log('[PASS] Landing view renders 86% + Locked / Will lock at 60%');

  // 2. Toggle lock off -> on
  await page.getByRole('button', { name: /Locked.*Will lock at 60%/i }).click();
  await page.getByRole('button', { name: /^Lock$/i }).waitFor({ state: 'visible' });
  await page.getByRole('button', { name: /^Lock$/i }).click();
  await page.getByRole('button', { name: /Locked.*Will lock at 60%/i }).waitFor({ state: 'visible' });
  console.log('[PASS] Lock toggle OFF -> ON works');

  // 3. OTA pipeline phases (including QUEUED while user operating -> RESTARTING)
  for (const [st, pct, expected] of [
    ['downloading', 45, '45%'],
    ['verifying', 100, 'VERIFYING'],
    ['queued', 100, 'QUEUED'],
    ['patching', 100, 'PATCHING'],
    ['installing', 100, 'WORKING'],
    ['restarting', 100, 'RESTARTING'],
  ]) {
    await page.evaluate(
      ({ st, pct }) =>
        window.__BLE_TEST_EMIT__('ota-status', {
          state: st,
          current_version: '0.0.1',
          latest_version: '0.0.2',
          progress_pct: pct,
          manual: false,
        }),
      { st, pct }
    );
    await page.getByText(expected).waitFor({ state: 'visible' });
  }
  console.log('[PASS] OTA phases (45% -> VERIFYING -> QUEUED -> PATCHING -> WORKING -> RESTARTING)');

  // 4. Open Settings, test empty input, dynamic Lock/Reset, custom 55%, Terms/Privacy/AOU
  await page.getByTitle('Settings & HWID').click();
  const input = page.getByPlaceholder('1-90');
  await input.waitFor({ state: 'visible' });
  if ((await input.inputValue()) !== '') throw new Error('Expected empty custom % input');
  const resetBtn = page.getByRole('button', { name: /^Reset$/i });
  if (!(await resetBtn.isDisabled())) throw new Error('Expected Reset disabled at default 60%');

  await input.fill('55');
  await page.getByRole('button', { name: /^Lock$/i }).click();
  if ((await input.inputValue()) !== '') throw new Error('Expected input to clear after submit');
  await page.getByText('0W · Bypass').waitFor({ state: 'visible' });
  await page.getByRole('button', { name: 'Terms' }).click();
  await page.getByText('Terms of Use & Liability Disclaimer').waitFor({ state: 'visible' });
  await page.getByRole('button', { name: 'Privacy' }).click();
  await page.getByText('Privacy Guarantee').waitFor({ state: 'visible' });
  await page.getByRole('button', { name: 'AOU' }).click();
  await page.getByText('Acceptable Use (AOU)').waitFor({ state: 'visible' });
  await page.getByRole('button', { name: 'Back' }).click();
  await page.getByRole('button', { name: 'Back' }).click();
  console.log('[PASS] Settings custom 1-90%, dynamic Lock/Reset, 0W Bypass, Terms/Privacy/AOU');

  // 5. Failsafe Disconnected & Error phases (never false Locked)
  await page.evaluate(() =>
    window.__BLE_TEST_EMIT__('battery-updated', {
      ...window.__BLE_BOOT__?.battery,
      battery_present: true,
      level_percent: 86,
      ac_plugged: true,
      is_charging: false,
      lock_supported: true,
      lock_enabled: null,
      system: { manufacturer: 'LENOVO', model: '81SY', family: 'Legion', bios_version: 'BHCN45WW' },
      lock_backend: 'LenovoEnergyDrv',
      lock_backend_label: 'Lenovo EnergyDrv ACPI',
      lock_note: 'Disconnected',
      connection_phase: 'disconnected',
      connection_error: 'Driver disconnected',
      health_severity: 'ok',
      health_alert: null,
      updated_epoch_ms: Date.now(),
    })
  );
  await page.getByRole('button', { name: /Disconnected/i }).waitFor({ state: 'visible' });
  console.log('[PASS] Disconnected failsafe phase renders honestly');

  await browser.close();
  console.log('\nALL PLAYWRIGHT PIPELINE CHECKS PASSED!');
} finally {
  vite.kill();
}

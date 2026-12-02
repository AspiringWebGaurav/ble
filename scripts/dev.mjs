#!/usr/bin/env node
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';
import { fileURLToPath } from 'node:url';
import {
  cleanDevProcesses,
  getHandoffFilePath,
  handoffDevToInstalled,
  handoffInstalledToDev,
  isOtaRestartRunning,
} from './predev.mjs';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const rootDir = path.resolve(__dirname, '..');
const handoffFile = getHandoffFilePath();
const sessionToken = `${Date.now()}_${process.pid}`;

process.env.NODE_NO_WARNINGS = '1';
const handoff = handoffInstalledToDev({ handoffFile, sessionToken, devPid: process.pid });

const installedBanner = handoff.restoreInstalled
  ? 'Installed 0.0.1 paused cleanly (auto-reloads on exit/kill)'
  : 'Base v0.0.1 dev mode (clean local session)';

console.log('\n===============================================================');
console.log('  BLE (Battery Lock Engine) — Local Dev Supervisor (v0.0.1 Base)');
console.log('===============================================================');
console.log(`  Installed : ${installedBanner}`);
console.log('  Frontend  : http://127.0.0.1:1422 (Vite + React 19 + Tailwind v4)');
console.log('  Backend   : Tauri v2 + Rust + Global ACPI/EnergyDrv Detector');
console.log('===============================================================\n');

const wd = spawn(
  process.execPath,
  [
    path.join(__dirname, 'dev-watchdog.mjs'),
    `--dev-pid=${process.pid}`,
    `--token=${sessionToken}`,
    `--handoff=${handoffFile}`,
  ],
  { cwd: rootDir, detached: true, windowsHide: true, stdio: 'ignore' }
);
wd.unref();

const tauriBin = path.join(rootDir, 'node_modules', '@tauri-apps', 'cli', 'tauri.js');
const child = spawn(process.execPath, [tauriBin, 'dev', '--', '--', '--tray'], {
  cwd: rootDir,
  stdio: 'inherit',
  shell: false,
  env: { ...process.env, NODE_NO_WARNINGS: '1', BLE_BASE_VERSION: '0.0.1' },
});

let cleaned = false;
let supervisingOta = false;
const cleanup = ({ fromSignal = false } = {}) => {
  if (cleaned) return;
  cleaned = true;
  try {
    child.kill('SIGTERM');
  } catch {}
  if (fromSignal && supervisingOta) {
    cleanDevProcesses({ includeInstalled: false, preserveOtaRestart: false });
  }
  handoffDevToInstalled({ handoffFile, sessionToken });
};

process.on('SIGINT', () => {
  cleanup({ fromSignal: true });
  process.exit(0);
});
process.on('SIGTERM', () => {
  cleanup({ fromSignal: true });
  process.exit(0);
});
process.on('SIGBREAK', () => {
  cleanup({ fromSignal: true });
  process.exit(0);
});

function consumeUpdateRestartFlag() {
  const localApp = process.env.LOCALAPPDATA || '';
  if (!localApp) return null;
  const flagPath = path.join(localApp, 'BLE', 'update_restart.flag');
  if (!fs.existsSync(flagPath)) return null;
  try {
    const ver = fs.readFileSync(flagPath, 'utf8').trim() || 'latest';
    fs.unlinkSync(flagPath);
    return ver;
  } catch {
    return null;
  }
}

child.on('exit', (code) => {
  const otaVer = consumeUpdateRestartFlag();
  if (!cleaned && (otaVer || (code === 0 && isOtaRestartRunning()))) {
    supervisingOta = true;
    console.log(
      `\n[OTA] BLE ${otaVer ? `v${otaVer} ` : ''}updated and restarted cleanly. Supervising updated session (Ctrl+C to exit)...`
    );
    let missCount = 0;
    const timer = setInterval(() => {
      if (!isOtaRestartRunning()) {
        missCount += 1;
        if (missCount >= 3) {
          clearInterval(timer);
          cleanup();
          process.exit(0);
        }
      } else {
        missCount = 0;
      }
    }, 1000);
    return;
  }
  cleanup();
  process.exit(code ?? 0);
});

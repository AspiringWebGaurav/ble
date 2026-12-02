#!/usr/bin/env node
import { execFileSync, spawn } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import process from 'node:process';
import { fileURLToPath } from 'node:url';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const rootDir = path.resolve(__dirname, '..');
const isWindows = process.platform === 'win32';

export function sleepSync(ms) {
  try {
    Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, ms);
  } catch {
    const start = Date.now();
    while (Date.now() - start < ms) {}
  }
}

export function getHandoffFilePath() {
  return path.join(os.tmpdir(), 'ble-dev-handoff.json');
}

export function getInstalledExePath() {
  const localApp = process.env.LOCALAPPDATA || '';
  if (!localApp) return null;
  const candidate = path.join(localApp, 'BLE', 'ble.exe');
  return fs.existsSync(candidate) ? candidate : null;
}

export function readHandoffState(handoffFile = getHandoffFilePath()) {
  try {
    if (!fs.existsSync(handoffFile)) return null;
    return JSON.parse(fs.readFileSync(handoffFile, 'utf8'));
  } catch {
    return null;
  }
}

function listBleProcesses() {
  if (!isWindows) return [];
  try {
    const psCmd =
      "Get-CimInstance Win32_Process -Filter \"Name='ble.exe'\" -ErrorAction SilentlyContinue | ForEach-Object { [PSCustomObject]@{ pid = $_.ProcessId; path = $_.ExecutablePath; cmd = $_.CommandLine } } | ConvertTo-Json -Compress";
    const out = execFileSync('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command', psCmd], {
      windowsHide: true,
      encoding: 'utf8',
      stdio: ['ignore', 'pipe', 'ignore'],
      timeout: 4500,
    }).trim();
    if (!out) return [];
    const parsed = JSON.parse(out);
    return Array.isArray(parsed) ? parsed : [parsed];
  } catch {
    return [];
  }
}

function killPidTreeSync(pid) {
  if (!isWindows || !pid || pid === process.pid) return;
  try {
    execFileSync('taskkill.exe', ['/F', '/T', '/PID', String(pid)], {
      windowsHide: true,
      stdio: 'ignore',
      timeout: 3000,
    });
  } catch {}
}

export function isOtaRestartRunning() {
  const procs = listBleProcesses();
  return procs.some((p) => {
    const cmd = String(p?.cmd || '');
    return cmd.includes('--update-restart') || cmd.includes('--restarted');
  });
}

export function cleanDevProcesses({ includeInstalled = false, preserveOtaRestart = false } = {}) {
  if (!isWindows) return;
  const targetPrefix = path.join(rootDir, 'src-tauri', 'target').replace(/\//g, '\\').toLowerCase();

  const matchesTarget = (p) => {
    if (!p || !p.pid) return false;
    const cmd = String(p.cmd || '');
    if (preserveOtaRestart && (cmd.includes('--update-restart') || cmd.includes('--restarted'))) {
      return false;
    }
    if (includeInstalled) return true;
    const exePath = String(p.path || '').replace(/\//g, '\\').toLowerCase();
    return !exePath || exePath.startsWith(targetPrefix);
  };

  const initial = listBleProcesses().filter(matchesTarget);
  for (const proc of initial) {
    killPidTreeSync(proc.pid);
  }

  // Free Vite dev port 1422 cleanly without cmd.exe shell quoting issues
  try {
    const portCmd =
      "Get-NetTCPConnection -LocalPort 1422 -State Listen -ErrorAction SilentlyContinue | Select-Object -ExpandProperty OwningProcess | ConvertTo-Json -Compress";
    const out = execFileSync('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command', portCmd], {
      windowsHide: true,
      encoding: 'utf8',
      stdio: ['ignore', 'pipe', 'ignore'],
      timeout: 3000,
    }).trim();
    if (out) {
      const parsed = JSON.parse(out);
      const pids = Array.isArray(parsed) ? parsed : [parsed];
      for (const pid of pids) killPidTreeSync(Number(pid));
    }
  } catch {}

  if (initial.length > 0) {
    for (let i = 0; i < 20; i++) {
      sleepSync(150);
      const remaining = listBleProcesses().filter(matchesTarget);
      if (remaining.length === 0) break;
      for (const proc of remaining) killPidTreeSync(proc.pid);
    }
    sleepSync(150);
  }
}

export function resetDevOtaState() {
  const debugDir = path.join(rootDir, 'src-tauri', 'target', 'debug');
  const localApp = process.env.LOCALAPPDATA || '';
  const dataDir = localApp ? path.join(localApp, 'BLE') : null;

  let hadAppliedState = false;
  if (dataDir && fs.existsSync(dataDir)) {
    const otaFiles = [
      'applied_state.dat',
      'boot_health.dat',
      'quarantine.dat',
      'executed_tasks.json',
      'executed_remote_tasks.json',
      'update_restart.flag',
    ];
    for (const file of otaFiles) {
      const p = path.join(dataDir, file);
      if (fs.existsSync(p)) {
        if (file === 'applied_state.dat' || file === 'boot_health.dat') hadAppliedState = true;
        try {
          fs.unlinkSync(p);
        } catch {}
      }
    }
  }

  for (const remnant of ['ble.exe.old', 'ble.exe.tmp', 'ble.exe.bad']) {
    const p = path.join(debugDir, remnant);
    if (fs.existsSync(p)) {
      hadAppliedState = true;
      try {
        fs.unlinkSync(p);
      } catch {}
    }
  }

  // If an OTA release binary overwrote target/debug/ble.exe, remove it so cargo run relinks fresh v0.0.1
  const debugExe = path.join(debugDir, 'ble.exe');
  if (fs.existsSync(debugExe)) {
    let looksLikeOtaRelease = hadAppliedState;
    try {
      const st = fs.statSync(debugExe);
      if (st.size < 18 * 1024 * 1024) looksLikeOtaRelease = true;
    } catch {}
    if (looksLikeOtaRelease) {
      try {
        fs.unlinkSync(debugExe);
      } catch {}
    }
  }
}

export function handoffInstalledToDev({ handoffFile = getHandoffFilePath(), sessionToken, devPid }) {
  const installedExe = getInstalledExePath();
  cleanDevProcesses({ includeInstalled: Boolean(installedExe), preserveOtaRestart: false });
  resetDevOtaState();
  const state = {
    state: 'active',
    sessionToken,
    devPid,
    installedExe,
    restoreInstalled: Boolean(installedExe),
  };
  try {
    fs.writeFileSync(handoffFile, JSON.stringify(state), 'utf8');
  } catch {}
  return state;
}

export function handoffDevToInstalled({ handoffFile = getHandoffFilePath(), sessionToken } = {}) {
  const cur = readHandoffState(handoffFile);
  if (cur && sessionToken && cur.sessionToken !== sessionToken) return;
  if (cur && cur.state === 'done') return;

  try {
    if (cur) {
      cur.state = 'done';
      fs.writeFileSync(handoffFile, JSON.stringify(cur), 'utf8');
    }
  } catch {}

  cleanDevProcesses({ includeInstalled: false, preserveOtaRestart: true });

  if (isOtaRestartRunning()) {
    return;
  }

  const installedExe = cur?.installedExe || getInstalledExePath();
  if (installedExe && fs.existsSync(installedExe)) {
    try {
      const child = spawn(installedExe, ['--minimized'], {
        detached: true,
        windowsHide: true,
        stdio: 'ignore',
      });
      child.unref();
    } catch {}
  }
}

if (process.argv.includes('--dev-only')) {
  cleanDevProcesses({ includeInstalled: false });
  console.log('Cleaned dev BLE processes and freed port 1422.');
}

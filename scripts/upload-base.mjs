#!/usr/bin/env node

import fs from 'node:fs';
import path from 'node:path';
import { execSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { loadLocalEnv } from './lib/env.mjs';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const rootDir = path.resolve(__dirname, '..');

loadLocalEnv(rootDir);

const GPHOST_API_KEY = process.env.GPHOST_API_KEY;
const GPHOST_API_BASE = process.env.GPHOST_API_BASE || 'https://gphost.eu.cc';
const GPHOST_BASE_SLUG = process.env.GPHOST_BASE_SLUG || 'ble-desktop';
const GPHOST_FOLDER = process.env.GPHOST_FOLDER || 'ble.dynamic.ota';
const GPHOST_BASE_FOLDER = `${GPHOST_FOLDER}/base`;

const nsisDir = path.join(rootDir, 'src-tauri', 'target', 'release', 'bundle', 'nsis');
const installerName = 'BleSetup.exe';
const allBaseDir = path.join(rootDir, '..', 'all-base-app');
const localBaseTarget = path.join(allBaseDir, installerName);

if (fs.existsSync(nsisDir)) {
  const candidates = fs
    .readdirSync(nsisDir)
    .filter((f) => f.endsWith('.exe') && !f.includes('uninstall'))
    .map((f) => ({ path: path.join(nsisDir, f), mtime: fs.statSync(path.join(nsisDir, f)).mtimeMs }))
    .sort((a, b) => b.mtime - a.mtime);
  if (candidates.length > 0) {
    fs.mkdirSync(allBaseDir, { recursive: true });
    fs.copyFileSync(candidates[0].path, localBaseTarget);
    try {
      execSync(`powershell -NoProfile -Command "$item = Get-Item '${localBaseTarget}'; $now = Get-Date; $item.CreationTime = $now; $item.LastWriteTime = $now; $item.LastAccessTime = $now"`);
    } catch {}
    console.log(`Placed live-timestamped immutable base setup: ${localBaseTarget}`);
  }
}

if (process.argv.includes('--local-only')) {
  process.exit(0);
}

if (!GPHOST_API_KEY) throw new Error('Missing GPHOST_API_KEY');
if (!fs.existsSync(localBaseTarget)) throw new Error(`Missing ${localBaseTarget}`);

const buf = fs.readFileSync(localBaseTarget);
const initRes = await fetch(`${GPHOST_API_BASE}/api/v1/upload`, {
  method: 'POST',
  headers: { 'Content-Type': 'application/json', Authorization: `Bearer ${GPHOST_API_KEY}` },
  body: JSON.stringify({
    filename: installerName,
    byteSize: buf.length,
    mimeType: 'application/x-msdownload',
    folder: GPHOST_BASE_FOLDER,
    isPermanent: true,
    expiry_preset: 'never',
    is_release_locked: true,
    rawSlug: GPHOST_BASE_SLUG,
  }),
});
if (!initRes.ok) throw new Error(`Base upload init failed HTTP ${initRes.status}`);
const { uploadUrl, fileId, completeUrl } = await initRes.json();
const putRes = await fetch(uploadUrl, { method: 'PUT', headers: { 'Content-Type': 'application/x-msdownload' }, body: buf });
if (!putRes.ok) throw new Error(`Base R2 PUT failed HTTP ${putRes.status}`);
const compRes = await fetch(completeUrl || `${GPHOST_API_BASE}/api/v1/complete-upload`, {
  method: 'POST',
  headers: { 'Content-Type': 'application/json', Authorization: `Bearer ${GPHOST_API_KEY}` },
  body: JSON.stringify({ fileId, isPermanent: true, expiry_preset: 'never', is_release_locked: true }),
});
if (!compRes.ok) throw new Error(`Base complete upload failed HTTP ${compRes.status}`);
console.log(`Uploaded immutable ${installerName} to ${GPHOST_BASE_FOLDER} (raw slug: ${GPHOST_BASE_SLUG}).`);

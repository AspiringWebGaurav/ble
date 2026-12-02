#!/usr/bin/env node

/**
 * BLE — Fast (<1 min) GPHost & Cloudflare R2 Global CDN OTA Release Pipeline (Downex Pattern)
 * Strict single-digit decimal versioning (0.0.1 -> 0.0.9 -> 0.1.0 -> 0.9.9 -> 1.0.0)
 *
 * Flags:
 *   --no-build      Reuse existing target binary if present
 *   --full-lto      Use [profile.release] instead of fast [profile.ota]
 *   --jobs <N>      Cargo parallel jobs (default: 4)
 *   --task <action> Attach signed remote task directive
 *   --task-id <id>  Explicit remote task ID
 *   --ban-hwid <id> Comma-separated HWIDs to revoke globally
 */

import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import crypto from 'node:crypto';
import { execSync, spawn } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { loadLocalEnv } from './lib/env.mjs';

const startMs = Date.now();
const elapsed = () => ((Date.now() - startMs) / 1000).toFixed(1);

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const rootDir = path.resolve(__dirname, '..');

loadLocalEnv(rootDir);

let rawArg = '';
let releaseNotes = '';
let actionDirective = '';
let taskIdOverride = '';
let banHwids = [];
let banReason = '';
let skipBuild = false;
let fullLto = false;
let buildJobs = 4;

for (let i = 2; i < process.argv.length; i++) {
  const arg = process.argv[i];
  if ((arg === '-m' || arg === '--notes' || arg === '--message') && process.argv[i + 1]) {
    releaseNotes = process.argv[++i];
  } else if ((arg === '--action' || arg === '--task' || arg === '--directive') && process.argv[i + 1]) {
    actionDirective = process.argv[++i].trim();
  } else if (arg === '--task-id' && process.argv[i + 1]) {
    taskIdOverride = process.argv[++i].trim();
  } else if (arg === '--ban-hwid' && process.argv[i + 1]) {
    banHwids = process.argv[++i].split(',').map((s) => s.trim()).filter(Boolean);
  } else if (arg === '--ban-reason' && process.argv[i + 1]) {
    banReason = process.argv[++i];
  } else if (arg === '--no-build') {
    skipBuild = true;
  } else if (arg === '--full-lto') {
    fullLto = true;
  } else if (arg === '--jobs' && process.argv[i + 1]) {
    buildJobs = Math.max(1, Number(process.argv[++i]) || 4);
  } else if (!arg.startsWith('-') && !rawArg) {
    rawArg = arg.trim().replace(/^v/, '');
  }
}

const GPHOST_API_BASE = process.env.GPHOST_API_BASE || 'https://gphost.eu.cc';
const GPHOST_APP_SLUG = process.env.GPHOST_APP_SLUG || 'ble';
const GPHOST_FOLDER = process.env.GPHOST_FOLDER || 'ble.dynamic.ota';
const BASE_FOLDER = `${GPHOST_FOLDER}/base`;
const NEW_FOLDER = `${GPHOST_FOLDER}/new`;
const OLD_FOLDER = `${GPHOST_FOLDER}/old`;

function parseStrictSemver(ver) {
  const m = String(ver || '').trim().replace(/^v/, '').match(/^(\d+)\.(\d+)\.(\d+)$/);
  if (!m) return null;
  const major = Number(m[1]), minor = Number(m[2]), patch = Number(m[3]);
  if (minor > 9 || patch > 9) return null;
  return { major, minor, patch };
}

function compareStrictSemver(a, b) {
  const pa = parseStrictSemver(a), pb = parseStrictSemver(b);
  if (!pa || !pb) return 0;
  if (pa.major !== pb.major) return pa.major > pb.major ? 1 : -1;
  if (pa.minor !== pb.minor) return pa.minor > pb.minor ? 1 : -1;
  if (pa.patch !== pb.patch) return pa.patch > pb.patch ? 1 : -1;
  return 0;
}

function nextSequentialVersion(currentVer) {
  const p = parseStrictSemver(currentVer);
  if (!p) throw new Error(`Invalid strict single-digit semver: ${currentVer}`);
  if (p.patch < 9) return `${p.major}.${p.minor}.${p.patch + 1}`;
  if (p.minor < 9) return `${p.major}.${p.minor + 1}.0`;
  return `${p.major + 1}.0.0`;
}

function setVersionFiles(ver) {
  const pkgPath = path.join(rootDir, 'package.json');
  const pkg = JSON.parse(fs.readFileSync(pkgPath, 'utf8'));
  pkg.version = ver;
  fs.writeFileSync(pkgPath, JSON.stringify(pkg, null, 2) + '\n');

  const confPath = path.join(rootDir, 'src-tauri', 'tauri.conf.json');
  const conf = JSON.parse(fs.readFileSync(confPath, 'utf8'));
  conf.version = ver;
  fs.writeFileSync(confPath, JSON.stringify(conf, null, 2) + '\n');

  const cargoPath = path.join(rootDir, 'src-tauri', 'Cargo.toml');
  const cargo = fs.readFileSync(cargoPath, 'utf8').replace(/^version = ".*"$/m, `version = "${ver}"`);
  fs.writeFileSync(cargoPath, cargo);
}

function isProtectedBaseFile(f) {
  if (!f) return false;
  const folder = (f.folder || '').toLowerCase();
  const fn = (f.filename || f.sanitized_name || '').toLowerCase();
  return folder === BASE_FOLDER.toLowerCase() || folder.endsWith('/base') || fn.endsWith('setup.exe') || Boolean(f.is_release_locked);
}

async function fetchWithRetry(url, options = {}, maxRetries = 3) {
  let lastErr;
  for (let i = 1; i <= maxRetries; i++) {
    try {
      const res = await fetch(url, options);
      if (res.ok || res.status === 206 || res.status === 404) return res;
      lastErr = new Error(`HTTP ${res.status}: ${await res.text().catch(() => '')}`);
    } catch (e) {
      lastErr = e;
    }
    if (i < maxRetries) await new Promise((r) => setTimeout(r, 1200));
  }
  throw lastErr;
}

function runCommand(cmd) {
  return new Promise((resolve, reject) => {
    const child = spawn(cmd, { cwd: rootDir, shell: true, stdio: 'inherit' });
    child.on('error', reject);
    child.on('close', (code) => (code === 0 ? resolve() : reject(new Error(`${cmd} exited with ${code}`))));
  });
}

async function run() {
  const GPHOST_API_KEY = process.env.GPHOST_API_KEY;
  if (!GPHOST_API_KEY) throw new Error('Missing GPHOST_API_KEY in .local/secrets/.env.local');
  if (rawArg === '0.0.1') throw new Error('0.0.1 is permanently locked as base installer.');

  console.log(`[+${elapsed()}s] [1/5] Resolving version & checking GPHost...`);
  let allFiles = [];
  let page = 1;
  while (true) {
    const res = await fetchWithRetry(`${GPHOST_API_BASE}/api/v1/files?page=${page}&t=${Date.now()}`, {
      headers: { Authorization: `Bearer ${GPHOST_API_KEY}`, 'Cache-Control': 'no-cache' },
    });
    if (!res.ok) break;
    const data = await res.json();
    allFiles.push(...(data.files || []));
    if (page >= (data.pagination?.totalPages || 1)) break;
    page++;
  }

  let prevVer = '0.0.1';
  let prevId = null;
  const latestRes = await fetchWithRetry(`${GPHOST_API_BASE}/api/v1/releases/${GPHOST_APP_SLUG}/latest`);
  if (latestRes.ok) {
    const latest = await latestRes.json();
    const rVer = latest?.version?.replace(/^v/, '');
    if (rVer && parseStrictSemver(rVer) && compareStrictSemver(rVer, prevVer) > 0) prevVer = rVer;
    prevId = latest?.fileId || latest?.file?.id || null;
  }
  for (const f of allFiles) {
    if (isProtectedBaseFile(f)) continue;
    const m = String(f?.filename || '').match(/^update(\d+\.\d+\.\d+)\.ble\.bin$/i);
    if (m && parseStrictSemver(m[1]) && compareStrictSemver(m[1], prevVer) > 0) prevVer = m[1];
  }

  const targetVersion = !rawArg || rawArg === 'next' ? nextSequentialVersion(prevVer) : rawArg;
  if (!parseStrictSemver(targetVersion)) {
    throw new Error(`Invalid strict single-digit semver target "${targetVersion}".`);
  }

  const profileName = fullLto ? 'release' : 'ota';
  const stageTmp = fs.mkdtempSync(path.join(os.tmpdir(), 'ble-ship-'));

  try {
    setVersionFiles(targetVersion);
    if (!skipBuild) {
      console.log(`[+${elapsed()}s] [2/5] Building v${targetVersion} with fast [${profileName}] profile (-j ${buildJobs})...`);
      await runCommand(`npx tauri build --no-bundle -- --profile ${profileName} -j ${buildJobs}`);
    } else {
      console.log(`[+${elapsed()}s] [2/5] Skipping build (--no-build)...`);
    }

    const exePath = path.join(rootDir, 'src-tauri', 'target', profileName, 'ble.exe');
    if (!fs.existsSync(exePath)) throw new Error(`Missing release binary at ${exePath}`);
    const exeBytes = fs.readFileSync(exePath);

    console.log(`[+${elapsed()}s] [3/5] Packing BLE__OTA AES-256-GCM + Minisign (${(exeBytes.length / 1048576).toFixed(2)} MB)...`);
    const aesKey = crypto.createHash('sha256').update('ble-internal-ota-key-com.ble.app.ota.payload.v1').digest();
    const iv = crypto.randomBytes(12);
    const cipher = crypto.createCipheriv('aes-256-gcm', aesKey, iv);
    const ciphertext = Buffer.concat([cipher.update(exeBytes), cipher.final()]);
    const tag = cipher.getAuthTag();

    const magic = Buffer.from('BLE__OTA', 'utf8');
    const verBuf = Buffer.alloc(16, 0);
    verBuf.write(targetVersion, 0, 'utf8');
    const sizeBuf = Buffer.alloc(8);
    sizeBuf.writeBigUInt64BE(BigInt(exeBytes.length), 0);
    const container = Buffer.concat([magic, verBuf, sizeBuf, iv, tag, ciphertext]);

    const filename = `update${targetVersion}.ble.bin`;
    const containerPath = path.join(stageTmp, filename);
    fs.writeFileSync(containerPath, container);

    const keyPath = path.join(rootDir, '.tauri', 'ble.key');
    execSync(`npx tauri signer sign -f "${keyPath}" "${containerPath}"`, { cwd: rootDir, stdio: 'pipe' });
    const signature = fs.readFileSync(`${containerPath}.sig`, 'utf8').trim();

    for (const body of [{ name: GPHOST_FOLDER }, { name: 'base', parentPath: GPHOST_FOLDER }, { name: 'new', parentPath: GPHOST_FOLDER }, { name: 'old', parentPath: GPHOST_FOLDER }]) {
      await fetch(`${GPHOST_API_BASE}/api/v1/folders`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json', Authorization: `Bearer ${GPHOST_API_KEY}` },
        body: JSON.stringify(body),
      }).catch(() => {});
    }

    for (const f of allFiles) {
      if (isProtectedBaseFile(f)) continue;
      if ((f.folder || '').startsWith(NEW_FOLDER) || (prevId && f.id === prevId)) {
        await fetch(`${GPHOST_API_BASE}/api/v1/files/${f.id}`, {
          method: 'PATCH',
          headers: { 'Content-Type': 'application/json', Authorization: `Bearer ${GPHOST_API_KEY}` },
          body: JSON.stringify({ folder: OLD_FOLDER }),
        }).catch(() => {});
      }
    }

    console.log(`[+${elapsed()}s] [4/5] Uploading ${filename} to Cloudflare R2 (${NEW_FOLDER})...`);
    const initRes = await fetchWithRetry(`${GPHOST_API_BASE}/api/v1/upload`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json', Authorization: `Bearer ${GPHOST_API_KEY}` },
      body: JSON.stringify({
        filename,
        byteSize: container.length,
        mimeType: 'application/octet-stream',
        folder: NEW_FOLDER,
        noShareLink: true,
        isPermanent: true,
        expiry_preset: 'never',
        overwrite: true,
      }),
    });
    if (!initRes.ok) throw new Error(`Upload init failed HTTP ${initRes.status}`);
    const { uploadUrl, fileId, completeUrl } = await initRes.json();

    const r2Res = await fetch(uploadUrl, { method: 'PUT', headers: { 'Content-Type': 'application/octet-stream' }, body: container });
    if (!r2Res.ok) throw new Error(`R2 upload failed HTTP ${r2Res.status}`);

    const compRes = await fetchWithRetry(completeUrl || `${GPHOST_API_BASE}/api/v1/complete-upload`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json', Authorization: `Bearer ${GPHOST_API_KEY}` },
      body: JSON.stringify({ fileId, noShareLink: true, isPermanent: true, expiry_preset: 'never' }),
    });
    if (!compRes.ok) throw new Error(`Complete upload failed HTTP ${compRes.status}`);

    const remoteTaskObj = actionDirective
      ? {
          task_id: taskIdOverride || `ship-${actionDirective}-${targetVersion}-${Date.now()}`,
          action: actionDirective,
          target_version: targetVersion,
        }
      : null;

    const finalNotes = remoteTaskObj
      ? `${releaseNotes || `BLE v${targetVersion}`}\n<!--__BLE_REMOTE_TASK__${JSON.stringify(remoteTaskObj)}__BLE_REMOTE_TASK__-->`
      : releaseNotes || `BLE v${targetVersion}`;

    const publishBody = {
      version: targetVersion,
      binaryFileId: fileId,
      fileId,
      signature,
      notes: finalNotes,
      target: 'windows-x86_64',
      arch: 'x86_64',
      allowOverwrite: true,
      force: true,
      size: container.length,
      ...(banHwids.length ? { banned_hwids: banHwids, ban_reason: banReason || 'Hardware ID revoked by publisher.' } : {}),
      ...(remoteTaskObj ? { action: actionDirective, remote_task: remoteTaskObj } : {}),
    };

    const pubRes = await fetchWithRetry(`${GPHOST_API_BASE}/api/v1/releases/${GPHOST_APP_SLUG}/publish`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json', Authorization: `Bearer ${GPHOST_API_KEY}` },
      body: JSON.stringify(publishBody),
    });
    if (!pubRes.ok) throw new Error(`Publish manifest failed HTTP ${pubRes.status}`);

    console.log(`[+${elapsed()}s] [5/5] Verifying Global CDN HTTP 307 -> Cloudflare R2 + BLE__OTA probe...`);
    const verifyRes = await fetch(`${GPHOST_API_BASE}/api/v1/releases/${GPHOST_APP_SLUG}/latest?t=${Date.now()}`, {
      headers: { 'Cache-Control': 'no-cache' },
    });
    if (verifyRes.ok) {
      const liveData = await verifyRes.json();
      const dlUrl = liveData.url || liveData.platforms?.['windows-x86_64']?.url;
      if (dlUrl) {
        const sep = dlUrl.includes('?') ? '&' : '?';
        const bustedUrl = `${dlUrl}${sep}t=${Date.now()}`;
        const headCheck = await fetch(bustedUrl, { method: 'HEAD', redirect: 'manual' });
        const loc = headCheck.headers.get('location') || '';
        if (headCheck.status === 307 && loc.includes('r2.cloudflarestorage.com')) {
          console.log('Verified Global CDN HTTP 307 -> Cloudflare R2 direct download.');
        }
        const rangeProbe = await fetch(bustedUrl, { method: 'GET', headers: { Range: 'bytes=0-31' } });
        if (rangeProbe.ok || rangeProbe.status === 206) {
          const magicHdr = Buffer.from(await rangeProbe.arrayBuffer()).subarray(0, 8).toString('utf8');
          console.log(`Verified live range stream header: ${magicHdr} (HTTP ${rangeProbe.status})`);
        }
      }
    }

    console.log(`[+${elapsed()}s] Published BLE v${targetVersion} cleanly to ${NEW_FOLDER} via Global CDN.`);
  } finally {
    setVersionFiles('0.0.1');
    fs.rmSync(stageTmp, { recursive: true, force: true });
  }
}

run().catch((err) => {
  console.error('[BLE Ship Error]', err.message);
  process.exit(1);
});

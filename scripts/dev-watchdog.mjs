#!/usr/bin/env node
import process from 'node:process';
import { handoffDevToInstalled, readHandoffState } from './predev.mjs';

const parseArg = (prefix) => {
  const hit = process.argv.find((a) => a.startsWith(prefix));
  return hit ? hit.slice(prefix.length) : '';
};

const devPid = Number(parseArg('--dev-pid=')) || 0;
const sessionToken = parseArg('--token=');
const handoffFile = parseArg('--handoff=');

if (!devPid || !sessionToken || !handoffFile) process.exit(0);

for (const sig of ['SIGINT', 'SIGTERM', 'SIGHUP', 'SIGBREAK']) {
  try {
    process.on(sig, () => {});
  } catch {}
}

const isAlive = (pid) => {
  try {
    process.kill(pid, 0);
    return true;
  } catch (err) {
    return err && err.code === 'EPERM';
  }
};

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

(async () => {
  while (true) {
    const state = readHandoffState(handoffFile);
    if (!state || state.sessionToken !== sessionToken || state.state === 'done') return;
    if (!isAlive(devPid)) {
      await sleep(120);
      handoffDevToInstalled({ handoffFile, sessionToken });
      return;
    }
    await sleep(500);
  }
})().catch(() => process.exit(0));

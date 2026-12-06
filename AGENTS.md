# BLE Project Rules — Pure Code-Level Development

1. **No `ble.exe` Builds During Development**:
   - **NEVER** run `cargo build`, `tauri build`, or `npm run build` during code edits, feature work, or bug fixes.
   - Keep all work **strictly code-level**. Verify changes statically only with lightweight checks (`npx tsc --noEmit`, `cargo check --manifest-path src-tauri/Cargo.toml`) when needed.
   - Only compile/package `ble.exe` if the user explicitly runs `npm run dev` themselves or explicitly issues the `push` release command.

2. **Full Admin & Developer Code-Level Freedom**:
   - Everything in `ble` is kept cleanly modular and readable at source-code level with zero hidden binary blobs or locked abstractions so the admin/developer has full freedom to inspect, extend, and customize:
     - **Battery & Brand Charge-Lock Adapters**: `src-tauri/src/battery.rs` (add/modify vendor ACPI, IOCTL, or WMI adapters freely).
     - **HWID & Ban Enforcement**: `src-tauri/src/hwid.rs` & `src-tauri/src/remote_task.rs` (customize HWID signals, ban/unban rules, or remote directives).
     - **Agreement & Licensing**: `src-tauri/agreement.txt` (edit disclaimer, terms, and liability clauses directly).
     - **UI & Aceternity Components**: `src/App.tsx`, `src/components/ui/`, `src/components/BrandLogo.tsx`, `src/styles/index.css`.
     - **OTA & GPHost Release Pipeline**: `src-tauri/src/ota.rs`, `scripts/ship.mjs`, `.local/secrets/.env.local`.

3. **Dev Supervisor & Fresh Base `v0.0.1` Lifecycle (`scripts/dev.mjs`, `scripts/predev.mjs`)**:
   - `npm run dev` launches `tauri dev -- -- --tray` so the app starts silently in the system tray with zero startup window flash.
   - `predev.mjs` uses `execFileSync('powershell.exe', ...)` + `taskkill.exe /F /T /PID` (no `cmd.exe` quoting) to terminate lingering `ble.exe` trees, frees port `1422`, sweeps `%LOCALAPPDATA%\BLE\{applied_state.dat, boot_health.dat, quarantine.dat, executed_tasks.json, executed_remote_tasks.json, update_restart.flag}` and `.old`/`.tmp`/`.bad` remnants, and removes `target\debug\ble.exe` if overwritten by an OTA binary (`< 18 MB` or prior state) so every `npm run dev` starts as a fresh `v0.0.1` base build.
   - `dev.mjs` consumes `update_restart.flag` on clean `tauri dev` exit to supervise the updated `ble.exe` session until exit or `Ctrl+C`.

4. **Instant 1st-Click System Tray Flyout & Position Preservation (`windows_ui.rs`, `tray.rs`, `lib.rs`)**:
   - `prewarm_hidden_main` pre-warms the hidden WebView2 window on `--tray` startup (`.visible(false)`) for instant 1st-click opening.
   - `open_or_focus_main` shows, positions, and focuses the window immediately, offloading `battery::read_battery_snapshot()` to a background thread, and `force_foreground_window` skips `SW_RESTORE` unless `IsIconic` is true.
   - `LAST_OPEN_MS` + `was_just_opened(1_200)` prevents premature `Focused(false)` hiding during focus handoff; `toggle_or_open_flyout` guards against `400ms` bounce and handles both left `Click` (`Up`) and `DoubleClick`.
   - `ota.rs` forwards `--pos-x` / `--pos-y` on relaunch and `take_restart_pos_arg()` restores the exact pre-restart flyout position.

5. **Strict UI-Open OTA Detection & Paced Pipeline (`ota.rs`, `App.tsx`, `capabilities/default.json`)**:
   - Automatic checks (`!manual`) are strictly gated in both Rust (`w.is_visible()`) and React (`getCurrentWindow().isVisible()`) so background tray mode stays 100% idle until the user opens the UI.
   - `verify_minisign_signature` base64-decodes `.sig` payloads when needed before `Signature::decode`, and `apply_detected_update` resets status to `idle`/`error` on failure (never stuck in `verifying`).
   - Paced visual stages in the compact header (`292px`): `NEW vX.Y.Z` (`3s` hold) → `DOWNLOADING 1%`..`100%` (`~2.5s` paced ramp + `2px` hairline progress bar) → `VERIFYING` (`700ms` indigo pulse) → `QUEUED` (2s app-scoped `pointerdown`/`keydown` idle guard, `400ms` poll) → `PATCHING` (`700ms` violet) → `WORKING` (`700ms` sky) → `RESTARTING` (`650ms` purple), followed by `wait_for_exiting_parent` (`OpenProcess` + `WaitForSingleObject(5000)` + `150ms` settle).

6. **Fast `[profile.ota]` Build & GPHost Shipping (`src-tauri/Cargo.toml`, `scripts/ship.mjs`)**:
   - `[profile.ota]` (`inherits = "release"`, `lto = "off"`, `opt-level = 2`, `codegen-units = 32`, `incremental = true`, `debug = 0`, `strip = "debuginfo"`) with `-j 4` for fast incremental OTA builds, always resetting `package.json`, `tauri.conf.json`, and `Cargo.toml` back to `0.0.1` in `finally`.

7. **Strict Git Push Prohibition (Exclusive Permission Required)**:
   - **NEVER** run `git push` (or push commits/tags to any GitHub or remote repository) without the user's explicit, exclusive permission for that specific push.
   - Commit and push only when the user explicitly commands a push.

8. **Fresh Clone & Encrypted Vault Decrypt Directive (`ble-vault.enc`)**:
   - On a fresh clone, check whether `.local/secrets/.env.local` and `.tauri/ble.key` exist.
   - If missing, **do NOT invent placeholder `.env` or signing files**. Immediately tell the user: *"Vault detected (`ble-vault.enc`). Enter your vault password to unlock the workspace."*
   - Run `node scripts/vault.mjs unpack --pass "<password>"` only with the password the user gives (never guess). If decryption fails, relay the vault defense response (`"Nice try... go get a life."` on Attempt 1/2; `"Nice try, hacker... go get a life."` if Attempt 2/2 scrambles the vault).
   - Whenever `.env*`, `.local/`, `.tauri/*.key`, or `AGENTS.md` change locally, re-pack via `npm run vault:pack`.

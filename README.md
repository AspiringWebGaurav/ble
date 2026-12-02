# BLE — Battery Lock Engine

**Minimalist, cross-brand Windows battery charge-limit & live health flyout built with Rust, Tauri v2, and React 19.**

BLE lives quietly in your Windows system tray, keeps your laptop battery locked at a healthy charge threshold (default **60%**, or custom **1–90%**) when plugged in, and surfaces live battery health, wattage, voltage, and cycle diagnostics in a fast native tray flyout.

---

## Screenshots

| Light Flyout | Dark Flyout |
| :---: | :---: |
| ![BLE Light Flyout](docs/screenshots/ble-flyout-light.png) | ![BLE Dark Flyout](docs/screenshots/ble-flyout-dark.png) |

<p align="center">
  <img src="docs/screenshots/ble-settings.png" alt="BLE Settings & Diagnostics" width="424" />
</p>

---

## Key Features

- **Hardware Charge-Limit Lock**: Supports `60%`, `75%`, `80%`, or custom `1–90%` thresholds via native Windows ACPI / vendor adapters (`Lenovo EnergyDrv`, ASUS, Dell, HP, Acer, MSI, Samsung, LG, Toshiba, and generic ACPI fallbacks).
- **1-Click System Tray Flyout**: Pre-warmed frameless flyout anchored directly above the system tray / overflow icon with DWM VSync-paced resize transitions (`292×172` ↔ `424×424`).
- **Live Battery Diagnostics**: Real-time charge percentage, AC/bypass power flow (`0W · Bypass`), voltage, battery health %, cycle count, and critical battery safety checks.
- **Wake-Up Lock Enforcement**: Automatically re-applies your charge lock after Windows sleep/hibernation resume.
- **Local-First Persistence**: Embedded `redb` storage under `%LOCALAPPDATA%\BLE` with zero telemetry.
- **Silent Automatic OTA Updates**: Strict UI-open detection, Minisign Ed25519 signature verification, AES-256-GCM encrypted payload validation, 2s app-scoped activity guard, and atomic binary swap with automatic boot-health rollback.

---

## Tech Stack

- **Desktop & System Core**: Rust (2024 edition), Tauri v2, Win32 APIs (`windows-sys`), `redb`
- **Frontend UI**: React 19, TypeScript, Tailwind CSS v4, Motion (`framer-motion`), Lucide Icons
- **Build & Packaging**: Vite 8, NSIS (`SetCompress off`)

---

## Local Development

```bash
# Install dependencies
npm install

# Run in local dev supervisor (starts silently in system tray as v0.0.1)
npm run dev
```

### Static Checks & Tests

```bash
# TypeScript check
npx tsc --noEmit

# Rust clippy check
cargo clippy --manifest-path src-tauri/Cargo.toml --no-deps -- -D warnings

# Playwright UI suite
npm run test:playwright
```

---

## Project Structure

```text
ble/
├── src/                  # React 19 + Tailwind v4 UI
├── src-tauri/            # Rust backend (battery adapters, tray, Win32 flyout, OTA, redb)
├── scripts/              # Dev supervisor (dev.mjs, predev.mjs), Playwright suite, OTA shipper
├── docs/screenshots/     # UI screenshots for documentation
└── AGENTS.md             # Project rules & architecture directives
```

---

## Author

Built by **Gaurav Patil** — *By Dev, For Dev*.

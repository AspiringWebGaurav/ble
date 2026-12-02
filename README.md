# BLE — Battery Lock Engine

**Minimalist, cross-brand Windows battery charge-limit & live health system-tray flyout built with Rust, Tauri v2, and React 19.**

BLE sits quietly in your Windows system tray, locks your laptop battery at a healthy charge threshold (**60%** by default, or **75% / 80% / custom 1–90%**) when plugged into AC power, and gives you instant, 1-click access to live battery health, wattage, voltage, and cycle-count diagnostics.

---

## The Problem Statement

Most developers, students, and desk workers keep their laptops plugged into AC power for 8–14 hours a day. Without a hardware charge limiter, Windows and your laptop's Embedded Controller (EC) hold lithium-ion cells continuously at **100% state-of-charge (4.20V–4.35V per cell)**.

Holding a Li-ion battery at maximum voltage under sustained desk heat accelerates:
- **Electrolyte oxidation & SEI layer growth**, permanently shrinking full-charge capacity (`FullChargedCapacity` vs. `DesignCapacity`).
- **Elevated cell impedance**, causing sudden percentage drops and shortened unplugged runtime after 12–18 months.
- **Thermal wear** during compilation, gaming, or container workloads while trickle-charging at 100%.

### Why Not Just Use OEM Bloatware?

Laptop manufacturers already expose hardware conservation / charge-threshold toggles in their ACPI drivers and BIOS WMI tables — **but** they typically wrap a single hardware register behind **300–800 MB OEM control suites** packed with:
- Always-on background updaters, marketing feeds, and telemetry services
- Sluggish Electron/Web UIs just to toggle one battery switch
- Inconsistent tray accessibility and lost charge-lock state after sleep/hibernation

**BLE solves this by talking directly to the hardware driver / ACPI / WMI layer in native Rust** — no bloat, no telemetry, no account required, and instant 1-click control from the Windows system tray.

---

## Why BLE Is Needed

1. **Extend Battery Lifespan by 2–3×**: Capping charge at **60%–80%** dramatically lowers cell voltage stress when your laptop runs on AC power all day.
2. **True AC Power Bypass (`0W · Bypass`)**: Once the battery reaches your target threshold and locks, compatible laptops route AC power directly to the system motherboard without cycling the battery.
3. **Sleep / Wake Enforcement**: Windows sleep transitions can silently reset EC conservation flags on some firmware. BLE monitors wake events and automatically re-applies your desired lock.
4. **Zero-Telemetry, Local-First**: All settings and diagnostics stay locally inside `%LOCALAPPDATA%\BLE` (`redb`).
5. **Hardware Diagnostics at a Glance**: Instantly inspect battery health (`%`), cycle count, live charge/discharge wattage, pack voltage, and safety status without opening PowerShell `powercfg /batteryreport`.

---

## Screenshots

| Light Flyout | Dark Flyout |
| :---: | :---: |
| ![BLE Light Flyout](docs/screenshots/ble-flyout-light.png) | ![BLE Dark Flyout](docs/screenshots/ble-flyout-dark.png) |

<p align="center">
  <img src="docs/screenshots/ble-settings.png" alt="BLE Settings & Diagnostics" width="424" />
</p>

---

## Supported Hardware & Backends

BLE reads universal Windows battery telemetry via native Win32 `IOCTL_BATTERY_QUERY_INFORMATION` / `IOCTL_BATTERY_QUERY_STATUS` on every Windows laptop, and enforces hardware charge limits through dedicated vendor backends in [`src-tauri/src/battery.rs`](src-tauri/src/battery.rs):

| Vendor / Platform | Backend Identifier | Hardware Interface |
| :--- | :--- | :--- |
| **Lenovo (IdeaPad / Legion / Yoga)** | `LenovoEnergyDrv` | `\\.\EnergyDrv` (`AcpiVpc.sys`, IOCTL `0x831020F8`) |
| **Lenovo (ThinkPad)** | `LenovoThinkPadWmi` | `root\WMI` (`Lenovo_BiosSetting` / `Lenovo_SetBiosSetting`) |
| **ASUS (ROG / TUF / ZenBook / VivoBook)** | `AsusAtkAcpi` | `\\.\ATKACPI` (Battery Health Charging RSOC limit) |
| **Dell (Latitude / XPS / Precision / Inspiron)** | `DellCommandWmi` | Dell BIOS / Command WMI charge threshold |

> Note: Charge-limit enforcement requires the vendor's ACPI / BIOS interface to be present on the machine. Live battery health, voltage, power flow, and cycle telemetry work across all Windows laptops with ACPI battery drivers.

---

## Architecture & Engineering Highlights

- **Native Rust Core + Tauri v2**: Low-overhead Win32 integration (`windows-sys`) paired with a lightweight React 19 + Tailwind CSS v4 frontend.
- **Instant 1-Click System Tray Flyout**:
  - Starts silently in the system tray (`--tray`) with a pre-warmed hidden WebView2 window so the first tray click opens instantaneously with zero startup flash.
  - Anchors directly above the Windows 11 system tray or overflow flyout (`TopLevelWindowForOverflowXamlIsland`), with DWM VSync-paced resize transitions (`292×172` ↔ `424×424`).
  - Offloads hardware battery polling to background threads so opening the UI never stalls the tray thread.
- **Persistent Embedded Storage (`redb`)**: Stores user preferences, lock targets, and agreement state safely in `%LOCALAPPDATA%\BLE\ble.db` with automatic corruption recovery (`rescue.rs`).
- **Cryptographically Verified OTA Pipeline (`ota.rs`)**:
  - Triggers strictly when the UI is opened by the user (100% idle while hidden in the tray).
  - Verifies **Minisign Ed25519** signatures and **AES-256-GCM** encrypted binary containers (`BLE__OTA`), validates PE headers (`MZ`, `PE\0\0`, `0x8664`), defers if you clicked/typed in BLE within 2 seconds (`QUEUED`), swaps atomically, and preserves exact flyout position across restarts.
  - Built-in boot-health probation rolls back automatically if a new binary fails to stabilize.

---

## Getting Started

### Prerequisites

- **Windows 10 / 11 (x64)**
- **Node.js** (v20+) & **npm**
- **Rust toolchain** (`rustup` / `cargo`) & MSVC Build Tools

### Local Development

```bash
# 1. Install frontend & CLI dependencies
npm install

# 2. Launch the local dev supervisor (starts silently in system tray as v0.0.1)
npm run dev
```

Click the **BLE** icon in your Windows system tray to open the flyout.

### Verification & Tests

```bash
# TypeScript type check
npx tsc --noEmit

# Rust Clippy lint check (warnings as errors)
cargo clippy --manifest-path src-tauri/Cargo.toml --no-deps -- -D warnings

# Playwright UI test suite
npm run test:playwright
```

---

## Project Structure

```text
ble/
├── src/                      # React 19 + TypeScript + Tailwind v4 UI
│   ├── App.tsx               # Flyout & Settings views, OTA stage indicator
│   ├── api.ts                # Tauri IPC wrappers
│   └── components/           # BrandLogo & Aceternity UI primitives
├── src-tauri/                # Rust backend & Win32 engine
│   ├── src/battery.rs        # Vendor ACPI/WMI lock backends & Win32 battery IOCTLs
│   ├── src/windows_ui.rs     # Tray anchoring, DWM VSync resize, prewarmed flyout
│   ├── src/tray.rs           # System tray icon, tooltip & context menu
│   ├── src/ota.rs            # Minisign + AES-256-GCM OTA updater & rollback
│   ├── src/db.rs             # Embedded redb persistence
│   └── installer.nsi         # Clean Windows NSIS installer
├── scripts/                  # Dev supervisor (dev.mjs, predev.mjs), Playwright & ship scripts
├── docs/screenshots/         # UI screenshots for documentation
└── AGENTS.md                 # Project rules & architecture directives
```

---

## Disclaimer & Author

BLE communicates with your laptop's built-in battery controller and Windows power APIs and is provided strictly **"AS IS"** without warranty.

Built by **Gaurav Patil** — *By Dev, For Dev*.

# Raven

**Raven** is an open-source client modification for **Discord Phoenix** built in Rust. It injects a native runtime into Discord Phoenix without modifying Discord's binaries on disk, providing a WebAssembly plugin system, an integrated settings UI, custom CSS themes, a remote badge system, and a self-contained Windows installer.

> **Support & Community:** [Join the Raven Discord](https://discord.gg/m6NyWQkaSc)

---

## Features

- **Native Phoenix Runtime** — Hooks directly into Discord Phoenix at launch via `raven_loader.dll` without patching Phoenix executables.
- **WebAssembly Plugin System** — Sandboxed plugins compiled to WebAssembly (`wasm32-wasip1`) using a typed WIT interface (`raven-sdk`), plus a separate **Plugin Catalog** synced from GitHub.
- **Integrated Settings UI** — Native GPUI-rendered **Raven Settings** modal inside Discord Phoenix for managing plugins, catalog entries, themes, and updates.
- **Remote Dynamic Badges** — Displays `founder`, `staff`, and `supporter` badges in user profile popouts, synced over HTTPS from [`badges.json`](badges.json) with local offline caching.
- **Custom Themes** — Loads and validates CSS themes from the local themes directory.
- **One-Time Windows Installer & Short-Lived Launcher** — `RavenInstaller.exe` detects Discord Phoenix automatically, installs/updates/repairs Raven, redirects Discord shortcuts and `discord://` protocol launches, and uninstalls cleanly. `RavenBootstrap.exe` starts Phoenix with Raven attached and exits immediately with no background service or window.

---

## How It Works

```text
User launches Discord (Shortcut / Start Menu / discord://)
   │
   ▼
RavenBootstrap.exe (short-lived, hidden)
   ├─ Locates the installed Discord Phoenix build
   ├─ Launches Phoenix with raven_loader.dll attached
   └─ Exits immediately
         │
         ▼
raven_loader.dll (inside Discord Phoenix)
   ├─ Runs version-checked signature scans (raven-sigs / raven-sigscan)
   ├─ Installs inline/PLT hooks (raven-hook)
   └─ Starts raven-runtime & raven-runtime-desktop
         ├─ Loads enabled WebAssembly plugins (raven-plugin-pack)
         ├─ Syncs remote badges from badges.json every 5 minutes
         ├─ Serves local badge icons & assets over loopback
         └─ Renders the Raven Settings UI inside Phoenix
```

### Remote Badges (`badges.json`)

Raven fetches [`badges.json`](badges.json) over HTTPS at startup and refreshes it approximately every 5 minutes in the background, caching the last valid configuration locally (`remote-badges.json`) for offline resilience.

Supported badge IDs:
- `founder` — Raven Founder
- `staff` — Raven Staff
- `supporter` — Raven Supporter

```json
{
  "version": 1,
  "updated_at": "2026-12-17T12:00:00Z",
  "badges": [
    {
      "user_id": "884451958784675860",
      "badge_id": "founder"
    }
  ]
}
```

---

## Installation

1. Download the latest `RavenInstaller.exe` from [GitHub Releases](https://github.com/ravenwo/raven/releases/latest).
2. Run `RavenInstaller.exe` and click **Install / Update Raven**.
3. Discord Phoenix will launch with Raven loaded. Future launches from your desktop shortcut, Start Menu, or `discord://` links will load Raven automatically.

To remove Raven and restore your original Discord shortcuts, run `RavenInstaller.exe` and click **Uninstall Raven**.

---

## Repository Layout

| Path | Description |
| :--- | :--- |
| `crates/raven-launcher` | `RavenInstaller.exe` GUI installer and `RavenBootstrap.exe` launcher |
| `crates/raven-loader` | Native DLL/shared-library loader injected into Discord Phoenix |
| `crates/raven-runtime` | Core runtime: plugin manager, remote badge sync, catalog, and self-updater |
| `crates/raven-runtime-desktop` | Desktop Phoenix integration, GPUI settings modal, and badge icon server |
| `crates/raven-ui-desktop` | Native Windows UI helpers |
| `crates/raven-core` | Shared configuration, storage paths, and catalog validation |
| `crates/raven-sigs` & `crates/raven-sigscan` | Version-checked signature scanners for Discord Phoenix |
| `crates/raven-hook` | Inline and PLT hooking primitives |
| `crates/raven-themes` | CSS theme parser and validator |
| `crates/raven-sdk` & `crates/raven-sdk-macros` | Rust SDK and procedural macros for Raven Wasm plugins |
| `crates/raven-plugin-pack` | WebAssembly plugin host and WIT bindings |
| `plugins-wasm/` | Bundled WebAssembly plugins |
| `wit/` | WIT interface definitions for Raven plugins |
| `assets/` | Embedded Raven badge icons |
| `installer/` | Windows release build script (`build-windows.ps1`) |
| `badges.json` | Remote badge assignment configuration |

---

## Building from Source (Windows)

### Prerequisites

- [Rust](https://rustup.rs/) toolchain with the `wasm32-wasip1` target:
  ```powershell
  rustup target add wasm32-wasip1
  ```
- Windows 10/11 (x64) with MSVC build tools

### Build Installer

```powershell
.\installer\build-windows.ps1
```

The script compiles the WebAssembly plugins, `raven_loader.dll`, `RavenBootstrap.exe`, and packages the self-contained `RavenInstaller.exe` under `outputs\Raven-preview\win-x64-installer-<timestamp>\`.

### Run Tests

```powershell
cargo test --workspace
```

---

## Contributing, Security & License

- **Contributing:** See [CONTRIBUTING.md](CONTRIBUTING.md)
- **Security:** See [SECURITY.md](SECURITY.md)
- **License & Notices:** See [LICENSE](LICENSE) and [NOTICE.md](NOTICE.md)

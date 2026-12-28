# Raven

**Raven** is an open-source client modification for **Discord Phoenix** built in Rust. It injects a native runtime into Discord Phoenix without modifying Discord's binaries on disk, providing a WebAssembly plugin system, an integrated settings UI, custom CSS themes, a remote badge system, and a self-contained Windows installer.

> **Support & Community:** [Join the Raven Discord](https://discord.gg/m6NyWQkaSc)

---

## Features

- **Native Phoenix Runtime** — Hooks directly into Discord Phoenix at launch via `raven_loader.dll` without patching Phoenix executables.
- **WebAssembly Plugin System** — Sandboxed plugins compiled to WebAssembly (`wasm32-wasip1`) using a typed WIT interface (`raven-sdk`). Plugin sources and the **Plugin Catalog** live in [`ravenwo/plugins`](https://github.com/ravenwo/plugins).
- **Integrated Settings UI** — Native GPUI-rendered **Raven Settings** modal inside Discord Phoenix for managing plugins, catalog entries, themes, and updates.
- **Custom Themes** — Loads and validates CSS themes from the local themes directory, with ready-made themes from [`ravenwo/themes`](https://github.com/ravenwo/themes) listed in the Themes tab.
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
         └─ Renders the Raven Settings UI inside Phoenix
```

---

## Installation

1. Download the latest `RavenInstaller.exe` from [GitHub Releases](https://github.com/ravenwo/raven/releases/latest).
2. Run `RavenInstaller.exe` and click **Install / Update Raven**. It installs for your Windows user and does not need administrator rights.
3. Discord Phoenix will launch with Raven loaded. Future launches from your desktop shortcut, Start Menu, or `discord://` links will load Raven automatically.

Raven runs inside Discord Phoenix. It loads into any Discord Phoenix build version: there is no per-build allowlist, because the scanners find what they need by pattern, so a new Discord update needs no new Raven release. When a new build cannot satisfy a hook, the feature that needs it stays off (element rules, for example, turn off with a log line and a banner) instead of stopping Raven. On Windows, Raven finds every install: Stable (`Discord`), PTB (`DiscordPTB`), Canary (`DiscordCanary`) and the standalone Discord Phoenix app (`DiscordPhoenix`), and uses the newest build. The older Electron-based Discord client (`app-*`) is not supported and is not modified.

To remove Raven and restore your original Discord shortcuts, run `RavenInstaller.exe` and click **Uninstall Raven**.

### Plugins and Themes

All plugins live in [`ravenwo/plugins`](https://github.com/ravenwo/plugins) and all themes live in [`ravenwo/themes`](https://github.com/ravenwo/themes). To add a plugin or a theme, or to fix one, open a pull request in those repositories; you do not need to change this app repository. Raven's **Plugin Catalog** and **Theme Catalog** read their `index.json` files.

To bring a merged plugin change into Raven, move the `plugins-wasm` submodule to the new commit in the plugins repository (`git submodule update --remote plugins-wasm`) and commit it before the next build. Theme changes need no app commit because Raven reads the theme catalog from `main`.

---

## Repository Layout

| Path | Description |
| :--- | :--- |
| `crates/raven-launcher` | `RavenInstaller.exe` GUI installer and `RavenBootstrap.exe` launcher |
| `crates/raven-loader` | Native DLL/shared-library loader injected into Discord Phoenix |
| `crates/raven-runtime` | Core runtime: plugin manager, catalog, and self-updater |
| `crates/raven-runtime-desktop` | Desktop Phoenix integration and GPUI settings modal |
| `crates/raven-ui-desktop` | Native Windows UI helpers |
| `crates/raven-core` | Shared configuration, storage paths, and catalog validation |
| `crates/raven-sigs` & `crates/raven-sigscan` | Version-checked signature scanners for Discord Phoenix |
| `crates/raven-hook` | Inline and PLT hooking primitives |
| `crates/raven-themes` | CSS theme parser and validator |
| `crates/raven-sdk` & `crates/raven-sdk-macros` | Rust SDK and procedural macros for Raven Wasm plugins |
| `crates/raven-plugin-pack` | WebAssembly plugin host and WIT bindings |
| `plugins-wasm/` | Bundled WebAssembly plugins, a git submodule of [`ravenwo/plugins`](https://github.com/ravenwo/plugins) |
| `wit/` | WIT interface definitions for Raven plugins |
| `installer/` | Windows release build script (`build-windows.ps1`) |

---

## Building from Source (Windows)

### Prerequisites

- [Rust](https://rustup.rs/) toolchain with the `wasm32-wasip1` target:
  ```powershell
  rustup target add wasm32-wasip1
  ```
- Windows 10/11 (x64) with MSVC build tools

### Get the Plugin Sources

`plugins-wasm/` is a git submodule with the plugins from [`ravenwo/plugins`](https://github.com/ravenwo/plugins). A fresh clone needs it before a build:

```powershell
git submodule update --init --recursive
```

`installer\build-windows.ps1` fetches the submodule by itself when it is missing.

### Build Installer

```powershell
.\installer\build-windows.ps1
```

The script compiles the WebAssembly plugins, `raven_loader.dll`, `RavenBootstrap.exe`, and packages the self-contained `RavenInstaller.exe` under `outputs\Raven-preview\win-x64-installer-<timestamp>\`.

### Sign the Installer

`build-windows.ps1` signs `RavenBootstrap.exe`, `raven_loader.dll`, and `RavenInstaller.exe` with `signtool.exe` from the Windows SDK.

```powershell
.\installer\build-windows.ps1 -SelfSigned
```

`-SelfSigned` creates or reuses a local `CN=Raven Local Signing` certificate for the current user. To sign with your own certificate, pass `-CertificateThumbprint <thumbprint>` (or set `RAVEN_SIGN_CERT`) for a certificate in `Cert:\CurrentUser\My`, or `-PfxPath <path>` and `-PfxPassword <password>` (or set `RAVEN_SIGN_PFX` and `RAVEN_SIGN_PFX_PASSWORD`). Signatures are timestamped through `http://timestamp.digicert.com` by default; set `RAVEN_SIGN_TIMESTAMP_URL` to another URL or to `none` to skip the timestamp. A self-signed certificate creates a valid Authenticode signature, but Windows shows an unknown publisher until the certificate is trusted on the PC.

### Run Tests

```powershell
cargo test --workspace
```

---

## Contributing & License

- **Plugins:** See [`ravenwo/plugins`](https://github.com/ravenwo/plugins)
- **Themes:** See [`ravenwo/themes`](https://github.com/ravenwo/themes)
- **Contributing:** See [CONTRIBUTING.md](CONTRIBUTING.md)
- **License:** See [LICENSE](LICENSE)

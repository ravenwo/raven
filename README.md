# Raven

**Raven** is an open-source client modification for **Discord Phoenix** built in Rust. It injects a native runtime into Discord Phoenix without modifying Discord's binaries on disk, providing a WebAssembly plugin system, an integrated settings UI, custom CSS themes, a remote badge system, and a self-contained Windows installer.

> **Support & Community:** [Join the Raven Discord](https://discord.gg/m6NyWQkaSc) like a good boy :)

---

## Features

- **Native Phoenix Runtime** — Hooks directly into Discord Phoenix at launch via `raven_loader.dll` without patching Phoenix executables.
- **WebAssembly Plugin System** — Sandboxed plugins compiled to WebAssembly (`wasm32-wasip1`) using a typed WIT interface (`raven-sdk`). Plugin sources and the **Plugin Catalog** live in [`ravenwo/plugins`](https://github.com/ravenwo/plugins).
- **Integrated Settings UI** — Native GPUI-rendered **Raven Settings** modal inside Discord Phoenix for managing plugins, catalog entries, themes, and updates.
- **Custom Themes** — Loads and validates CSS themes from the local themes directory, with ready-made themes from [`ravenwo/themes`](https://github.com/ravenwo/themes) listed in the Themes tab.
- **Liquid Glass Theme** — [`themes/liquid-glass.theme.css`](themes/liquid-glass.theme.css) gives Raven translucent, rounded glass surfaces that follow Apple's Liquid Glass look in dark and light mode. The Windows and macOS installers put it in Raven's themes folder, and Raven on Android and iOS ships it in its themes folder, so it shows up in Raven Settings → Themes on desktop and under Themes on phones. It is also listed in the [Theme Catalog](https://github.com/ravenwo/themes).
- **One-Time Windows Installer & Short-Lived Launcher** — `RavenInstaller.exe` detects Discord Phoenix automatically, installs/updates/repairs Raven, redirects Discord shortcuts and `discord://` protocol launches, and uninstalls cleanly. `RavenBootstrap.exe` starts Phoenix with Raven attached and exits immediately with no background service or window.
- **macOS Disk Image & Raven Web** — every release also ships `Raven.dmg` for Mac, the **Raven Web** browser extension for Chrome and Firefox, and the Liquid Glass theme file.
- **Raven for Android and iOS** — the mobile runtime in `crates/raven-runtime-mobile` runs Raven inside Discord on phones: the same plugins, and CSS themes painted into Phoenix's mobile color tables. [`ravenwo/android`](https://github.com/ravenwo/android) ships **normal Discord for Android patched** (359.24 Stable, `com.discord`, plus `libraven_loader.so` and the bundled plugins), so you do not need a Phoenix alpha build or Nitro early access; an earlier release keeps the same patch on Discord 359.211 Alpha. [`ravenwo/ios`](https://github.com/ravenwo/ios) holds the IPA patcher for a decrypted Discord 358.0 IPA.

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
2. Run `RavenInstaller.exe` and click **Install / Update Raven**. It installs for your Windows user and does not need administrator rights, and it adds the Liquid Glass theme to Raven's themes folder.
3. Discord Phoenix will launch with Raven loaded. Future launches from your desktop shortcut, Start Menu, or `discord://` links will load Raven automatically.

Raven runs inside Discord Phoenix. It loads into any Discord Phoenix build version: there is no per-build allowlist, because the scanners find what they need by pattern, so a new Discord update needs no new Raven release. When a new build cannot satisfy a hook, the feature that needs it stays off (element rules, for example, turn off with a log line and a banner) instead of stopping Raven. On Windows, Raven finds every install: Stable (`Discord`), PTB (`DiscordPTB`), Canary (`DiscordCanary`) and the standalone Discord Phoenix app (`DiscordPhoenix`), and uses the newest build. The older Electron-based Discord client (`app-*`) is not supported and is not modified.

To remove Raven and restore your original Discord shortcuts, run `RavenInstaller.exe` and click **Uninstall Raven**.

### macOS

Download `Raven.dmg` from [GitHub Releases](https://github.com/ravenwo/raven/releases/latest), open it, and double-click **Install Raven.command**. The script puts the loader in `~/Library/Application Support/Raven`, puts the bundled plugins and the Liquid Glass theme in `~/Library/Application Support/libdiscord/raven/` where the runtime reads them, builds a `Raven.app` from your installed Discord Phoenix app, and ad-hoc signs it. Run `raven-macos.sh --launcher-only` to refresh `Raven.app` after a Discord update, or `raven-macos.sh --uninstall` to remove Raven from `Raven.app`.

To build the disk image on a Mac, run `./installer/build-macos.sh` (it needs Rust with the two Apple targets and Xcode Command Line Tools). The build and the release workflow need the `raven-loader` crate and the `raven-plugin-pack` packer to compile for macOS.

### Raven Web (browser extension)

Every release includes `raven-web-chrome.zip` (Chrome, Edge, Brave) and `raven-web-firefox.zip`. Unpack the zip, open your browser's extensions page, turn on developer mode, and load the unpacked folder. Raven Web maps a theme's colors onto Discord Web, with the Liquid Glass theme built in, the Theme Catalog, and a box for your own CSS.

To build it from source, run `node browser-extension/scripts/build.mjs`.

### Liquid Glass theme

`themes/liquid-glass.theme.css` is also a release asset and is listed in the [Theme Catalog](https://github.com/ravenwo/themes) as `liquid-glass.theme.css`. Raven reads themes from its `themes` folder, and the Raven installers put the file there for you: `RavenInstaller.exe` embeds it, and the macOS installer copies it. After you install or update Raven, open User Settings → **Raven Settings** → **Themes** and turn on **Liquid Glass**. On Windows, an update replaces the bundled theme only if you did not edit it, and it keeps a file you edited. The macOS installer keeps an existing copy as it is. The theme switches between dark and light with Discord's appearance, and the Raven Web extension includes the same theme.

### Mobile (Android and iOS)

Raven runs inside Discord Phoenix on phones through `raven-runtime-mobile` (with `raven-ui-mobile` and `raven-wire`), started by `raven-loader` built for the phone's ABI. `raven-patcher` puts the loader, its ShadowHook helper library and the bundled wasm plugins into a Discord build: a merged APK for Android, or a decrypted IPA for iOS. Themes use the same `.theme.css` files as desktop; the mobile paint turns them into Phoenix's four color tables, so Liquid Glass works on phones too, and it is in the phone's themes folder from the start. Mobile **Themes** also has the **Theme Catalog**, which reads `ravenwo/themes` `index.json` from GitHub and lists only themes whose `@platform` tag includes `mobile` (or the phone's OS). Mobile bundles the plugins that `ravenwo/plugins` publishes as a packed WebAssembly zip on its GitHub release, and each plugin manifest carries its platform label: plugins that need desktop-only features say `desktop`, so Raven does not start them on a phone.

- **Android** ([`ravenwo/android`](https://github.com/ravenwo/android)): Releases carry `Raven-Discord-359024-arm64.apk`, normal Discord 359.24 Stable patched in place (package `com.discord`, label Discord) to start Phoenix with Raven and the bundled plugins. The old release `Raven-Android-359211-arm64.apk` puts the same patch on Discord 359.211 Alpha as a side-by-side **Raven** app. `scripts/build-apk.sh` rebuilds either with the Android NDK and the `aarch64-linux-android` Rust target.
- **iOS** ([`ravenwo/ios`](https://github.com/ravenwo/ios)): `scripts/patch-ipa.sh` (macOS with Xcode) builds `libraven_loader.dylib` for `aarch64-apple-ios` and patches a decrypted Discord 358.0 IPA, unsigned for sideloading. The `iOS` workflow does the same on a macOS runner and publishes the IPA on each `v*` tag.

On both phones, open **Settings -> Raven** for plugins, and **Themes** for the installed **Liquid Glass** theme and the **Theme Catalog**. Custom Raven badge icons load the badge art from the [Raven badges repository](https://github.com/ravenwo/badges) instead of Discord's missing CDN icons.

`raven-sigscan --check-mobile <libapp.so>` runs the mobile locators against a host library from a Discord APK. All four (access evaluator, color tables, viewer star, emoji check) match the `libapp.so` of Discord 359.24 Stable and 359.11 Alpha.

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
| `crates/raven-runtime-mobile` | Mobile (Android and iOS) runtime: bridge, settings, UI patches and theme tables |
| `crates/raven-ui-mobile` | Codec for mobile UI-op batches and view events |
| `crates/raven-wire` | Tagged values and frames for the mobile guest/host bridge |
| `crates/raven-patcher` | Patches and signs Discord split APKs and decrypted IPAs to load Raven |
| `crates/raven-ui-desktop` | Native Windows UI helpers |
| `crates/raven-core` | Shared configuration, storage paths, and catalog validation |
| `crates/raven-sigs` & `crates/raven-sigscan` | Version-checked signature scanners for Discord Phoenix |
| `crates/raven-hook` | Inline and PLT hooking primitives |
| `crates/raven-themes` | CSS theme parser and validator |
| `crates/raven-sdk` & `crates/raven-sdk-macros` | Rust SDK and procedural macros for Raven Wasm plugins |
| `crates/raven-plugin-pack` | WebAssembly plugin host and WIT bindings |
| `plugins-wasm/` | Bundled WebAssembly plugins, a git submodule of [`ravenwo/plugins`](https://github.com/ravenwo/plugins) |
| `wit/` | WIT interface definitions for Raven plugins |
| `installer/` | Windows release build script (`build-windows.ps1`), macOS build script (`build-macos.sh`), and the macOS installer template (`installer/macos/raven-macos.sh`) |
| `themes/` | Built-in Liquid Glass theme (`themes/liquid-glass.theme.css`), also listed in [`ravenwo/themes`](https://github.com/ravenwo/themes) |
| `browser-extension/` | Raven Web browser extension for Chrome and Firefox (Manifest V3): popup, content script, tests and zip build script |
| `.github/workflows/release.yml` | Release workflow: builds and publishes the Windows installer, macOS disk image and loader files, the Raven Web zips, and the Liquid Glass theme on every `v*` tag |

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

## Releases

Push a version tag such as `v0.3.8` (the tag must match the workspace version in `Cargo.toml`). [`.github/workflows/release.yml`](.github/workflows/release.yml) then builds these files and attaches them to the GitHub release for that tag:

| Asset | For | Built by |
| :--- | :--- | :--- |
| `RavenInstaller.exe` | Windows | `installer/build-windows.ps1` (self-signed; a `RAVEN_SIGN_PFX` secret signs with your own certificate) |
| `Raven.dmg` | macOS | `installer/build-macos.sh` (runs on `macos-14`) |
| `raven-macos.sh`, `libraven_loader-macos-arm64.dylib`, `libraven_loader-macos-x86_64.dylib` | macOS updates (names the runtime expects) | same macOS build |
| `raven-web-chrome.zip`, `raven-web-firefox.zip` | Chrome, Edge, Brave, Firefox | `node browser-extension/scripts/build.mjs` |
| `liquid-glass.theme.css` | Raven Settings | copied from `themes/` |

The workflow uses the automatic `GITHUB_TOKEN` for the release. The mobile apps are released in their own repositories: [`ravenwo/ios`](https://github.com/ravenwo/ios) and [`ravenwo/android`](https://github.com/ravenwo/android).

---

## Contributing & License

- **Plugins:** See [`ravenwo/plugins`](https://github.com/ravenwo/plugins)
- **Themes:** See [`ravenwo/themes`](https://github.com/ravenwo/themes)
- **Contributing:** See [CONTRIBUTING.md](CONTRIBUTING.md)
- **License:** See [LICENSE](LICENSE)

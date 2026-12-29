# Contributing to Raven

Thank you for your interest in contributing to Raven!

## Where your change goes

- **Plugins:** plugin code and the Plugin Catalog live in [`ravenwo/plugins`](https://github.com/ravenwo/plugins). Open plugin fixes and new plugins there.
- **Themes:** theme files live in [`ravenwo/themes`](https://github.com/ravenwo/themes). Open theme fixes and new themes there. The Liquid Glass theme is also shipped inside the Raven installer as `themes/liquid-glass.theme.css`; keep that copy the same as the one in `ravenwo/themes`.
- **Raven app:** change this repository for the runtime, settings UI, installer, scanners, and other app code.
- **Raven Web:** the browser extension lives in `browser-extension/` in this repository. Run `node --test browser-extension/tests/` before you open a pull request.
- **Mobile:** the Android and iOS runtime crates (`raven-runtime-mobile`, `raven-ui-mobile`, `raven-wire`, `raven-patcher`) live in this repository. The phone builds live in [`ravenwo/android`](https://github.com/ravenwo/android) (patched Discord APK) and [`ravenwo/ios`](https://github.com/ravenwo/ios) (IPA patcher); open package, signing and release fixes there.

## Development Setup (Windows)

1. Install Rust (with `x86_64-pc-windows-msvc` and `wasm32-unknown-unknown` targets) and Visual Studio Build Tools 2022 (Desktop development with C++).
2. Get the plugin sources too. `plugins-wasm/` is a git submodule of [`ravenwo/plugins`](https://github.com/ravenwo/plugins):
   ```powershell
   git submodule update --init --recursive
   ```
3. Run the workspace tests:
   ```powershell
   cargo test --workspace
   ```
4. Build the Wasm plugins and self-contained Windows installer:
   ```powershell
   .\installer\build-windows.ps1
   ```
   The script fetches the `plugins-wasm` submodule by itself when it is missing.

## Guidelines

- Keep changes focused and well-tested.
- Never commit private tokens, credentials, or user data.
- For bug reports or feature ideas, open an issue using the GitHub issue templates or join [Raven Discord](https://discord.gg/m6NyWQkaSc).

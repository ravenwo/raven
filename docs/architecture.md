# Raven Architecture

Raven runs inside Discord Phoenix by loading `raven_loader.dll` via `RavenBootstrap.exe` at startup.

## Crates

- `raven-launcher`: Windows installer (`RavenInstaller.exe`) and hidden short-lived launcher (`RavenBootstrap.exe`).
- `raven-loader`: Initializes the runtime inside the Phoenix process after verifying the Phoenix build version.
- `raven-sigs` / `raven-sigscan`: Resolves Phoenix native function addresses and validates compatibility across builds without patching Phoenix binaries.
- `raven-hook`: Low-level function hooking used by runtime features.
- `raven-core`: Settings persistence, plugin catalog parsing, and Windows/platform helpers.
- `raven-runtime`: Cross-platform plugin, theme, and external catalog runtime.
- `raven-runtime-desktop`: Desktop Phoenix integration, JS plugin host, GPUI settings panel, and profile badge rendering.
- `raven-ui-desktop`: Native tray/menu/window helpers for the desktop client.
- `raven-themes`: Theme parsing and CSS property handling.

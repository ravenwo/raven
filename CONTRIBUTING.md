# Contributing to Raven

Thank you for your interest in contributing to Raven!

## Development Setup (Windows)

1. Install Rust (with `x86_64-pc-windows-msvc` and `wasm32-unknown-unknown` targets) and Visual Studio Build Tools 2022 (Desktop development with C++).
2. Run the workspace tests:
   ```powershell
   cargo test --workspace
   ```
3. Build the Wasm plugins and self-contained Windows installer:
   ```powershell
   .\installer\build-windows.ps1
   ```

## Guidelines

- Keep changes focused and well-tested.
- Never commit private tokens, credentials, or user data.
- For bug reports or feature ideas, open an issue using the GitHub issue templates or join [Raven Discord](https://discord.gg/m6NyWQkaSc).

# Raven plugins

Each folder contains one Raven-authored JavaScript module in `index.js` and a short `README.md` describing its purpose and limits. The header declares the module ID, description, version, author, permissions, platform, and optional default state. The launcher packages module source as `plugins/<id>.js` and stages missing files into Raven's Phoenix data folder on launch.

Raven's in-process runtime exposes the `raven` JavaScript namespace. A module only works when the API it calls is implemented and the relevant Phoenix hook resolves for the supported build. Modules should fail safely when optional hooks are unavailable and must not read, log, or persist Discord credentials.

Optional modules are off by default. `no-track` is Raven's privacy baseline and is enabled by default. `message-logger` is memory-only and off by default. Each module README records known behavior and limits; the feature inventory at [`../docs/feature-parity.md`](../docs/feature-parity.md) tracks broader coverage.

Regenerate [`catalog.json`](catalog.json) with `python tools/generate_plugin_catalog.py`. Vencord is only a behavior checklist; Raven implementations and descriptions must remain Raven-owned. See the root [NOTICE.md](../NOTICE.md) for adapted integration source attribution.

Community plugins are separate from these bundled modules. Add them under [`../catalog/plugins`](../catalog/plugins/README.md); the GitHub workflow generates that public index, and the in-client Catalog filters out every bundled ID.

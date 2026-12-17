# Repository tools

Run commands from the Raven repository root.

## Plugin catalog

`python tools/generate_plugin_catalog.py` reads each `plugins/<id>/index.js` metadata header, checks required fields and references, and writes `plugins/catalog.json`.

`python tools/generate_public_catalog.py` reads `catalog/plugins/<id>/index.js`, checks community metadata, calculates each source hash, and writes the optional public catalog at `catalog/index.json`. The GitHub Actions workflow runs it when community plugins or the bundled catalog change on `main`.

## Feature parity inventory

`python tools/generate_feature_matrix.py work/references/vencord/src/plugins` writes `docs/feature-parity.md`. The argument must point to a separate, read-only Vencord checkout. The generator reads directory names only; it does not import or copy feature code. Reference checkouts belong under ignored `work/references/` and are not included in Raven's Git history.

The parity generator also writes `docs/feature-parity.json` for tooling and a future Raven feature manager.

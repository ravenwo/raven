# Community plugins

Put each public Raven-compatible plugin in its own folder here. The folder name is its stable plugin ID. Include an `index.js` with Raven metadata and a short `README.md`:

```js
// @description Briefly says what the plugin does
// @version 0.1.0
// @author Your Name
// @permissions
// @platform desktop
// @enabled false
```

When a change under this directory reaches `main`, GitHub Actions regenerates `catalog/index.json`. Raven downloads the plugin over HTTPS and verifies the SHA-256 published in that index. Keep bundled plugins under `plugins/`; the community catalog generator filters their IDs out automatically.

Only submit plugins you have reviewed and are allowed to publish. A catalog entry makes code installable by Raven users.

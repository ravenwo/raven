# Raven Web (browser extension)

Raven Web brings Raven themes to Discord in the browser. It reads a Raven
`.theme.css` file, maps its palette to the CSS custom properties of Discord's
web client, and applies the result to `discord.com`, `ptb.discord.com` and
`canary.discord.com`.

The extension works with Chrome (Manifest V3) and Firefox 128 or newer. Each
release publishes two archives:

| File | Browser |
| :--- | :--- |
| `raven-web-chrome.zip` | Chrome, Edge, Brave, Opera and other Chromium browsers |
| `raven-web-firefox.zip` | Firefox |

## Features

- **Liquid Glass built in** — the Liquid Glass theme from `themes/liquid-glass.theme.css` works offline and follows the page's dark or light look.
- **Theme catalog** — lists the themes from [`ravenwo/themes`](https://github.com/ravenwo/themes) and downloads the one you pick, checking its SHA-256.
- **Custom themes** — paste a Raven `.theme.css` file or choose one from disk.
- **On/off switch** — turns theming off without removing the extension.

Raven Web maps color variables only. Element rules (`#sidebar-nav`, `#user-panels`, …) name Discord Phoenix containers, which the web client does not have, so the extension leaves them out.

## Install from a release

Download `raven-web-chrome.zip` or `raven-web-firefox.zip` from the
[latest release](https://github.com/ravenwo/raven/releases/latest) and
unpack it into a folder:

- **Chrome / Edge / Brave:** open `chrome://extensions`, turn on **Developer mode**, click **Load unpacked** and choose the unpacked folder.
- **Firefox:** open `about:debugging#/runtime/this-firefox`, click **Load Temporary Add-on…** and choose `manifest.json` inside the unpacked folder.

## Build from source

The extension uses plain JavaScript modules and has no dependencies. Node.js 20 or newer is enough.

```sh
cd browser-extension
npm test                                    # unit tests (Node test runner)
npm run build                               # dist/chrome, dist/firefox, zips in dist/
node scripts/build.mjs --out ../outputs/browser-extension --version 0.3.7
```

`scripts/build.mjs` copies `src/` to `dist/<browser>/`, writes that browser's
manifest with the release version, adds `themes/liquid-glass.theme.css`, and
packs `raven-web-chrome.zip` and `raven-web-firefox.zip`. The release workflow
(`.github/workflows/release.yml`) runs it for every `v*` tag.

## Layout

| Path | Description |
| :--- | :--- |
| `src/common/theme.js` | Raven `.theme.css` parser, palette aliases and Discord Web mapping |
| `src/background/service-worker.js` | Builds the active theme's CSS, caches it, and sends it to Discord tabs |
| `src/content/content.js` | Keeps one `<style>` element in Discord's page in sync |
| `src/popup/` | Popup UI: theme list, custom CSS, on/off switch |
| `src/manifest.chrome.json`, `src/manifest.firefox.json` | Browser manifests |
| `src/icons/` | Icons drawn by `scripts/make-icons.mjs` |
| `scripts/build.mjs` | Packaging script for releases |
| `tests/theme.test.mjs` | Unit tests for the parser and mapping |

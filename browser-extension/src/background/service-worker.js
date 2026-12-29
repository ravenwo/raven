import { browserName, NOW_PLAYING_PORTS, sendNowPlaying } from "../common/nowplaying.js";
import { buildDiscordCss } from "../common/theme.js";

const api = globalThis.browser ?? globalThis.chrome;

let nowPlayingPort = null;
let nowPlayingRetry = 0;

async function forwardNowPlaying(report) {
  if (!report || typeof report.title !== "string" || !report.title.trim()) return;
  if (Date.now() < nowPlayingRetry) return;
  const message = {
    title: report.title.trim().slice(0, 200),
    artist: typeof report.artist === "string" ? report.artist.trim().slice(0, 200) : "",
    album: typeof report.album === "string" ? report.album.trim().slice(0, 200) : "",
    state: report.state === "Playing" ? "Playing" : "Paused",
    source: "Pandora",
    player: browserName(globalThis.navigator?.userAgent ?? ""),
  };
  const ports = nowPlayingPort
    ? [nowPlayingPort, ...NOW_PLAYING_PORTS.filter((port) => port !== nowPlayingPort)]
    : NOW_PLAYING_PORTS;
  const port = await sendNowPlaying(message, { ports });
  nowPlayingPort = port;
  if (!port) nowPlayingRetry = Date.now() + 5000;
}

const DISCORD_URLS = [
  "https://discord.com/*",
  "https://ptb.discord.com/*",
  "https://canary.discord.com/*",
];

const DEFAULTS = {
  enabled: true,
  themeId: "liquid-glass",
  customCss: "",
  customName: "Custom theme",
};

const BUILTIN_FILE = "themes/liquid-glass.theme.css";

async function readSettings() {
  const stored = await api.storage.local.get([...Object.keys(DEFAULTS), "catalog"]);
  return { catalog: null, ...stored, ...Object.fromEntries(Object.keys(DEFAULTS).map((key) => [key, stored[key] ?? DEFAULTS[key]])) };
}

async function sha256Hex(text) {
  const bytes = new TextEncoder().encode(text);
  const digest = await crypto.subtle.digest("SHA-256", bytes);
  return [...new Uint8Array(digest)].map((byte) => byte.toString(16).padStart(2, "0")).join("");
}

async function rawThemeCss(settings) {
  if (!settings.enabled) return null;
  if (settings.themeId === "liquid-glass") {
    const response = await fetch(api.runtime.getURL(BUILTIN_FILE));
    if (!response.ok) throw new Error("the Liquid Glass theme is missing from the extension");
    return response.text();
  }
  if (settings.themeId === "custom") {
    if (!settings.customCss.trim()) throw new Error("Paste a .theme.css file or choose one first");
    return settings.customCss;
  }
  if (settings.themeId.startsWith("catalog:")) {
    const id = settings.themeId.slice("catalog:".length);
    const entry = settings.catalog?.themes?.find((theme) => theme.id === id);
    if (!entry) throw new Error(`Theme "${id}" is not in the catalog`);
    const response = await fetch(entry.url);
    if (!response.ok) throw new Error(`Could not download ${entry.name || id} (${response.status})`);
    const text = await response.text();
    if (entry.sha256 && (await sha256Hex(text)) !== entry.sha256.toLowerCase()) {
      throw new Error(`${entry.name || id} failed its checksum`);
    }
    return text;
  }
  throw new Error(`Unknown theme "${settings.themeId}"`);
}

async function broadcast(css) {
  let tabs = [];
  try {
    tabs = await api.tabs.query({ url: DISCORD_URLS });
  } catch {
    return;
  }
  await Promise.all(
    tabs.map(async (tab) => {
      try {
        await api.tabs.sendMessage(tab.id, { type: "raven:apply", css });
      } catch {
      }
    }),
  );
}

async function recompute() {
  let settings;
  try {
    settings = await readSettings();
  } catch (err) {
    return { ok: false, error: String(err?.message ?? err), css: "" };
  }
  let css = "";
  let error = null;
  try {
    const raw = await rawThemeCss(settings);
    css = raw === null ? "" : buildDiscordCss(raw);
  } catch (err) {
    error = String(err?.message ?? err);
  }
  try {
    await api.storage.local.set({ activeCss: css, activeError: error, activeTheme: settings.themeId });
  } catch {
  }
  await broadcast(css);
  return { ok: error === null, error, css };
}

let queue = Promise.resolve();

function queueRecompute() {
  const next = queue.then(recompute, recompute);
  queue = next.catch(() => {});
  return next;
}

api.runtime.onInstalled.addListener(() => {
  queueRecompute();
});

api.runtime.onStartup.addListener(() => {
  queueRecompute();
});

api.storage.onChanged.addListener((changes, area) => {
  if (area !== "local") return;
  if (changes.enabled || changes.themeId || changes.customCss) queueRecompute();
});

api.runtime.onMessage.addListener((message, _sender, sendResponse) => {
  if (message?.type === "raven:refresh") {
    queueRecompute().then(sendResponse);
    return true;
  }
  if (message?.type === "raven:now-playing") {
    void forwardNowPlaying(message.report);
    return false;
  }
  if (message?.type === "raven:hello") {
    api.storage.local
      .get(["activeCss", "activeTheme", "themeId"])
      .then(async (state) => {
        if (typeof state.activeCss === "string" && state.activeTheme === state.themeId) {
          sendResponse({ css: state.activeCss });
          return;
        }
        const result = await queueRecompute();
        sendResponse({ css: result.css });
      })
      .catch(() => sendResponse({ css: "" }));
    return true;
  }
  return false;
});

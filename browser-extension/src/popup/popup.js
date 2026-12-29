// Raven Web popup: pick a theme, paste custom CSS, and turn the theme on/off.

import { LIQUID_GLASS_SWATCHES, THEME_CATALOG_URL } from "../common/theme.js";

const api = globalThis.browser ?? globalThis.chrome;

const CATALOG_MAX_AGE_MS = 6 * 60 * 60 * 1000;
const DEFAULTS = {
  enabled: true,
  themeId: "liquid-glass",
  customCss: "",
  customName: "Custom theme",
};

const BUILTIN = {
  id: "liquid-glass",
  name: "Liquid Glass",
  description: "Translucent glass surfaces in dark and light mode",
  author: "Raven",
  swatches: LIQUID_GLASS_SWATCHES,
};

const els = {
  enabled: document.getElementById("enabled"),
  status: document.getElementById("status"),
  list: document.getElementById("theme-list"),
  customPanel: document.getElementById("custom-panel"),
  customCss: document.getElementById("custom-css"),
  customFile: document.getElementById("custom-file"),
  customApply: document.getElementById("custom-apply"),
  error: document.getElementById("error"),
};

let state = { ...DEFAULTS, catalog: null };
let busy = false;

function swatchGrid(colors) {
  const grid = document.createElement("span");
  grid.className = "swatches";
  for (const color of colors.slice(0, 6)) {
    const chip = document.createElement("span");
    chip.style.background = color;
    grid.appendChild(chip);
  }
  return grid;
}

function catalogSwatches(theme) {
  const colors = theme.colors || {};
  const list = [colors.bg, colors.side, colors.card, colors.accent, colors.text, colors.muted].filter(Boolean);
  return list.length > 0 ? list : ["#2b2f3a", "#1f232c", "#353b49", "#5865f2", "#e6e9ef", "#9aa3b2"];
}

function themeEntries() {
  const entries = [{ ...BUILTIN, themeId: "liquid-glass" }];
  for (const theme of state.catalog?.themes ?? []) {
    entries.push({
      id: `catalog:${theme.id}`,
      themeId: `catalog:${theme.id}`,
      name: theme.name || theme.id,
      author: theme.author || "Unknown",
      description: theme.description || "",
      swatches: catalogSwatches(theme),
    });
  }
  entries.push({
    id: "custom",
    themeId: "custom",
    name: state.customName || "Custom theme",
    author: "You",
    description: "Paste or choose a .theme.css file",
    swatches: ["#1b2030", "#121722", "#2c3550", "#7c9cff", "#eef2ff", "#9aa6c4"],
  });
  return entries;
}

function render() {
  els.enabled.checked = Boolean(state.enabled);
  els.list.replaceChildren();
  for (const entry of themeEntries()) {
    const item = document.createElement("li");
    const button = document.createElement("button");
    button.type = "button";
    button.className = "theme-option";
    button.dataset.themeId = entry.themeId;
    button.setAttribute("aria-pressed", String(state.themeId === entry.themeId));
    button.title = entry.description;

    const text = document.createElement("span");
    text.className = "theme-text";
    const name = document.createElement("strong");
    name.textContent = entry.name;
    const author = document.createElement("small");
    author.textContent = entry.author;
    text.append(name, author);

    const check = document.createElement("span");
    check.className = "check";
    check.textContent = "\u2713";

    button.append(swatchGrid(entry.swatches), text, check);
    button.addEventListener("click", () => {
      if (entry.themeId === "custom") {
        els.customPanel.hidden = false;
        selectTheme("custom");
        return;
      }
      els.customPanel.hidden = true;
      selectTheme(entry.themeId);
    });
    item.appendChild(button);
    els.list.appendChild(item);
  }
  els.customPanel.hidden = state.themeId !== "custom";
  if (document.activeElement !== els.customCss) els.customCss.value = state.customCss || "";
}

function renderStatus(result) {
  const error = result ? result.error : null;
  const on = Boolean(state.enabled && !error);
  els.status.textContent = error ? "Error" : on ? "On" : "Off";
  els.status.classList.toggle("on", on);
  els.status.classList.toggle("error", Boolean(error));
  els.error.hidden = !error;
  els.error.textContent = error || "";
}

async function refresh() {
  if (busy) return;
  busy = true;
  try {
    const result = await api.runtime.sendMessage({ type: "raven:refresh" });
    renderStatus(result || { ok: false, error: "The background worker did not answer" });
  } catch (err) {
    renderStatus({ ok: false, error: String(err?.message ?? err) });
  } finally {
    busy = false;
  }
}

async function selectTheme(themeId) {
  state.themeId = themeId;
  await api.storage.local.set({ themeId });
  render();
  await refresh();
}

async function saveEnabled() {
  state.enabled = els.enabled.checked;
  await api.storage.local.set({ enabled: state.enabled });
  await refresh();
}

async function saveCustom() {
  const css = els.customCss.value;
  const nameMatch = /@name\s+([^\r\n*]+)/.exec(css);
  state.customName = nameMatch ? nameMatch[1].trim() : "Custom theme";
  state.customCss = css;
  state.themeId = "custom";
  await api.storage.local.set({ themeId: "custom", customCss: css, customName: state.customName });
  render();
  await refresh();
}

async function loadCatalog() {
  const fresh = state.catalog && Date.now() - (state.catalog.fetchedAt || 0) < CATALOG_MAX_AGE_MS;
  if (fresh) return;
  try {
    const response = await fetch(THEME_CATALOG_URL, { cache: "no-cache" });
    if (!response.ok) return;
    const index = await response.json();
    if (!index || index.schema !== 1 || !Array.isArray(index.themes)) return;
    const themes = index.themes
      .filter((theme) => theme && typeof theme.id === "string" && typeof theme.url === "string")
      .filter((theme) => theme.url.startsWith("https://raw.githubusercontent.com/ravenwo/themes/"))
      .map((theme) => ({
        id: theme.id,
        name: String(theme.name || theme.id),
        description: String(theme.description || ""),
        author: String(theme.author || "Raven"),
        version: String(theme.version || ""),
        file: String(theme.file || ""),
        url: theme.url,
        sha256: String(theme.sha256 || ""),
        colors: theme.colors && typeof theme.colors === "object" ? theme.colors : {},
      }));
    state.catalog = { fetchedAt: Date.now(), themes };
    await api.storage.local.set({ catalog: state.catalog });
    render();
  } catch {
    // Offline: the built-in theme and any cached catalog still work.
  }
}

async function init() {
  const stored = await api.storage.local.get([...Object.keys(DEFAULTS), "catalog", "activeError", "activeTheme"]);
  state = {
    enabled: stored.enabled ?? DEFAULTS.enabled,
    themeId: stored.themeId ?? DEFAULTS.themeId,
    customCss: stored.customCss ?? DEFAULTS.customCss,
    customName: stored.customName ?? DEFAULTS.customName,
    catalog: stored.catalog ?? null,
  };
  render();
  renderStatus(stored.activeTheme === state.themeId ? { error: stored.activeError || null } : null);

  els.enabled.addEventListener("change", saveEnabled);
  els.customApply.addEventListener("click", saveCustom);
  els.customFile.addEventListener("change", async () => {
    const file = els.customFile.files?.[0];
    if (!file) return;
    els.customCss.value = await file.text();
    els.customFile.value = "";
    await saveCustom();
  });
  els.customCss.addEventListener("change", () => {
    if (state.themeId === "custom") saveCustom();
  });

  await loadCatalog();
  if (stored.activeTheme !== state.themeId || stored.activeError) await refresh();
}

init().catch((err) => renderStatus({ ok: false, error: String(err?.message ?? err) }));

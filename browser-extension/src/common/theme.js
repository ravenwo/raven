// Theme parsing and Discord Web mapping for Raven Web.
//
// Pure functions with no extension APIs, so Node tests and the popup use the
// same code. The parser reads the global blocks of a Raven `.theme.css`
// (`:root`, `.theme-dark`, `.theme-light`, `@media (prefers-color-scheme)`),
// resolves `var()` references, expands Raven's palette aliases into Discord
// tokens like the Rust `raven-themes` crate does, and writes them as CSS
// custom properties that Discord's web client reads.

export const THEME_CATALOG_URL =
  "https://raw.githubusercontent.com/ravenwo/themes/main/index.json";
export const LIQUID_GLASS_URL =
  "https://raw.githubusercontent.com/ravenwo/raven/main/themes/liquid-glass.theme.css";

/** Where a theme's element rules go: Phoenix element IDs, not Discord Web's DOM. */
const GLOBAL_TOKENS = new Set([
  ":root",
  "html",
  "body",
  "*",
  "#app-mount",
  ".theme-dark",
  ".theme-light",
  ".theme-darker",
  ".theme-midnight",
  ".visual-refresh",
  ".app-focused",
]);
const DARK_CLASSES = new Set([".theme-dark", ".theme-darker", ".theme-midnight"]);

const ALIAS_ONLY = new Set([
  "--bg-1",
  "--bg-2",
  "--bg-3",
  "--bg-4",
  "--bg-tertiary",
  "--bg-secondary",
  "--bg-primary",
  "--bg-elevated",
  "--accent-color",
  "--accent",
  "--accent-1",
  "--accent-2",
  "--ui-border-color",
  "--text-1",
  "--text-2",
  "--text-3",
  "--text-4",
]);

const NAMED_COLORS = new Map([
  ["transparent", [0, 0, 0, 0]],
  ["white", [255, 255, 255, 1]],
  ["black", [0, 0, 0, 1]],
  ["red", [255, 0, 0, 1]],
  ["green", [0, 128, 0, 1]],
  ["blue", [0, 0, 255, 1]],
  ["yellow", [255, 255, 0, 1]],
  ["orange", [255, 165, 0, 1]],
  ["purple", [128, 0, 128, 1]],
  ["pink", [255, 192, 203, 1]],
  ["gray", [128, 128, 128, 1]],
  ["grey", [128, 128, 128, 1]],
  ["silver", [192, 192, 192, 1]],
]);

// ---------------------------------------------------------------------------
// Colors: [r, g, b, a] with r/g/b in 0..255 and a in 0..1.

function hslToRgb(h, s, l) {
  const hue = ((h % 360) + 360) % 360;
  const c = (1 - Math.abs(2 * l - 1)) * s;
  const x = c * (1 - Math.abs(((hue / 60) % 2) - 1));
  const m = l - c / 2;
  let r = 0;
  let g = 0;
  let b = 0;
  if (hue < 60) [r, g, b] = [c, x, 0];
  else if (hue < 120) [r, g, b] = [x, c, 0];
  else if (hue < 180) [r, g, b] = [0, c, x];
  else if (hue < 240) [r, g, b] = [0, x, c];
  else if (hue < 300) [r, g, b] = [x, 0, c];
  else [r, g, b] = [c, 0, x];
  return [(r + m) * 255, (g + m) * 255, (b + m) * 255];
}

function rgbToHsl([r, g, b]) {
  const rn = r / 255;
  const gn = g / 255;
  const bn = b / 255;
  const max = Math.max(rn, gn, bn);
  const min = Math.min(rn, gn, bn);
  const l = (max + min) / 2;
  const d = max - min;
  if (d === 0) return [0, 0, l];
  const s = d / (1 - Math.abs(2 * l - 1));
  let h;
  if (max === rn) h = ((gn - bn) / d) % 6;
  else if (max === gn) h = (bn - rn) / d + 2;
  else h = (rn - gn) / d + 4;
  return [((h * 60) % 360 + 360) % 360, s, l];
}

function parseChannel(text) {
  const part = text.trim();
  if (part.endsWith("%")) {
    const value = Number.parseFloat(part);
    return Number.isFinite(value) ? (value / 100) * 255 : null;
  }
  const value = Number.parseFloat(part);
  return Number.isFinite(value) ? value : null;
}

function parseAlpha(text) {
  if (text === undefined) return 1;
  const part = text.trim();
  const value = Number.parseFloat(part);
  if (!Number.isFinite(value)) return null;
  const alpha = part.endsWith("%") ? value / 100 : value;
  return Math.min(1, Math.max(0, alpha));
}

/** Parses a CSS color into `[r, g, b, a]`, or null when it is not one. */
export function parseColor(text) {
  if (typeof text !== "string") return null;
  const value = text.trim().toLowerCase();
  if (!value) return null;
  if (NAMED_COLORS.has(value)) return [...NAMED_COLORS.get(value)];
  if (value.startsWith("#")) {
    const hex = value.slice(1);
    if (!/^[0-9a-f]+$/.test(hex)) return null;
    if (hex.length === 3 || hex.length === 4) {
      const r = Number.parseInt(hex[0] + hex[0], 16);
      const g = Number.parseInt(hex[1] + hex[1], 16);
      const b = Number.parseInt(hex[2] + hex[2], 16);
      const a = hex.length === 4 ? Number.parseInt(hex[3] + hex[3], 16) / 255 : 1;
      return [r, g, b, a];
    }
    if (hex.length === 6 || hex.length === 8) {
      const r = Number.parseInt(hex.slice(0, 2), 16);
      const g = Number.parseInt(hex.slice(2, 4), 16);
      const b = Number.parseInt(hex.slice(4, 6), 16);
      const a = hex.length === 8 ? Number.parseInt(hex.slice(6, 8), 16) / 255 : 1;
      return [r, g, b, a];
    }
    return null;
  }
  const fn = /^(rgba?|hsla?)\(([^()]*)\)$/.exec(value);
  if (!fn) return null;
  const name = fn[1];
  let body = fn[2].trim();
  let alphaText;
  if (body.includes("/")) {
    const parts = body.split("/");
    if (parts.length !== 2) return null;
    body = parts[0].trim();
    alphaText = parts[1].trim();
  }
  const parts = body.includes(",") ? body.split(",").map((p) => p.trim()) : body.split(/\s+/);
  if (parts.length < 3) return null;
  if (alphaText === undefined && parts.length > 3) alphaText = parts[3];
  const alpha = parseAlpha(alphaText);
  if (alpha === null) return null;
  if (name.startsWith("rgb")) {
    const [r, g, b] = [parseChannel(parts[0]), parseChannel(parts[1]), parseChannel(parts[2])];
    if (r === null || g === null || b === null) return null;
    return [Math.min(255, Math.max(0, r)), Math.min(255, Math.max(0, g)), Math.min(255, Math.max(0, b)), alpha];
  }
  const h = Number.parseFloat(parts[0]);
  const s = Number.parseFloat(parts[1]) / 100;
  const l = Number.parseFloat(parts[2]) / 100;
  if (!Number.isFinite(h) || !Number.isFinite(s) || !Number.isFinite(l)) return null;
  const [r, g, b] = hslToRgb(h, Math.min(1, Math.max(0, s)), Math.min(1, Math.max(0, l)));
  return [r, g, b, alpha];
}

function hex2(value) {
  return Math.round(Math.min(255, Math.max(0, value)))
    .toString(16)
    .padStart(2, "0");
}

/** Writes `[r, g, b, a]` as `#rrggbb`, or `rgba(...)` when translucent. */
export function formatColor(color) {
  if (color[3] >= 0.999) return `#${hex2(color[0])}${hex2(color[1])}${hex2(color[2])}`;
  const round = (v) => Math.round(Math.min(1, Math.max(0, v)) * 100) / 100;
  return `rgba(${Math.round(color[0])}, ${Math.round(color[1])}, ${Math.round(color[2])}, ${round(color[3])})`;
}

function lightness(color) {
  return rgbToHsl(color)[2];
}

function shiftLightness(color, delta) {
  const [h, s, l] = rgbToHsl(color);
  const [r, g, b] = hslToRgb(h, s, Math.min(1, Math.max(0, l + delta)));
  return [r, g, b, color[3]];
}

function mixColors(a, b, weight) {
  return [
    a[0] + (b[0] - a[0]) * weight,
    a[1] + (b[1] - a[1]) * weight,
    a[2] + (b[2] - a[2]) * weight,
    a[3] + (b[3] - a[3]) * weight,
  ];
}

function withAlpha(color, alpha) {
  return [color[0], color[1], color[2], Math.min(1, Math.max(0, alpha))];
}

/** Black or white, whichever reads better on `color`. */
function readableForeground(color) {
  const channel = (v) => {
    const n = v / 255;
    return n <= 0.03928 ? n / 12.92 : ((n + 0.055) / 1.055) ** 2.4;
  };
  const luminance = 0.2126 * channel(color[0]) + 0.7152 * channel(color[1]) + 0.0722 * channel(color[2]);
  return luminance > 0.45 ? [0, 0, 0, 1] : [255, 255, 255, 1];
}

// ---------------------------------------------------------------------------
// Reading a Raven `.theme.css`.

function readMeta(comment, meta) {
  for (const rawLine of comment.split(/\r?\n/)) {
    const line = rawLine.trim().replace(/^\*+/, "").trim();
    if (!line.startsWith("@")) continue;
    const match = /^@(\S+)\s+([\s\S]*)$/.exec(line);
    if (!match) continue;
    const tag = match[1].toLowerCase();
    const value = match[2].trim();
    if (!value) continue;
    if (tag === "name" && !meta.name) meta.name = value;
    else if (tag === "description" && !meta.description) meta.description = value;
    else if (tag === "author" && !meta.author) meta.author = value;
    else if (tag === "version" && !meta.version) meta.version = value;
    else if ((tag === "source" || tag === "website") && !meta.source) meta.source = value;
    else if (tag === "mode" && meta.mode === null) {
      const mode = value.toLowerCase();
      if (mode === "dark" || mode === "light") meta.mode = mode;
    }
  }
}

function readQuoted(text, at) {
  const quote = text[at];
  let i = at + 1;
  while (i < text.length) {
    if (text[i] === "\\") i += 2;
    else if (text[i] === quote) return i + 1;
    else i += 1;
  }
  return text.length;
}

/** Reads a CSS string into top-level `{ prelude, body }` blocks. */
function scanBlocks(text) {
  const blocks = [];
  let i = 0;
  while (i < text.length) {
    while (i < text.length && /[\s;}]/.test(text[i])) i += 1;
    if (i >= text.length) break;
    const start = i;
    while (i < text.length) {
      const c = text[i];
      if (c === '"' || c === "'") {
        i = readQuoted(text, i);
        continue;
      }
      if (c === "/" && text[i + 1] === "*") {
        const end = text.indexOf("*/", i + 2);
        i = end < 0 ? text.length : end + 2;
        continue;
      }
      if (c === "{" || c === ";" || c === "}") break;
      i += 1;
    }
    const prelude = text.slice(start, i).trim();
    if (i >= text.length) break;
    if (text[i] === ";") {
      i += 1;
      continue;
    }
    if (text[i] === "}") {
      i += 1;
      continue;
    }
    const bodyStart = i + 1;
    let depth = 1;
    i += 1;
    while (i < text.length && depth > 0) {
      const c = text[i];
      if (c === '"' || c === "'") {
        i = readQuoted(text, i);
        continue;
      }
      if (c === "/" && text[i + 1] === "*") {
        const end = text.indexOf("*/", i + 2);
        i = end < 0 ? text.length : end + 2;
        continue;
      }
      if (c === "{") depth += 1;
      else if (c === "}") depth -= 1;
      i += 1;
    }
    blocks.push({ prelude, body: text.slice(bodyStart, Math.max(bodyStart, i - 1)) });
  }
  return blocks;
}

function stripImportant(value) {
  return value.replace(/\s*!\s*important\s*$/i, "").trim();
}

function readDeclarations(body) {
  const found = new Map();
  let start = 0;
  let depth = 0;
  const flush = (end) => {
    const decl = body.slice(start, end).trim();
    start = end + 1;
    if (!decl) return;
    const colon = decl.indexOf(":");
    if (colon <= 0) return;
    const name = decl.slice(0, colon).trim().toLowerCase();
    const value = stripImportant(decl.slice(colon + 1));
    if (!name.startsWith("--") || /[\s{}()]/.test(name)) return;
    if (value) found.set(name, value);
  };
  for (let i = 0; i < body.length; i += 1) {
    const c = body[i];
    if (c === '"' || c === "'") {
      i = readQuoted(body, i) - 1;
      continue;
    }
    if (c === "(") depth += 1;
    else if (c === ")") depth = Math.max(0, depth - 1);
    else if (c === ";" && depth === 0) flush(i);
  }
  flush(body.length);
  return found;
}

/** Which variables a global selector writes: "root", "dark", "light", or null. */
function selectorScope(selector) {
  const trimmed = selector.trim().toLowerCase();
  if (!trimmed) return null;
  let dark = false;
  let light = false;
  let any = false;
  for (const part of trimmed.split(/\s+/)) {
    if (part === ">" || part === "+" || part === "~") return null;
    let start = 0;
    for (let i = 1; i < part.length; i += 1) {
      if (part[i] === "." || part[i] === "#" || part[i] === ":") {
        const token = part.slice(start, i);
        if (!GLOBAL_TOKENS.has(token)) return null;
        if (DARK_CLASSES.has(token)) dark = true;
        if (token === ".theme-light") light = true;
        start = i;
      }
    }
    const last = part.slice(start);
    if (!GLOBAL_TOKENS.has(last)) return null;
    if (DARK_CLASSES.has(last)) dark = true;
    if (last === ".theme-light") light = true;
    any = true;
  }
  if (!any) return null;
  if (dark && !light) return "dark";
  if (light && !dark) return "light";
  return "root";
}

function mediaScheme(prelude) {
  const compact = prelude.toLowerCase().replace(/\s+/g, "");
  if (compact.includes("and")) return null;
  if (compact === "@media(prefers-color-scheme:dark)") return "dark";
  if (compact === "@media(prefers-color-scheme:light)") return "light";
  return null;
}

/** Parses the header tags and global variable blocks of a Raven theme. */
export function parseThemeCss(css) {
  if (typeof css !== "string") throw new Error("the theme is not text");
  const meta = { name: "", description: "", author: "", version: "", source: "", mode: null };
  const clean = css.replace(/\/\*([\s\S]*?)\*\//g, (_whole, comment) => {
    readMeta(comment, meta);
    return " ";
  });
  const scopes = { root: new Map(), dark: new Map(), light: new Map() };
  const add = (blocks, forced) => {
    for (const { prelude, body } of blocks) {
      const lower = prelude.toLowerCase();
      if (lower.startsWith("@media")) {
        const scheme = mediaScheme(lower);
        if (scheme) add(scanBlocks(body), scheme);
        continue;
      }
      if (lower.startsWith("@")) continue;
      const targets = new Set();
      for (const selector of prelude.split(",")) {
        const scope = selectorScope(selector);
        if (scope === null) {
          targets.clear();
          break;
        }
        targets.add(forced ?? scope);
      }
      if (targets.size === 0) continue;
      const declarations = readDeclarations(body);
      for (const target of targets) {
        for (const [name, value] of declarations) scopes[target].set(name, value);
      }
    }
  };
  add(scanBlocks(clean), null);
  return { meta, ...scopes };
}

// ---------------------------------------------------------------------------
// Resolving variables and expanding Raven's palette aliases.

function substituteVars(text, lookup) {
  let out = "";
  let i = 0;
  while (i < text.length) {
    const at = text.indexOf("var(", i);
    if (at < 0) {
      out += text.slice(i);
      break;
    }
    out += text.slice(i, at);
    let depth = 1;
    let j = at + 4;
    while (j < text.length && depth > 0) {
      const c = text[j];
      if (c === '"' || c === "'") {
        j = readQuoted(text, j);
        continue;
      }
      if (c === "(") depth += 1;
      else if (c === ")") depth -= 1;
      if (depth === 0) break;
      j += 1;
    }
    if (depth !== 0) {
      out += text.slice(at);
      break;
    }
    const inner = text.slice(at + 4, j);
    i = j + 1;
    let split = -1;
    let parens = 0;
    for (let k = 0; k < inner.length; k += 1) {
      const c = inner[k];
      if (c === '"' || c === "'") {
        k = readQuoted(inner, k) - 1;
        continue;
      }
      if (c === "(") parens += 1;
      else if (c === ")") parens -= 1;
      else if (c === "," && parens === 0) {
        split = k;
        break;
      }
    }
    const name = (split < 0 ? inner : inner.slice(0, split)).trim().toLowerCase();
    const fallback = split < 0 ? undefined : substituteVars(inner.slice(split + 1).trim(), lookup);
    const value = lookup(name, fallback);
    out += value === undefined ? "" : value;
  }
  return out;
}

/** Resolves every `var()` reference in `vars` (a Map of name -> value). */
export function resolveVars(vars) {
  const cache = new Map();
  const resolve = (name, seen) => {
    if (cache.has(name)) return cache.get(name);
    if (seen.has(name)) return undefined;
    const raw = vars.get(name);
    if (raw === undefined) return undefined;
    seen.add(name);
    const value = substituteVars(raw, (ref, fallback) => resolve(ref, seen) ?? fallback);
    seen.delete(name);
    cache.set(name, value);
    return value;
  };
  const resolved = new Map();
  for (const name of vars.keys()) {
    const value = resolve(name, new Set());
    if (value !== undefined) resolved.set(name, value);
  }
  return resolved;
}

function pickColor(vars, names) {
  for (const name of names) {
    const color = parseColor(vars.get(name));
    if (color) return color;
  }
  return undefined;
}

function buildTokenMap(vars, mode) {
  const tokens = new Map();
  const put = (name, color) => tokens.set(name, color);
  const step = mode === "dark" ? 1 : -1;

  // Surfaces.
  const tertiary = pickColor(vars, ["--bg-tertiary", "--background-tertiary", "--bg-base-tertiary", "--bg-1"]);
  const secondary = pickColor(vars, ["--bg-secondary", "--background-secondary", "--bg-base-secondary", "--bg-2"]);
  const primary = pickColor(vars, ["--bg-primary", "--background-primary", "--bg-base-primary", "--bg-3"]);
  const elevated = pickColor(vars, ["--bg-elevated", "--background-floating", "--background-modifier-hover", "--bg-4"]);
  const base = primary ?? secondary ?? tertiary ?? elevated;
  if (base) {
    const p = primary ?? base;
    const s = secondary ?? shiftLightness(p, -0.03);
    const t = tertiary ?? shiftLightness(s, -0.03);
    const e = elevated ?? shiftLightness(p, 0.05 * step);
    const highest = shiftLightness(e, 0.04 * step);
    const hover = shiftLightness(p, 0.04 * step);
    const active = shiftLightness(p, 0.07 * step);
    const subtle = mixColors(p, e, 0.55);
    for (const [name, color] of [
      ["background-base-lowest", t],
      ["bg-base-tertiary", t],
      ["background-tertiary", t],
      ["background-base-lower", s],
      ["bg-base-secondary", s],
      ["background-secondary", s],
      ["background-secondary-alt", mixColors(t, s, 0.5)],
      ["background-base-low", p],
      ["bg-base-primary", p],
      ["background-primary", p],
      ["chat-background-default", p],
      ["home-background", p],
      ["background-surface-high", e],
      ["background-surface-higher", highest],
      ["background-surface-highest", shiftLightness(highest, 0.03 * step)],
      ["background-floating", e],
      ["bg-surface-overlay", e],
      ["bg-surface-raised", e],
      ["card-background-default", s],
      ["card-primary-bg", s],
      ["card-secondary-bg", t],
      ["modal-background", p],
      ["modal-footer-background", s],
      ["input-background-default", mixColors(t, s, 0.5)],
      ["background-mod-subtle", withAlpha(subtle, 128 / 255)],
      ["background-mod-normal", withAlpha(hover, 170 / 255)],
      ["background-mod-strong", withAlpha(active, 200 / 255)],
      ["background-modifier-hover", withAlpha(hover, 128 / 255)],
      ["background-modifier-active", withAlpha(active, 165 / 255)],
      ["background-modifier-selected", withAlpha(active, 180 / 255)],
    ]) {
      put(name, color);
    }
    const chatInput = pickColor(vars, ["--channeltextarea-background"]) ?? mixColors(p, e, 0.65);
    put("chat-input-container-background", chatInput);
    put("channeltextarea-background", chatInput);
  }

  // Accent.
  const accent = pickColor(vars, ["--accent-color", "--accent", "--brand-experiment", "--brand-500", "--accent-1", "--accent-2"]);
  if (accent) {
    const dir = lightness(accent) > 0.55 ? -1 : 1;
    const hover = shiftLightness(accent, 0.06 * dir);
    const active = shiftLightness(accent, 0.11 * dir);
    const onAccent = readableForeground(accent);
    for (const [name, color] of [
      ["background-brand", accent],
      ["brand-500", accent],
      ["brand-560", hover],
      ["brand-600", active],
      ["button-filled-brand-background", accent],
      ["button-filled-brand-background-hover", hover],
      ["button-filled-brand-background-active", active],
      ["button-filled-brand-text", onAccent],
      ["control-primary-background-default", accent],
      ["control-primary-background-hover", hover],
      ["control-primary-background-active", active],
      ["control-primary-text-default", onAccent],
      ["text-brand", accent],
      ["icon-brand", accent],
      ["text-link", accent],
      ["mention-foreground", accent],
      ["mention-background", withAlpha(accent, 52 / 255)],
      ["focus-primary", accent],
    ]) {
      put(name, color);
    }
  }

  // Text and borders.
  const normal = pickColor(vars, ["--text-normal", "--text-primary", "--text-1", "--text-2"]);
  if (normal) {
    const strong = shiftLightness(normal, mode === "dark" ? 0.06 : -0.06);
    for (const [name, color] of [
      ["text-default", normal],
      ["text-normal", normal],
      ["text-strong", strong],
      ["header-primary", strong],
      ["interactive-text-default", normal],
      ["interactive-text-active", strong],
      ["icon-default", normal],
      ["icon-strong", strong],
    ]) {
      put(name, color);
    }
    if (mode === "light" || lightness(normal) < 0.5) {
      for (const [name, color] of [
        ["control-secondary-text-default", normal],
        ["control-secondary-text-hover", strong],
        ["control-secondary-text-active", strong],
        ["control-secondary-icon-default", normal],
        ["control-secondary-icon-hover", strong],
        ["control-secondary-icon-active", strong],
        ["button-outline-primary-text", normal],
        ["control-icon-only-icon-hover", strong],
        ["control-icon-only-icon-active", strong],
        ["interactive-text-hover", strong],
        ["interactive-icon-hover", strong],
        ["interactive-icon-active", strong],
      ]) {
        put(name, color);
      }
    }
  }
  const muted = pickColor(vars, ["--text-muted", "--text-secondary", "--text-3", "--text-4"]);
  if (muted) {
    const subtle = shiftLightness(muted, mode === "dark" ? -0.05 : 0.05);
    for (const [name, color] of [
      ["text-muted", muted],
      ["text-subtle", subtle],
      ["header-secondary", muted],
      ["channels-default", muted],
      ["interactive-text-muted", muted],
      ["icon-muted", muted],
      ["icon-subtle", subtle],
      ["input-placeholder-text-default", muted],
    ]) {
      put(name, color);
    }
  }
  const border = pickColor(vars, ["--ui-border-color", "--background-modifier-accent", "--border-subtle"]);
  if (border) {
    const strong = shiftLightness(border, mode === "dark" ? 0.08 : -0.08);
    for (const [name, color] of [
      ["border-subtle", border],
      ["border-normal", border],
      ["border-faint", withAlpha(border, border[3] / 2)],
      ["border-strong", strong],
      ["app-border-frame", border],
      ["background-modifier-accent", border],
      ["input-border-default", border],
    ]) {
      put(name, color);
    }
  }

  // Explicit color tokens win over the aliases, as in raven-themes.
  for (const [name, value] of vars) {
    if (name === "--radius-scale" || ALIAS_ONLY.has(name)) continue;
    const color = parseColor(value);
    if (color) put(name.slice(2), color);
  }
  return tokens;
}

/** Resolves a parsed theme for Discord's `dark` or `light` base mode. */
export function resolvePalette(theme, baseMode) {
  const mode = theme.meta.mode ?? baseMode;
  const vars = new Map(theme.root);
  for (const [name, value] of mode === "light" ? theme.light : theme.dark) vars.set(name, value);
  const resolved = resolveVars(vars);
  return { mode, tokens: buildTokenMap(resolved, mode), vars: resolved };
}

/** Discord Web variables that predate or differ from Raven's token names. */
function webExtras(tokens) {
  const pick = (...names) => {
    for (const name of names) if (tokens.has(name)) return tokens.get(name);
    return undefined;
  };
  return [
    ["--brand-experiment", pick("brand-500")],
    ["--interactive-normal", pick("icon-default", "text-normal")],
    ["--interactive-hover", pick("interactive-text-hover", "text-strong", "text-normal")],
    ["--interactive-active", pick("text-strong", "text-normal")],
    ["--interactive-muted", pick("text-muted")],
    ["--background-accent", pick("background-mod-normal")],
    ["--background-mentioned", pick("mention-background")],
    ["--background-mentioned-hover", pick("mention-background")],
    ["--background-message-hover", pick("background-modifier-hover")],
    ["--background-message-highlight", pick("background-mod-subtle")],
    ["--text-warning", pick("text-warning")],
  ].filter(([, color]) => color !== undefined);
}

function block(selector, tokens) {
  const lines = [`${selector} {`];
  const entries = new Map(tokens);
  for (const [name, color] of webExtras(tokens)) entries.set(name, color);
  for (const name of [...entries.keys()].sort()) {
    lines.push(`  --${name.replace(/^--/, "")}: ${formatColor(entries.get(name))};`);
  }
  lines.push("}");
  return lines.join("\n");
}

/**
 * Turns a Raven `.theme.css` into CSS for Discord Web. Throws when the
 * stylesheet sets no color variables.
 */
export function buildDiscordCss(css) {
  const theme = parseThemeCss(css);
  const dark = resolvePalette(theme, "dark");
  const light = resolvePalette(theme, "light");
  if (dark.tokens.size === 0 && light.tokens.size === 0) {
    throw new Error("the stylesheet sets no Raven theme colors");
  }
  const label = (theme.meta.name || "Custom theme").replace(/\*\//g, "");
  return [
    `/* Raven Web: ${label} */`,
    block(":root,\nhtml.theme-dark", dark.tokens),
    block("html.theme-light", light.tokens),
    "",
  ].join("\n");
}

/** The built-in Liquid Glass swatches, for the popup list. */
export const LIQUID_GLASS_SWATCHES = ["#081222", "#0c1a30", "#16294a", "#0a84ff", "#f2f7ff", "#9db2d2"];

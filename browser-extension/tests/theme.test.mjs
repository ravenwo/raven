import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

import {
  buildDiscordCss,
  formatColor,
  parseColor,
  parseThemeCss,
  resolvePalette,
  resolveVars,
} from "../src/common/theme.js";

const here = dirname(fileURLToPath(import.meta.url));
const root = resolve(here, "..");
const repo = resolve(root, "..");
const LIQUID_GLASS = readFileSync(join(repo, "themes", "liquid-glass.theme.css"), "utf8");

test("parses the header and global blocks of Liquid Glass", () => {
  const theme = parseThemeCss(LIQUID_GLASS);
  assert.equal(theme.meta.name, "Liquid Glass");
  assert.equal(theme.meta.author, "Raven");
  assert.equal(theme.meta.version, "1.0.0");
  assert.equal(theme.meta.mode, null);
  assert.equal(theme.root.get("--bg-primary"), "#081222");
  assert.equal(theme.root.get("--accent"), "#0a84ff");
  assert.equal(theme.light.get("--bg-primary"), "#e9f1ff");
  assert.equal(theme.light.get("--accent"), "#007aff");
  // Element rules are not variables.
  assert.equal(theme.root.has("background"), false);
  assert.equal(theme.light.has("border-radius"), false);
});

test("resolves Liquid Glass for dark and light mode", () => {
  const theme = parseThemeCss(LIQUID_GLASS);
  const dark = resolvePalette(theme, "dark");
  const light = resolvePalette(theme, "light");
  assert.equal(dark.mode, "dark");
  assert.equal(light.mode, "light");
  assert.equal(formatColor(dark.tokens.get("background-primary")), "#081222");
  assert.equal(formatColor(light.tokens.get("background-primary")), "#e9f1ff");
  assert.equal(formatColor(dark.tokens.get("brand-500")), "#0a84ff");
  assert.equal(formatColor(light.tokens.get("brand-500")), "#007aff");
  // Surfaces are translucent glass; the lowest background stays opaque.
  const floating = dark.tokens.get("background-floating");
  assert.ok(floating[3] > 0.7 && floating[3] < 1, `floating alpha ${floating[3]}`);
  assert.equal(dark.tokens.get("background-base-lowest")[3], 1);
  assert.ok(light.tokens.get("background-floating")[3] > 0.85 && light.tokens.get("background-floating")[3] < 1);
  assert.equal(dark.tokens.get("background-modifier-selected")[3] > 0.2, true);
});

test("builds Discord Web CSS for both modes", () => {
  const css = buildDiscordCss(LIQUID_GLASS);
  assert.match(css, /^\/\* Raven Web: Liquid Glass \*\//);
  assert.match(css, /:root,\nhtml\.theme-dark \{/);
  assert.match(css, /html\.theme-light \{/);
  const darkBlock = css.slice(css.indexOf(":root,"), css.indexOf("html.theme-light"));
  const lightBlock = css.slice(css.indexOf("html.theme-light"));
  assert.match(darkBlock, /--background-primary: #081222;/);
  assert.match(darkBlock, /--text-normal: #f2f7ff;/);
  assert.match(darkBlock, /--brand-500: #0a84ff;/);
  assert.match(darkBlock, /--brand-experiment: #0a84ff;/);
  assert.match(darkBlock, /--background-floating: rgba\(22, 41, 74, 0\.85\);/);
  assert.match(lightBlock, /--background-primary: #e9f1ff;/);
  assert.match(lightBlock, /--text-normal: #0a1424;/);
  assert.match(lightBlock, /--brand-500: #007aff;/);
});

test("resolves var() references, fallbacks and cold variables", () => {
  const resolved = resolveVars(
    new Map([
      ["--base", "#102030"],
      ["--alias", "var(--missing, var(--base))"],
      ["--top", "var(--alias)"],
      ["--cycle-a", "var(--cycle-b)"],
      ["--cycle-b", "var(--cycle-a)"],
    ]),
  );
  assert.equal(resolved.get("--alias"), "#102030");
  assert.equal(resolved.get("--top"), "#102030");
  assert.equal(resolved.get("--cycle-a"), "");
});

test("derives missing surfaces and honours @mode", () => {
  const theme = parseThemeCss("/** @name Plain\n * @mode dark */\n:root { --bg-primary: #202020; --text-normal: #f5f5f5; }");
  assert.equal(theme.meta.mode, "dark");
  for (const base of ["dark", "light"]) {
    const palette = resolvePalette(theme, base);
    assert.equal(palette.mode, "dark");
    assert.equal(formatColor(palette.tokens.get("background-primary")), "#202020");
    assert.ok(palette.tokens.has("background-secondary"));
    assert.ok(palette.tokens.has("text-strong"));
    assert.ok(palette.tokens.get("background-secondary")[0] < 0x20);
  }
  const css = buildDiscordCss(":root { --bg-primary: #202020; }");
  assert.match(css, /html\.theme-dark \{[\s\S]*--background-primary: #202020;/);
});

test("reads .theme-light blocks, media queries and explicit tokens", () => {
  const css = `
    :root { --bg-primary: #111111; --accent: #ff0000; }
    .theme-light { --bg-primary: #eeeeee; }
    @media (prefers-color-scheme: dark) { :root { --text-normal: #dddddd; } }
    #sidebar-nav { background: red; }
    .sidebar { --bg-primary: #999999; }
  `;
  const theme = parseThemeCss(css);
  assert.equal(theme.root.get("--bg-primary"), "#111111");
  assert.equal(theme.light.get("--bg-primary"), "#eeeeee");
  assert.equal(theme.dark.get("--text-normal"), "#dddddd");
  assert.equal(theme.root.has("--bg-primary"), true);
  // The element rule and the component rule are not token blocks.
  assert.equal(theme.root.has("background"), false);
  const light = resolvePalette(theme, "light");
  assert.equal(formatColor(light.tokens.get("background-primary")), "#eeeeee");
});

test("explicit Mana tokens override alias expansion", () => {
  const theme = parseThemeCss(
    ":root { --bg-primary: #101010; --background-floating: #445566cc; --text-muted: #998877; }",
  );
  const dark = resolvePalette(theme, "dark");
  assert.equal(formatColor(dark.tokens.get("background-floating")), "rgba(68, 85, 102, 0.8)");
  assert.equal(formatColor(dark.tokens.get("text-muted")), "#998877");
  assert.equal(formatColor(dark.tokens.get("background-primary")), "#101010");
});

test("rejects a stylesheet without theme colors", () => {
  assert.throws(() => buildDiscordCss("/* nothing here */"), /no Raven theme colors/);
  assert.throws(() => buildDiscordCss("#sidebar-nav { background: red; }"), /no Raven theme colors/);
});

test("parses CSS colors", () => {
  assert.deepEqual(parseColor("#fff"), [255, 255, 255, 1]);
  assert.deepEqual(parseColor("#0a84ff80").map((v) => Math.round(v * 100) / 100), [10, 132, 255, 0.5]);
  assert.deepEqual(parseColor("rgb(10, 20, 30)"), [10, 20, 30, 1]);
  assert.deepEqual(parseColor("rgb(10 20 30 / 50%)"), [10, 20, 30, 0.5]);
  assert.deepEqual(parseColor("rgba(255, 0, 0, 0.25)"), [255, 0, 0, 0.25]);
  assert.deepEqual(parseColor("hsl(0 100% 50%)").map((v) => Math.round(v)), [255, 0, 0, 1]);
  assert.deepEqual(parseColor("white"), [255, 255, 255, 1]);
  assert.equal(parseColor("nonsense"), null);
  assert.equal(formatColor([255, 255, 255, 1]), "#ffffff");
  assert.equal(formatColor([10, 20, 30, 0.5]), "rgba(10, 20, 30, 0.5)");
});

test("manifests reference files that exist and match the release version", () => {
  const cargo = readFileSync(join(repo, "Cargo.toml"), "utf8");
  const version = /^version = "([^"]+)"/m.exec(cargo)[1];
  const pkg = JSON.parse(readFileSync(join(root, "package.json"), "utf8"));
  assert.equal(pkg.version, version);
  for (const browser of ["chrome", "firefox"]) {
    const manifest = JSON.parse(readFileSync(join(root, "src", `manifest.${browser}.json`), "utf8"));
    assert.equal(manifest.manifest_version, 3);
    assert.equal(manifest.version, version);
    assert.ok(manifest.permissions.includes("storage"));
    const files = [
      ...Object.values(manifest.icons),
      ...Object.values(manifest.action.default_icon),
      manifest.action.default_popup,
      ...(manifest.background.scripts ?? [manifest.background.service_worker]),
      ...manifest.content_scripts.flatMap((entry) => entry.js),
    ];
    for (const file of files) {
      assert.ok(existsSync(join(root, "src", file)), `${browser} manifest names missing ${file}`);
    }
    for (const host of ["https://discord.com/*", "https://raw.githubusercontent.com/ravenwo/themes/*"]) {
      assert.ok(manifest.host_permissions.includes(host), `${browser} misses ${host}`);
    }
  }
  const firefox = JSON.parse(readFileSync(join(root, "src", "manifest.firefox.json"), "utf8"));
  assert.equal(firefox.browser_specific_settings.gecko.id, "raven-web@raven.tools");
});

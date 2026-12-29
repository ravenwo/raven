#!/usr/bin/env node
// Builds the Raven Web extension for Chrome and Firefox.
//
// For each browser this copies `src/` to `dist/<browser>/`, writes that
// browser's manifest with the release version, adds the Liquid Glass theme
// from `themes/liquid-glass.theme.css`, and packs the folder into
// `<out>/raven-web-<browser>.zip` for the GitHub release.
//
// Usage: node scripts/build.mjs [--out <dir>] [--version <x.y.z>]

import { copyFileSync, existsSync, mkdirSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from "node:fs";
import { dirname, join, relative, resolve, sep } from "node:path";
import { fileURLToPath } from "node:url";
import { deflateRawSync } from "node:zlib";

const here = dirname(fileURLToPath(import.meta.url));
const root = resolve(here, "..");
const repo = resolve(root, "..");
const BROWSERS = ["chrome", "firefox"];

function parseArgs(argv) {
  const args = { out: join(root, "dist"), version: null };
  for (let i = 0; i < argv.length; i += 1) {
    if (argv[i] === "--out" && argv[i + 1]) args.out = resolve(argv[++i]);
    else if (argv[i] === "--version" && argv[i + 1]) args.version = argv[++i];
  }
  return args;
}

function cargoVersion() {
  const text = readFileSync(join(repo, "Cargo.toml"), "utf8");
  const match = /^version = "([^"]+)"/m.exec(text);
  if (!match) throw new Error("Cargo.toml has no workspace version");
  return match[1];
}

// --- Minimal deterministic zip writer (deflate, UTF-8 names, 0644 files). ---

const CRC_TABLE = (() => {
  const table = new Uint32Array(256);
  for (let n = 0; n < 256; n += 1) {
    let c = n;
    for (let k = 0; k < 8; k += 1) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    table[n] = c >>> 0;
  }
  return table;
})();

function crc32(bytes) {
  let c = 0xffffffff;
  for (let i = 0; i < bytes.length; i += 1) c = CRC_TABLE[(c ^ bytes[i]) & 0xff] ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
}

const DOS_DATE = ((2026 - 1980) << 9) | (1 << 5) | 1;

function zip(entries) {
  const locals = [];
  const centrals = [];
  let offset = 0;
  for (const { name, data } of entries) {
    const nameBytes = Buffer.from(name, "utf8");
    const deflated = deflateRawSync(data, { level: 9 });
    const stored = deflated.length >= data.length;
    const body = stored ? data : deflated;
    const method = stored ? 0 : 8;
    const crc = crc32(data);

    const local = Buffer.alloc(30 + nameBytes.length);
    local.writeUInt32LE(0x04034b50, 0);
    local.writeUInt16LE(20, 4);
    local.writeUInt16LE(0x0800, 6);
    local.writeUInt16LE(method, 8);
    local.writeUInt16LE(0, 10);
    local.writeUInt16LE(DOS_DATE, 12);
    local.writeUInt32LE(crc, 14);
    local.writeUInt32LE(body.length, 18);
    local.writeUInt32LE(data.length, 22);
    local.writeUInt16LE(nameBytes.length, 26);
    local.writeUInt16LE(0, 28);
    nameBytes.copy(local, 30);
    locals.push(local, body);

    const central = Buffer.alloc(46 + nameBytes.length);
    central.writeUInt32LE(0x02014b50, 0);
    central.writeUInt16LE((3 << 8) | 20, 4);
    central.writeUInt16LE(20, 6);
    central.writeUInt16LE(0x0800, 8);
    central.writeUInt16LE(method, 10);
    central.writeUInt16LE(0, 12);
    central.writeUInt16LE(DOS_DATE, 14);
    central.writeUInt32LE(crc, 16);
    central.writeUInt32LE(body.length, 20);
    central.writeUInt32LE(data.length, 24);
    central.writeUInt16LE(nameBytes.length, 28);
    central.writeUInt16LE(0, 30);
    central.writeUInt16LE(0, 32);
    central.writeUInt16LE(0, 34);
    central.writeUInt16LE(0, 36);
    central.writeUInt32LE((0o100644 << 16) >>> 0, 38);
    central.writeUInt32LE(offset, 42);
    nameBytes.copy(central, 46);
    centrals.push(central);

    offset += local.length + body.length;
  }
  const directory = Buffer.concat(centrals);
  const end = Buffer.alloc(22);
  end.writeUInt32LE(0x06054b50, 0);
  end.writeUInt16LE(0, 4);
  end.writeUInt16LE(0, 6);
  end.writeUInt16LE(entries.length, 8);
  end.writeUInt16LE(entries.length, 10);
  end.writeUInt32LE(directory.length, 12);
  end.writeUInt32LE(offset, 16);
  end.writeUInt16LE(0, 20);
  return Buffer.concat([...locals, directory, end]);
}

// --- Build. ---

function listFiles(dir, base = dir) {
  const files = [];
  for (const name of readdirSync(dir).sort()) {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) files.push(...listFiles(path, base));
    else files.push(relative(base, path).split(sep).join("/"));
  }
  return files;
}

function copySources(staging) {
  const source = join(root, "src");
  for (const name of listFiles(source)) {
    if (name === "manifest.chrome.json" || name === "manifest.firefox.json") continue;
    const dest = join(staging, name);
    mkdirSync(dirname(dest), { recursive: true });
    copyFileSync(join(source, name), dest);
  }
}

function checkManifest(manifest, staging) {
  const referenced = [
    ...Object.values(manifest.icons ?? {}),
    ...Object.values(manifest.action?.default_icon ?? {}),
    manifest.action?.default_popup,
    manifest.background?.service_worker,
    ...(manifest.background?.scripts ?? []),
    ...(manifest.content_scripts ?? []).flatMap((entry) => [...(entry.js ?? []), ...(entry.css ?? [])]),
  ].filter(Boolean);
  for (const file of referenced) {
    if (!existsSync(join(staging, file))) {
      throw new Error(`${manifest.name} manifest names a missing file: ${file}`);
    }
  }
}

function buildBrowser(browser, version, outDir) {
  const staging = join(root, "dist", browser);
  rmSync(staging, { recursive: true, force: true });
  mkdirSync(staging, { recursive: true });
  copySources(staging);

  const themeSource = join(repo, "themes", "liquid-glass.theme.css");
  if (!existsSync(themeSource)) throw new Error(`missing theme: ${themeSource}`);
  mkdirSync(join(staging, "themes"), { recursive: true });
  copyFileSync(themeSource, join(staging, "themes", "liquid-glass.theme.css"));

  const manifest = JSON.parse(readFileSync(join(root, "src", `manifest.${browser}.json`), "utf8"));
  manifest.version = version;
  writeFileSync(join(staging, "manifest.json"), `${JSON.stringify(manifest, null, 2)}\n`);
  checkManifest(manifest, staging);

  const entries = listFiles(staging).map((name) => ({ name, data: readFileSync(join(staging, name)) }));
  const archive = zip(entries);
  mkdirSync(outDir, { recursive: true });
  const target = join(outDir, `raven-web-${browser}.zip`);
  writeFileSync(target, archive);
  return { browser, staging, target, files: entries.length, bytes: archive.length };
}

const args = parseArgs(process.argv.slice(2));
const version = args.version ?? cargoVersion();
if (!/^\d+\.\d+\.\d+$/.test(version)) throw new Error(`not a release version: ${version}`);

for (const browser of BROWSERS) {
  const built = buildBrowser(browser, version, args.out);
  console.log(
    `Raven Web ${version} for ${browser}: ${built.files} files, ${(built.bytes / 1024).toFixed(1)} KiB -> ${built.target}`,
  );
}

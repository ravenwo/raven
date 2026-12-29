import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import vm from "node:vm";

import {
  browserName,
  createNowPlayingForwarder,
  NOW_PLAYING_PORTS,
  sendNowPlaying,
} from "../src/common/nowplaying.js";

const here = dirname(fileURLToPath(import.meta.url));
const root = resolve(here, "..");
const PANDORA = readFileSync(join(root, "src", "content", "pandora.js"), "utf8");
const YOUTUBE = readFileSync(join(root, "src", "content", "youtube.js"), "utf8");
const plain = (value) => JSON.parse(JSON.stringify(value));

function loadPandora({ title, artist, album, playing, readyState = "complete", hidden = false }) {
  const messages = [];
  const nodes = new Map();
  if (title !== undefined) nodes.set(".Tuner__Audio__TrackDetail__title", title);
  if (artist !== undefined) nodes.set(".Tuner__Audio__TrackDetail__artist", artist);
  if (album !== undefined) nodes.set(".nowPlayingTopInfo__current__albumName", album);
  const audio = { paused: !playing, ended: false, readyState: playing ? 4 : 0 };
  const intervals = [];
  const context = {
    document: {
      readyState,
      hidden,
      querySelector: (selector) => (nodes.has(selector) ? { textContent: nodes.get(selector) } : null),
      querySelectorAll: (selector) => (selector.includes("audio") ? [audio] : []),
      addEventListener: () => {},
    },
    setInterval: (fn, ms) => {
      intervals.push({ fn, ms });
    },
  };
  context.globalThis = context;
  context.chrome = { runtime: { sendMessage: (message) => (messages.push(message), Promise.resolve()) } };
  vm.runInNewContext(PANDORA, context, { filename: "pandora.js" });
  return { messages, intervals, audio };
}

function loadYoutube({ playing = false, presentingType = 0, barAdActive = undefined } = {}) {
  const messages = [];
  const video = { paused: !playing, ended: false, readyState: playing ? 4 : 0 };
  const classSet = new Set();
  let type = presentingType;
  const movie = {
    classList: { contains: (name) => classSet.has(name) },
    getPresentingPlayerType: (stitched) => (stitched === true ? type : 0),
    querySelectorAll: (selector) => (selector === "video" ? [video] : []),
  };
  const bar = barAdActive === undefined
    ? null
    : {
        hasAttribute: (name) => name === "ad-active" && barAdActive !== null,
        getAttribute: (name) => (name === "ad-active" ? barAdActive : null),
      };
  const intervals = [];
  const context = {
    document: {
      readyState: "complete",
      getElementById: (id) => (id === "movie_player" ? movie : null),
      querySelector: (selector) => (selector === "ytmusic-player-bar" ? bar : null),
      querySelectorAll: (selector) => (selector.includes("video") ? [video] : []),
      addEventListener: () => {},
    },
    setInterval: (fn, ms) => {
      intervals.push({ fn, ms });
    },
  };
  context.globalThis = context;
  context.chrome = { runtime: { sendMessage: (message) => (messages.push(message), Promise.resolve()) } };
  vm.runInNewContext(YOUTUBE, context, { filename: "youtube.js" });
  return { messages, intervals, video, classSet, setType: (value) => { type = value; } };
}

test("browser names match the helper's player names", () => {
  assert.equal(browserName("Mozilla/5.0 Chrome/131.0 Safari/537.36"), "Google Chrome");
  assert.equal(browserName("Mozilla/5.0 Chrome/131.0 Safari/537.36 Edg/131.0"), "Microsoft Edge");
  assert.equal(browserName("Mozilla/5.0 Firefox/133.0"), "Firefox");
  assert.equal(browserName("Mozilla/5.0 Chrome/131.0 OPR/114.0"), "Opera");
  assert.equal(browserName(""), "Browser");
  assert.equal(NOW_PLAYING_PORTS[0], 47610);
  assert.equal(NOW_PLAYING_PORTS.at(-1), 47619);
});

test("posts reports to the first helper port that answers", async () => {
  const calls = [];
  const fetchImpl = async (url, init) => {
    calls.push({ url, init });
    if (/:4761[01]\//.test(url)) throw new Error("refused");
    return { ok: true };
  };
  const port = await sendNowPlaying({ title: "Song" }, { fetchImpl });
  assert.equal(port, 47612);
  assert.equal(calls[0].url, "http://127.0.0.1:47610/now-playing");
  assert.equal(calls[0].init.method, "POST");
  assert.equal(calls[0].init.headers["X-Raven-Now-Playing"], "1");
  assert.equal(JSON.parse(calls[0].init.body).title, "Song");
  const failed = await sendNowPlaying({ title: "Song" }, { fetchImpl: async () => { throw new Error("refused"); }, ports: [47610, 47611] });
  assert.equal(failed, null);
});

test("Pandora content script waits for playback before reporting", () => {
  const page = loadPandora({ title: " Blinding Lights ", artist: "The Weeknd", album: "After Hours", playing: false });
  page.intervals[0].fn();
  assert.equal(page.messages.length, 0);
  page.audio.paused = false;
  page.audio.readyState = 4;
  page.intervals[0].fn();
  assert.equal(page.messages.length, 1);
  assert.deepEqual(plain(page.messages[0]), {
    type: "raven:now-playing",
    report: { title: "Blinding Lights", artist: "The Weeknd", album: "After Hours", state: "Playing" },
  });
  page.audio.paused = true;
  page.intervals[0].fn();
  assert.equal(page.messages[1].report.state, "Paused");
  assert.equal(page.intervals[0].ms, 1000);
});

test("Pandora content script drops paused reports from hidden tabs", () => {
  const page = loadPandora({ title: "Song", artist: "Artist", playing: false, hidden: true });
  page.audio.paused = false;
  page.audio.readyState = 4;
  page.intervals[0].fn();
  assert.equal(page.messages.length, 1);
  page.audio.paused = true;
  page.intervals[0].fn();
  assert.equal(page.messages.length, 1);
  page.intervals[0].fn();
  assert.equal(page.messages.length, 1);
  page.intervals[0].fn();
  page.audio.paused = false;
  page.intervals[0].fn();
  assert.equal(page.messages.length, 2);
  assert.equal(plain(page.messages[1].report).state, "Playing");
});

test("forwarder clamps fields, prefers the last good port, and backs off", async () => {
  let time = 1000;
  const calls = [];
  const fetchImpl = async (url, init) => {
    calls.push({ url, init });
    if (url.includes(":47610/")) return { ok: true };
    throw new Error("refused");
  };
  const forward = createNowPlayingForwarder({
    fetchImpl,
    userAgent: "Mozilla/5.0 Chrome/131.0 Safari/537.36",
    ports: [47610, 47611],
    now: () => time,
  });
  assert.equal(await forward(null), null);
  assert.equal(calls.length, 0);
  const port = await forward({ title: `  ${"x".repeat(250)}  `, artist: "The Weeknd", album: 42, state: "weird" });
  assert.equal(port, 47610);
  const sent = JSON.parse(calls[0].init.body);
  assert.equal(sent.title.length, 200);
  assert.equal(sent.artist, "The Weeknd");
  assert.equal(sent.album, "");
  assert.equal(sent.state, "Paused");
  assert.equal(sent.source, "Pandora");
  assert.equal(sent.player, "Google Chrome");

  const failing = createNowPlayingForwarder({
    fetchImpl: async () => {
      throw new Error("refused");
    },
    ports: [47610, 47611],
    now: () => time,
  });
  assert.equal(await failing({ title: "Song" }), null);
  time += 4000;
  assert.equal(await failing({ title: "Song" }), null);
  time += 1001;
  assert.equal(await failing({ title: "Song" }), null);
});

test("YouTube content script hides ads and clears them when the ad ends", () => {
  const page = loadYoutube();
  page.intervals[0].fn();
  assert.equal(page.messages.length, 0);
  page.video.paused = false;
  page.video.readyState = 4;
  page.intervals[0].fn();
  assert.equal(page.intervals[0].ms, 500);
  assert.deepEqual(plain(page.messages[0]), { type: "raven:now-playing", report: { state: "Idle" } });
  page.intervals[0].fn();
  page.intervals[0].fn();
  assert.equal(page.messages.length, 1);
  page.classSet.add("ad-showing");
  page.intervals[0].fn();
  page.intervals[0].fn();
  assert.equal(page.messages.length, 3);
  assert.deepEqual(plain(page.messages[2]), { type: "raven:now-playing", report: { state: "Ad" } });
  page.classSet.delete("ad-showing");
  for (let index = 0; index < 6; index += 1) {
    page.intervals[0].fn();
    assert.equal(page.messages.at(-1).report.state, "Idle");
  }
  assert.equal(page.messages.length, 9);
  page.intervals[0].fn();
  page.intervals[0].fn();
  assert.equal(page.messages.length, 9);
});

test("YouTube content script detects ads from the player API and the music bar", () => {
  const api = loadYoutube({ playing: true, presentingType: 2 });
  api.intervals[0].fn();
  assert.equal(api.messages.at(-1).report.state, "Ad");
  const bar = loadYoutube({ playing: true, barAdActive: "true" });
  bar.intervals[0].fn();
  assert.equal(bar.messages.at(-1).report.state, "Ad");
  const off = loadYoutube({ playing: true, barAdActive: "false" });
  off.intervals[0].fn();
  assert.equal(off.messages.at(-1).report.state, "Idle");
  const paused = loadYoutube({ barAdActive: "true" });
  paused.intervals[0].fn();
  assert.equal(paused.messages.length, 0);
  paused.video.paused = false;
  paused.video.readyState = 4;
  paused.intervals[0].fn();
  assert.equal(paused.messages.at(-1).report.state, "Ad");
  paused.video.paused = true;
  paused.intervals[0].fn();
  assert.equal(paused.messages.at(-1).report.state, "Idle");
});

test("forwarder sends ad and idle control reports without a title", async () => {
  const calls = [];
  const fetchImpl = async (url, init) => {
    calls.push({ url, init });
    return { ok: true };
  };
  const forward = createNowPlayingForwarder({
    fetchImpl,
    userAgent: "Mozilla/5.0 Chrome/131.0 Safari/537.36",
    ports: [47610],
  });
  assert.equal(await forward({ state: "Ad" }), 47610);
  assert.deepEqual(plain(JSON.parse(calls[0].init.body)), {
    title: "",
    artist: "",
    album: "",
    state: "Ad",
    source: "Raven Web",
    player: "Google Chrome",
  });
  assert.equal(await forward({ state: "Idle" }), 47610);
  assert.equal(JSON.parse(calls[1].init.body).state, "Idle");
});

test("Pandora content script ignores pages without a track", () => {
  const page = loadPandora({ playing: true });
  page.intervals[0].fn();
  assert.equal(page.messages.length, 0);
  const spaced = loadPandora({ title: "Song", artist: "A   B", playing: true });
  spaced.intervals[0].fn();
  assert.deepEqual(plain(spaced.messages[0].report), { title: "Song", artist: "A B", album: "", state: "Playing" });
});

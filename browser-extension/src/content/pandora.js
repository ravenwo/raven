(() => {
  const api = globalThis.browser ?? globalThis.chrome;
  if (!api || !api.runtime || typeof api.runtime.sendMessage !== "function") return;
  const TITLE = ".Tuner__Audio__TrackDetail__title";
  const ARTIST = ".Tuner__Audio__TrackDetail__artist";
  const ALBUM = ".nowPlayingTopInfo__current__albumName";
  let started = false;

  function text(selector) {
    const node = document.querySelector(selector);
    const value = node && typeof node.textContent === "string" ? node.textContent : "";
    return value.replace(/\s+/g, " ").trim();
  }

  function isPlaying() {
    for (const item of document.querySelectorAll("audio, video")) {
      if (!item.paused && !item.ended && item.readyState >= 2) return true;
    }
    return false;
  }

  function read() {
    const title = text(TITLE);
    if (!title) return null;
    const playing = isPlaying();
    if (playing) started = true;
    if (!started) return null;
    return {
      title,
      artist: text(ARTIST),
      album: text(ALBUM),
      state: playing ? "Playing" : "Paused",
    };
  }

  function tick() {
    let report = null;
    try {
      report = read();
    } catch {
      return;
    }
    if (!report) return;
    if (report.state === "Paused" && document.hidden) return;
    try {
      const pending = api.runtime.sendMessage({ type: "raven:now-playing", report });
      if (pending && typeof pending.catch === "function") pending.catch(() => {});
    } catch {
    }
  }

  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", tick, { once: true });
  }
  setInterval(tick, 1000);
})();

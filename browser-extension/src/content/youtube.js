(() => {
  const api = globalThis.browser ?? globalThis.chrome;
  if (!api || !api.runtime || typeof api.runtime.sendMessage !== "function") return;
  let started = false;
  let last = "";
  let idleLeft = 0;

  function classHasAd(node) {
    if (!node || !node.classList || typeof node.classList.contains !== "function") return false;
    return node.classList.contains("ad-showing") || node.classList.contains("ad-interrupting");
  }

  function musicBarAdActive(bar) {
    if (!bar || typeof bar.hasAttribute !== "function" || !bar.hasAttribute("ad-active")) return false;
    const value = typeof bar.getAttribute === "function" ? bar.getAttribute("ad-active") : null;
    return value === null || value === "" || value === "true";
  }

  function playerType(api) {
    if (!api) return 0;
    try {
      if (typeof api.getPresentingPlayerType === "function") {
        const kind = api.getPresentingPlayerType(true);
        if (kind === 2) return 2;
      }
    } catch {
    }
    try {
      if (typeof api.getPresentingPlayerType === "function") {
        const kind = api.getPresentingPlayerType();
        if (kind === 2) return 2;
      }
    } catch {
    }
    return 0;
  }

  function adFromApi(api) {
    if (!api) return false;
    if (playerType(api) === 2) return true;
    try {
      if (typeof api.getPlayer === "function") {
        const inner = api.getPlayer();
        if (inner && inner !== api && playerType(inner) === 2) return true;
      }
    } catch {
    }
    return false;
  }

  function adShowing() {
    const movie = document.getElementById("movie_player");
    const music = document.querySelector("ytmusic-player");
    const bar = document.querySelector("ytmusic-player-bar");
    if (musicBarAdActive(bar)) return true;
    if (classHasAd(movie) || classHasAd(music)) return true;
    if (adFromApi(movie)) return true;
    if (music && adFromApi(music.playerApi)) return true;
    if (music && adFromApi(music)) return true;
    return false;
  }

  function isPlaying() {
    const movie = document.getElementById("movie_player");
    const music = document.querySelector("ytmusic-player");
    const scope = movie && typeof movie.querySelectorAll === "function"
      ? movie
      : music && typeof music.querySelectorAll === "function"
        ? music
        : document;
    for (const item of scope.querySelectorAll("video")) {
      if (!item.paused && !item.ended && item.readyState >= 2) return true;
    }
    return false;
  }

  function read() {
    const playing = isPlaying();
    if (playing) started = true;
    if (!started) return null;
    if (playing && adShowing()) return "Ad";
    return "Idle";
  }

  function send(state) {
    try {
      const pending = api.runtime.sendMessage({ type: "raven:now-playing", report: { state } });
      if (pending && typeof pending.catch === "function") pending.catch(() => {});
    } catch {
    }
  }

  function tick() {
    let state = null;
    try {
      state = read();
    } catch {
      return;
    }
    if (!state) return;
    if (state === "Ad") {
      last = "Ad";
      idleLeft = 6;
      send("Ad");
      return;
    }
    if (last !== "Idle" || idleLeft > 0) {
      last = "Idle";
      if (idleLeft > 0) idleLeft -= 1;
      send("Idle");
    }
  }

  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", tick, { once: true });
  }
  setInterval(tick, 500);
})();

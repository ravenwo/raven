export const NOW_PLAYING_PORTS = Array.from({ length: 10 }, (_, index) => 47610 + index);

export function browserName(userAgent) {
  const agent = String(userAgent ?? "");
  if (/Edg\//.test(agent)) return "Microsoft Edge";
  if (/OPR\//.test(agent)) return "Opera";
  if (/Vivaldi\//.test(agent)) return "Vivaldi";
  if (/Firefox\//.test(agent)) return "Firefox";
  if (/Chrome\//.test(agent)) return "Google Chrome";
  return "Browser";
}

export async function sendNowPlaying(report, { fetchImpl = globalThis.fetch, ports = NOW_PLAYING_PORTS } = {}) {
  const body = JSON.stringify(report);
  for (const port of ports) {
    try {
      const response = await fetchImpl(`http://127.0.0.1:${port}/now-playing`, {
        method: "POST",
        headers: {
          "Content-Type": "text/plain;charset=UTF-8",
          "X-Raven-Now-Playing": "1",
        },
        body,
      });
      if (response?.ok) return port;
    } catch {
    }
  }
  return null;
}

export function createNowPlayingForwarder({
  fetchImpl = globalThis.fetch,
  userAgent = "",
  ports = NOW_PLAYING_PORTS,
  now = Date.now,
} = {}) {
  let preferred = null;
  let retryAt = 0;
  return async function forwardNowPlaying(report) {
    if (!report || typeof report !== "object") return null;
    const control = report.state === "Ad" || report.state === "Idle";
    if (!control && (typeof report.title !== "string" || !report.title.trim())) return null;
    if (now() < retryAt) return null;
    const state = control ? report.state : report.state === "Playing" ? "Playing" : "Paused";
    const message = {
      title: control ? "" : report.title.trim().slice(0, 200),
      artist: !control && typeof report.artist === "string" ? report.artist.trim().slice(0, 200) : "",
      album: !control && typeof report.album === "string" ? report.album.trim().slice(0, 200) : "",
      state,
      source: control ? "Raven Web" : "Pandora",
      player: browserName(userAgent),
    };
    const order = preferred ? [preferred, ...ports.filter((port) => port !== preferred)] : ports;
    const port = await sendNowPlaying(message, { fetchImpl, ports: order });
    preferred = port;
    if (!port) retryAt = now() + 5000;
    return port;
  };
}

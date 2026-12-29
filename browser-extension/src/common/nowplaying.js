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
        headers: { "Content-Type": "text/plain;charset=UTF-8" },
        body,
      });
      if (response?.ok) return port;
    } catch {
    }
  }
  return null;
}

// @description Shows community client badges in profile popout badge rows
// @version 0.1.0
// @author Raven
// @permissions discord http
// @platform desktop
// @enabled false

const CACHE = new Map();
const TTL = 6 * 60 * 60 * 1000;
function toHex(str) {
  let out = "";
  for (let i = 0; i < str.length; i++) out += str.charCodeAt(i).toString(16).padStart(2, "0");
  return out;
}
function fetchUser(id) {
  const hit = CACHE.get(id);
  if (hit && Date.now() - hit.at < TTL) return hit.badges;
  if (!hit || !hit.pending) {
    CACHE.set(id, { at: hit ? hit.at : 0, badges: hit ? hit.badges : [], pending: true });
    raven.fetch(`https://badges.equicord.org/users/${id}`).then((res) => {
      if (!res || res.status !== 200) return;
      const parsed = JSON.parse(res.body);
      const badges = [];
      if (parsed && typeof parsed === "object") {
        for (const [modName, list] of Object.entries(parsed)) {
          if (!Array.isArray(list)) continue;
          for (const item of list) {
            if (item && item.tooltip && typeof item.badge === "string" && item.badge.startsWith("https://")) {
              badges.push({ id: `raven_gb_${modName}_${badges.length}`, description: String(item.tooltip), icon: `phx_u_${toHex(item.badge)}`, simple_icon_url: item.badge });
            }
          }
        }
      }
      CACHE.set(id, { at: Date.now(), badges, pending: false });
    }).catch(() => {});
  }
  return hit ? hit.badges : [];
}
raven.discord.onResponse({ method: "GET", pathPrefix: "/users/", pathIncludes: "/profile" }, (res) => {
  const path = String(res.path || "").split("?")[0];
  const m = path.match(/^\/users\/(\d+)\/profile$/);
  if (!m || res.status < 200 || res.status >= 300 || typeof res.body !== "string") return;
  const extra = fetchUser(m[1]);
  if (!extra.length) return;
  try {
    const data = JSON.parse(res.body);
    const existing = Array.isArray(data.badges) ? data.badges : [];
    data.badges = [...extra, ...existing];
    return { status: res.status, body: JSON.stringify(data) };
  } catch {}
});

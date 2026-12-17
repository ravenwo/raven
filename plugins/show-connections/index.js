// @description Shows visible connected accounts on a profile
// @version 0.1.0
// @author Raven
// @permissions discord
// @platform desktop
// @enabled false

const cache = new Map();
const requestTimes = [];
const CACHE_MS = 5 * 60_000;

function canRequest() {
  const now = Date.now();
  while (requestTimes.length && now - requestTimes[0] > 60_000) requestTimes.shift();
  if (requestTimes.length >= 20) return false;
  requestTimes.push(now);
  return true;
}

async function connectionsFor(userId) {
  const cached = cache.get(userId);
  if (cached && Date.now() - cached.time < CACHE_MS) return cached.value;
  if (!canRequest()) return null;

  const response = await raven.discord.get("/users/" + encodeURIComponent(userId) + "/profile");
  if (!response.ok) return null;
  const profile = await response.json();
  const accounts = Array.isArray(profile.connected_accounts) ? profile.connected_accounts : [];
  const result = accounts
    .filter((account) => account && account.type && account.name)
    .map((account) => String(account.type) + ": " + String(account.name));
  cache.set(userId, { time: Date.now(), value: result });
  while (cache.size > 64) cache.delete(cache.keys().next().value);
  return result;
}

raven.ui.addProfileSection({
  title: "Connected accounts",
  render: async (context) => {
    if (!context.userId) return undefined;
    try {
      const accounts = await connectionsFor(context.userId);
      if (!accounts) return undefined;
      return accounts.length ? accounts.join(" · ") : "No connected accounts are visible.";
    } catch (error) {
      raven.log.debug("Connected accounts are unavailable", String(error));
      return undefined;
    }
  },
});

function clearCache() {
  cache.clear();
  requestTimes.length = 0;
}

raven.onAccountSwitch(clearCache);
raven.onUnload(clearCache);

// @description Shows profile pronouns returned by Discord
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

async function pronounsFor(userId) {
  const cached = cache.get(userId);
  if (cached && Date.now() - cached.time < CACHE_MS) return cached.value;
  if (!canRequest()) return null;

  const response = await raven.discord.get("/users/" + encodeURIComponent(userId) + "/profile");
  if (!response.ok) return null;
  const profile = await response.json();
  const value = String(profile.user_profile?.pronouns || "").trim();
  cache.set(userId, { time: Date.now(), value });
  while (cache.size > 64) cache.delete(cache.keys().next().value);
  return value || null;
}

raven.ui.addProfileSection({
  title: "Pronouns",
  render: async (context) => {
    if (!context.userId) return undefined;
    try {
      const pronouns = await pronounsFor(context.userId);
      return pronouns || undefined;
    } catch (error) {
      raven.log.debug("Pronouns are unavailable", String(error));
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

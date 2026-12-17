// @description Shows Discord's available member count in server tooltips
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

async function countFor(guildId) {
  const cached = cache.get(guildId);
  if (cached && Date.now() - cached.time < CACHE_MS) return cached.value;
  if (!canRequest()) return null;

  const response = await raven.discord.get(
    "/guilds/" + encodeURIComponent(guildId) + "?with_counts=true",
  );
  if (!response.ok) return null;
  const guild = await response.json();
  const count = Number(guild.approximate_member_count ?? guild.member_count);
  const value = Number.isFinite(count) && count >= 0 ? count : null;
  cache.set(guildId, { time: Date.now(), value });
  while (cache.size > 64) cache.delete(cache.keys().next().value);
  return value;
}

raven.ui.addServerTooltip?.({
  render: async (context) => {
    try {
      const count = await countFor(context.guildId);
      return count === null ? undefined : { text: count.toLocaleString() + " members" };
    } catch (error) {
      raven.log.debug("Member count is unavailable", String(error));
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

// @description Lists mutual group DMs in a profile section
// @version 0.1.0
// @author Raven
// @permissions discord
// @platform desktop,mobile
// @enabled false

const CACHE_MS = 5 * 60_000;
let cache = null;
let pendingRequest = null;
let cacheGeneration = 0;

async function privateChannels() {
  if (cache && Date.now() - cache.time < CACHE_MS) return cache.channels;
  if (pendingRequest) return pendingRequest;

  const generation = cacheGeneration;
  pendingRequest = (async () => {
    const response = await raven.discord.get("/users/@me/channels");
    if (!response.ok) return null;
    const value = await response.json();
    if (!Array.isArray(value)) return null;

    const channels = value
      .filter((channel) => channel && Number(channel.type) === 3 && Array.isArray(channel.recipients))
      .slice(0, 500)
      .map((channel) => ({
        name: String(channel.name || "").trim(),
        recipients: channel.recipients
          .filter((user) => user?.id)
          .map((user) => ({
            id: String(user.id),
            name: String(user.global_name || user.username || "Unknown user"),
          })),
      }));

    if (generation !== cacheGeneration) return null;
    cache = { time: Date.now(), channels };
    return channels;
  })()
    .catch((error) => {
      raven.log.debug("Mutual group DMs are unavailable", String(error));
      return null;
    })
    .finally(() => {
      if (generation === cacheGeneration) pendingRequest = null;
    });
  return pendingRequest;
}

raven.ui.addProfileSection({
  title: "Mutual group DMs",
  render: async (context) => {
    if (!context.userId) return undefined;
    const channels = await privateChannels();
    if (!channels) return undefined;

    const mutual = channels
      .filter((channel) => channel.recipients.some((user) => user.id === String(context.userId)))
      .slice(0, 20)
      .map((channel) => {
        if (channel.name) return channel.name;
        return channel.recipients.map((user) => user.name).join(", ");
      })
      .filter(Boolean);
    return mutual.length ? mutual.join(" · ") : "No mutual group DMs found.";
  },
});

function clearCache() {
  cacheGeneration += 1;
  cache = null;
  pendingRequest = null;
}

raven.onAccountSwitch(clearCache);
raven.onUnload(clearCache);

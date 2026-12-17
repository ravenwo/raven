// @description Shows a local preview for accessible Discord message links
// @version 0.1.0
// @author Raven
// @permissions discord
// @platform desktop
// @enabled false

const cache = new Map();
const recentRequests = [];
const LINK = /https?:\/\/(?:www\.)?(?:discord\.com|discordapp\.com)\/channels\/(?:@me|\d+)\/(\d+)\/(\d+)/i;

function withinRequestLimit() {
  const now = Date.now();
  while (recentRequests.length && now - recentRequests[0] > 60_000) recentRequests.shift();
  if (recentRequests.length >= 20) return false;
  recentRequests.push(now);
  return true;
}

function referencedMessage(content) {
  const match = String(content || "").match(LINK);
  return match ? { channelId: match[1], messageId: match[2] } : null;
}

function previewFor(userId, channelId, messageId) {
  const key = String(userId || "") + ":" + channelId + ":" + messageId;
  if (cache.has(key)) return cache.get(key);
  if (!withinRequestLimit()) return null;

  const request = raven.discord
    .get("/channels/" + encodeURIComponent(channelId) + "/messages/" + encodeURIComponent(messageId))
    .then(async (response) => {
      if (!response.ok) return null;
      const message = await response.json();
      const author = message.author?.global_name || message.author?.username || "Unknown user";
      const content = String(message.content || "").slice(0, 240);
      return { text: author + ": " + (content || "[message has no text]") };
    })
    .catch((error) => {
      raven.log.debug("Message link preview unavailable", String(error));
      return null;
    });

  cache.set(key, request);
  while (cache.size > 64) cache.delete(cache.keys().next().value);
  return request;
}

raven.ui.addMessageAccessory({
  render: async (context) => {
    const target = referencedMessage(context.message?.content);
    if (!target) return undefined;
    return previewFor(context.currentUserId, target.channelId, target.messageId);
  },
});

function clearCache() {
  cache.clear();
  recentRequests.length = 0;
}

raven.onUnload(clearCache);
raven.onAccountSwitch(clearCache);

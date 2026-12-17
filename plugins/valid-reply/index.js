// @description Fetches an accessible missing reply target for a local preview
// @version 0.1.0
// @author Raven
// @permissions discord
// @platform desktop
// @enabled false

const MAX_CACHE = 64;
const requests = [];
const cache = new Map();
let cacheGeneration = 0;

function withinLimit() {
  const now = Date.now();
  while (requests.length && now - requests[0] > 60_000) requests.shift();
  if (requests.length >= 20) return false;
  requests.push(now);
  return true;
}

function replyTarget(message) {
  if (!message || message.referenced_message || !message.message_reference) return null;
  if (message.message_reference.type !== undefined && message.message_reference.type !== 0) return null;
  const { channel_id: channelId, message_id: messageId } = message.message_reference;
  return channelId && messageId ? { channelId: String(channelId), messageId: String(messageId) } : null;
}

function loadTarget(channelId, messageId) {
  const key = channelId + ":" + messageId;
  if (cache.has(key)) return cache.get(key);
  if (!withinLimit()) return null;

  const generation = cacheGeneration;
  const request = raven.discord
    .get("/channels/" + encodeURIComponent(channelId) + "/messages/" + encodeURIComponent(messageId))
    .then(async (response) => {
      if (!response.ok || generation !== cacheGeneration) return null;
      const target = await response.json();
      if (generation !== cacheGeneration) return null;
      const author = target.author?.global_name || target.author?.username || "Unknown user";
      const content = String(target.content || "[message has no text]").slice(0, 300);
      return { text: `Reply target · ${author}: ${content}` };
    })
    .catch((error) => {
      raven.log.debug("Reply target is unavailable", String(error));
      return null;
    });

  cache.set(key, request);
  while (cache.size > MAX_CACHE) cache.delete(cache.keys().next().value);
  return request;
}

raven.ui.addMessageAccessory({
  render: (context) => {
    const target = replyTarget(context.message);
    return target ? loadTarget(target.channelId, target.messageId) : undefined;
  },
});

function clearCache() {
  cacheGeneration += 1;
  cache.clear();
  requests.length = 0;
}

raven.onAccountSwitch(clearCache);
raven.onUnload(clearCache);

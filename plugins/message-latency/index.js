// @description Marks your messages that took a long time to reach Discord
// @version 0.1.0
// @author Raven
// @permissions discord gateway
// @platform desktop
// @enabled false

const MAX_PENDING = 200;
const MAX_PER_MATCH = 10;
const MAX_RESULTS = 300;
const EXPIRE_MS = 2 * 60_000;
const pending = new Map();
const latencyByMessage = new Map();
let currentUserId = null;
let messageAccessory = null;

const settings = raven.settings.define({
  thresholdSeconds: {
    type: "number",
    title: "Latency threshold (seconds)",
    default: 2,
  },
});

function textKey(value) {
  // A short non-cryptographic fingerprint is sufficient for matching a local send to its echo.
  // The message body itself is never retained.
  let hash = 2166136261;
  const text = String(value || "");
  for (let i = 0; i < text.length; i += 1) {
    hash ^= text.charCodeAt(i);
    hash = Math.imul(hash, 16777619);
  }
  return (hash >>> 0).toString(16);
}

function queueKey(channelId, content) {
  return String(channelId) + ":" + textKey(content);
}

function prune(now) {
  for (const [key, entries] of pending) {
    const remaining = entries.filter((entry) => now - entry.sentAt <= EXPIRE_MS);
    if (remaining.length) pending.set(key, remaining);
    else pending.delete(key);
  }
  for (const [id, entry] of latencyByMessage) {
    if (now - entry.receivedAt > EXPIRE_MS) latencyByMessage.delete(id);
  }
}

raven.discord.onRequest(
  { method: "POST", pathPrefix: "/channels/" },
  (request) => {
    const match = request.path.match(/^\/channels\/(\d+)\/messages$/);
    if (!match) return;
    const body = request.json();
    if (!body || typeof body.content !== "string" || !body.content.length) return;

    const now = Date.now();
    prune(now);
    const key = queueKey(match[1], body.content);
    const entries = pending.get(key) || [];
    entries.push({ sentAt: now });
    if (entries.length > MAX_PER_MATCH) entries.shift();
    pending.set(key, entries);
    while (pending.size > MAX_PENDING) pending.delete(pending.keys().next().value);
  },
);

function onMessage(message) {
  if (!message?.id || !message.channel_id || !currentUserId) return;
  if (String(message.author?.id || "") !== currentUserId) return;
  const now = Date.now();
  prune(now);
  const key = queueKey(message.channel_id, message.content);
  const entries = pending.get(key);
  if (!entries?.length) return;
  const sent = entries.shift();
  if (!entries.length) pending.delete(key);
  latencyByMessage.set(String(message.id), {
    elapsedMs: Math.max(0, now - sent.sentAt),
    receivedAt: now,
  });
  while (latencyByMessage.size > MAX_RESULTS) {
    latencyByMessage.delete(latencyByMessage.keys().next().value);
  }
  messageAccessory?.update?.(String(message.id));
}

if (raven.gateway.messageCreate) {
  raven.on(raven.gateway.messageCreate, onMessage);
} else {
  raven.log.warn("This Phoenix build does not expose message-create events; message latency is unavailable.");
}

messageAccessory = raven.ui.addMessageAccessory({
  render: (context) => {
    const result = latencyByMessage.get(String(context.messageId));
    if (!result) return undefined;
    const threshold = Number(settings.thresholdSeconds);
    if (!Number.isFinite(threshold) || threshold < 0) return undefined;
    if (result.elapsedMs < threshold * 1000) return undefined;
    return { text: `Sent in ${(result.elapsedMs / 1000).toFixed(1)}s` };
  },
});

async function refreshAccount() {
  pending.clear();
  latencyByMessage.clear();
  try {
    const user = await raven.discord.me();
    currentUserId = user?.id ? String(user.id) : null;
  } catch {
    currentUserId = null;
  }
}

raven.onAccountSwitch(refreshAccount);
raven.onUnload(() => {
  currentUserId = null;
  pending.clear();
  latencyByMessage.clear();
});

refreshAccount();

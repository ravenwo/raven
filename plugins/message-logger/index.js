// @description Logs edited and deleted messages in an in-memory log and shows prior text on edited messages
// @version 0.1.0
// @author Raven
// @permissions gateway
// @platform desktop
// @enabled false

const MAX_TRACKED = 500;
const MAX_RECORDS = 250;
const messages = new Map();
const editedHistory = new Map();
const deletedIds = new Set();
const records = [];

function key(channelId, messageId) {
  return String(channelId) + ":" + String(messageId);
}

function remember(message) {
  if (!message || !message.id || !message.channel_id) return;
  const id = key(message.channel_id, message.id);
  messages.delete(id);
  messages.set(id, {
    id: String(message.id),
    channelId: String(message.channel_id),
    author: message.author?.global_name || message.author?.username || "Unknown user",
    content: String(message.content || ""),
    timestamp: String(message.timestamp || ""),
  });
  while (messages.size > MAX_TRACKED) {
    messages.delete(messages.keys().next().value);
  }
}

function record(type, message) {
  if (!message || !message.content) return;
  records.unshift({
    type,
    id: message.id,
    channelId: message.channelId,
    author: message.author,
    content: message.content,
    timestamp: new Date().toLocaleString(),
  });
  if (records.length > MAX_RECORDS) records.length = MAX_RECORDS;
}

function onUpdate(message) {
  if (!message?.id || !message?.channel_id) return;
  const id = key(message.channel_id, message.id);
  const previous = messages.get(id);
  const nextContent = String(message.content || "");
  if (previous && previous.content !== nextContent) {
    record("Edited", previous);
    if (previous.content) {
      editedHistory.set(String(message.id), previous.content);
      while (editedHistory.size > MAX_TRACKED) {
        editedHistory.delete(editedHistory.keys().next().value);
      }
      if (accessory && typeof accessory.update === "function") {
        accessory.update(String(message.id));
      }
    }
  }
  remember(message);
}

function onDelete(event) {
  if (!event?.id || !event?.channel_id) return;
  const id = key(event.channel_id, event.id);
  const previous = messages.get(id);
  if (previous) record("Deleted", previous);
  deletedIds.add(String(event.id));
  while (deletedIds.size > MAX_TRACKED) {
    deletedIds.delete(deletedIds.values().next().value);
  }
  messages.delete(id);
}

function openLog() {
  const recent = records.slice(0, 40);
  const sections = recent.length
    ? recent.map((entry) => ({
        type: "code",
        title: `${entry.type} · ${entry.author} · ${entry.timestamp}`,
        text: entry.content,
        monospace: false,
      }))
    : [{ type: "text", title: "Message history", text: "No edits or deletions have been observed while this plugin was enabled." }];

  const page = raven.ui.openPage({
    title: "Raven Message Log",
    sections: [
      { type: "text", text: `${records.length} in-memory records. The log clears when this plugin is disabled.` },
      ...sections,
      {
        type: "buttons",
        buttons: [{
          label: "Clear log",
          danger: true,
          onPress: () => {
            records.length = 0;
            page.close();
          },
        }],
      },
    ],
  });
}

raven.settings.define({
  privacyNotice: {
    type: "notice",
    title: "Local and temporary",
    description: "Only messages observed while enabled are tracked. The log stays in memory and clears when this plugin unloads.",
  },
  openLog: {
    type: "button",
    title: "Open message log",
    onPress: openLog,
  },
});

const accessory = raven.ui.addMessageAccessory({
  priority: 45,
  render: (context) => {
    const id = String((context && (context.messageId || (context.message && context.message.id))) || "");
    if (!id) return null;
    const prev = editedHistory.get(id);
    if (prev) {
      const clipped = prev.length > 80 ? prev.slice(0, 77) + "..." : prev;
      return { text: `Edited (was: ${clipped})`, color: 0xFFF0B232 };
    }
    return null;
  },
});

if (raven.gateway.messageCreate !== undefined) {
  raven.on(raven.gateway.messageCreate, remember);
}
if (raven.gateway.messageUpdate !== undefined) {
  raven.on(raven.gateway.messageUpdate, onUpdate);
}
if (raven.gateway.messageDelete !== undefined) {
  raven.on(raven.gateway.messageDelete, onDelete);
}
if (raven.gateway.messageDeleteBulk !== undefined) {
  raven.on(raven.gateway.messageDeleteBulk, (event) => {
    for (const messageId of (event && event.ids) || []) {
      onDelete({ channel_id: event.channel_id, id: messageId });
    }
  });
}
raven.onUnload(() => {
  messages.clear();
  editedHistory.clear();
  deletedIds.clear();
  records.length = 0;
});

// @description Shows client platforms present in Phoenix's visible gateway data
// @version 0.1.0
// @author Raven
// @permissions gateway
// @platform desktop,mobile
// @enabled false

const MAX_USERS = 5_000;
const PLATFORMS = ["desktop", "mobile", "web", "embedded", "console"];
const labels = {
  desktop: "Desktop",
  mobile: "Mobile",
  web: "Web",
  embedded: "Embedded",
  console: "Console",
};
const clientsByUser = new Map();
let decoration = null;

const settings = raven.settings.define({
  platforms: {
    type: "multiselect",
    title: "Platforms to show",
    default: ["desktop", "mobile", "web"],
    options: PLATFORMS.map((value) => ({ value, label: labels[value] })),
    onChange: () => {
      if (!decoration) return;
      for (const userId of clientsByUser.keys()) decoration.update?.(userId);
    },
  },
});

function updatePresence(payload) {
  const userId = String(payload?.user?.id || payload?.user_id || "");
  if (!userId) return;
  const clientStatus = payload.client_status;
  const clients = clientStatus && typeof clientStatus === "object"
    ? PLATFORMS.filter((platform) => Boolean(clientStatus[platform]))
    : [];

  if (clients.length) clientsByUser.set(userId, clients);
  else clientsByUser.delete(userId);
  while (clientsByUser.size > MAX_USERS) {
    const oldestUserId = clientsByUser.keys().next().value;
    clientsByUser.delete(oldestUserId);
    decoration?.update?.(oldestUserId);
  }
  decoration?.update?.(userId);
}

if (raven.gateway.presenceUpdate) {
  raven.on(raven.gateway.presenceUpdate, updatePresence);
} else {
  raven.log.warn("This Phoenix build does not expose presence updates; platform indicators are unavailable.");
}

if (typeof raven.ui.addMemberDecoration === "function") {
  decoration = raven.ui.addMemberDecoration({
    render: ({ userId }) => {
      const visible = new Set(settings.platforms || []);
      const found = clientsByUser.get(String(userId)) || [];
      const names = found.filter((platform) => visible.has(platform)).map((platform) => labels[platform]);
      return names.length ? { text: names.join(" · ") } : undefined;
    },
  });
} else {
  raven.log.warn("This Phoenix build does not support member decorations.");
}

function clearPresence() {
  for (const userId of clientsByUser.keys()) decoration?.update?.(userId);
  clientsByUser.clear();
}

raven.onAccountSwitch(clearPresence);
raven.onUnload(clearPresence);

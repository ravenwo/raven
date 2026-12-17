// @description Marks users whose visible gateway state places them in a voice channel
// @version 0.1.0
// @author Raven
// @permissions gateway
// @platform desktop,mobile
// @enabled false

const MAX_USERS = 10_000;
const guildsByUser = new Map();
let memberDecoration = null;

function updateUser(userId) {
  memberDecoration?.update?.(userId);
}

function clearGuild(guildId) {
  for (const [userId, guildIds] of guildsByUser) {
    if (!guildIds.delete(guildId)) continue;
    if (!guildIds.size) guildsByUser.delete(userId);
    updateUser(userId);
  }
}

function applyVoiceState(state) {
  const userId = state?.user_id == null ? "" : String(state.user_id);
  const guildId = state?.guild_id == null ? "" : String(state.guild_id);
  if (!userId || !guildId) return;

  const guildIds = guildsByUser.get(userId) || new Set();
  if (state.channel_id) guildIds.add(guildId);
  else guildIds.delete(guildId);

  if (guildIds.size) guildsByUser.set(userId, guildIds);
  else guildsByUser.delete(userId);
  while (guildsByUser.size > MAX_USERS) {
    const oldestUserId = guildsByUser.keys().next().value;
    guildsByUser.delete(oldestUserId);
    updateUser(oldestUserId);
  }
  updateUser(userId);
}

function seedGuild(guild) {
  if (!guild?.id) return;
  const guildId = String(guild.id);
  clearGuild(guildId);
  for (const state of guild.voice_states || []) {
    applyVoiceState({ ...state, guild_id: guildId });
  }
}

if (raven.gateway.voiceStateUpdate) {
  raven.on(raven.gateway.voiceStateUpdate, applyVoiceState);
} else {
  raven.log.warn("This Phoenix build does not expose voice-state events; the voice indicator is unavailable.");
}

if (raven.gateway.guildCreate) raven.on(raven.gateway.guildCreate, seedGuild);
if (raven.gateway.guildDelete) {
  raven.on(raven.gateway.guildDelete, (payload) => {
    if (payload?.id) clearGuild(String(payload.id));
  });
}

if (typeof raven.ui.addMemberDecoration === "function") {
  memberDecoration = raven.ui.addMemberDecoration({
    render: (context) =>
      guildsByUser.has(String(context.userId)) ? { text: "In voice" } : undefined,
  });
}

function clearState() {
  for (const userId of guildsByUser.keys()) updateUser(userId);
  guildsByUser.clear();
}

raven.onAccountSwitch(clearState);
raven.onUnload(clearState);

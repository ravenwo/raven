// @description Shows your active voice connection duration in the account panel
// @version 0.1.0
// @author Raven
// @permissions discord gateway
// @platform desktop
// @enabled false

let currentUserId = null;
let activeCall = null;
let panel = null;
let tickerRunning = true;

function formatDuration(milliseconds) {
  const totalSeconds = Math.max(0, Math.floor(milliseconds / 1000));
  const hours = Math.floor(totalSeconds / 3600);
  const minutes = Math.floor((totalSeconds % 3600) / 60);
  const seconds = totalSeconds % 60;
  return hours
    ? `${hours}:${String(minutes).padStart(2, "0")}:${String(seconds).padStart(2, "0")}`
    : `${minutes}:${String(seconds).padStart(2, "0")}`;
}

function render() {
  if (!activeCall || !panel) return;
  panel.update({
    title: "Voice connection",
    subtitle: `Connected for ${formatDuration(Date.now() - activeCall.startedAt)}`,
  });
}

function stopTimer() {
  activeCall = null;
  panel?.update(null);
}

function onVoiceState(state) {
  if (!currentUserId || String(state?.user_id || "") !== currentUserId) return;
  if (!state.channel_id) {
    stopTimer();
    return;
  }

  const guildId = state.guild_id == null ? "dm" : String(state.guild_id);
  const channelId = String(state.channel_id);
  if (activeCall?.guildId === guildId && activeCall?.channelId === channelId) return;

  activeCall = { guildId, channelId, startedAt: Date.now() };
  render();
}

async function runTicker() {
  while (tickerRunning) {
    await raven.sleep(1000);
    if (tickerRunning && activeCall) render();
  }
}

async function loadCurrentUser() {
  stopTimer();
  try {
    const user = await raven.discord.me();
    currentUserId = user?.id ? String(user.id) : null;
  } catch (error) {
    currentUserId = null;
    raven.log.debug("Could not identify the current account for the call timer", String(error));
  }
}

if (raven.gateway.voiceStateUpdate) {
  raven.on(raven.gateway.voiceStateUpdate, onVoiceState);
} else {
  raven.log.warn("This Phoenix build does not expose voice-state events; the call timer is unavailable.");
}

if (typeof raven.ui.addUserPanel === "function") {
  panel = raven.ui.addUserPanel({ title: "Voice connection", subtitle: "Not connected" });
  panel.update(null);
} else {
  raven.log.warn("This Phoenix build does not support the account panel required by the call timer.");
}

raven.onAccountSwitch(() => {
  currentUserId = null;
  stopTimer();
  loadCurrentUser();
});
raven.onUnload(() => {
  tickerRunning = false;
  currentUserId = null;
  stopTimer();
});

runTicker().catch((error) => raven.log.warn("Call timer loop stopped", String(error)));
loadCurrentUser();

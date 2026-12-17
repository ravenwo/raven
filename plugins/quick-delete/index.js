// @description Adds a message action to delete your message without confirmation
// @version 0.1.0
// @author Raven
// @permissions discord
// @platform desktop
// @enabled false

raven.ui.addMessageAction({
  label: "Quick Delete",
  danger: true,
  priority: 10,
  onPress: (msg) => {
    if (!msg || !msg.channelId || !msg.id) return;
    raven.discord.request("DELETE", `/channels/${msg.channelId}/messages/${msg.id}`).catch(() => {});
  }
});

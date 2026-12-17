// @description Marks media in NSFW channels and warns before viewing
// @version 0.1.0
// @author Raven
// @permissions gateway
// @platform desktop
// @enabled false

const nsfwChannels = new Set();
if (raven.gateway.channelCreate !== undefined) {
  raven.on(raven.gateway.channelCreate, (ch) => { if (ch && ch.nsfw && ch.id) nsfwChannels.add(String(ch.id)); });
}
if (raven.gateway.channelUpdate !== undefined) {
  raven.on(raven.gateway.channelUpdate, (ch) => { if (ch && ch.id) { if (ch.nsfw) nsfwChannels.add(String(ch.id)); else nsfwChannels.delete(String(ch.id)); } });
}
raven.ui.addMessageAccessory({ priority: 50, render: (context) => {
  const chId = context && (context.channelId || (context.message && context.message.channel_id));
  const msg = context && context.message;
  if (!chId || !nsfwChannels.has(String(chId))) return null;
  if (!msg || !Array.isArray(msg.attachments) || msg.attachments.length === 0) return null;
  return { text: "NSFW attachment", color: 0xFFF0B232 };
}});

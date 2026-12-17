// @description Unlocks stream quality and sends custom emojis or stickers as links
// @version 0.1.0
// @author Raven
// @permissions messages
// @platform desktop
// @enabled false

raven.ui.unlockStreamQuality();
raven.messages.onEmojiPick(() => {});
raven.messages.onStickerPick((id, ctx) => {
  if (ctx && typeof ctx.reply === "function") {
    ctx.reply(`https://media.discordapp.net/stickers/${id}.png?size=160`);
  }
  return false;
});

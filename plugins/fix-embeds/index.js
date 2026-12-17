// @description Rewrites X, TikTok, and Instagram links for reliable embeds
// @version 0.1.0
// @author Raven
// @permissions messages
// @platform desktop
// @enabled false

const rewrites = [
  [/https?:\/\/(?:www\.)?(?:twitter|x)\.com\//gi, "https://fxtwitter.com/"],
  [/https?:\/\/(?:www\.)?tiktok\.com\//gi, "https://vxtiktok.com/"],
  [/https?:\/\/(?:www\.)?instagram\.com\//gi, "https://ddinstagram.com/"]
];
raven.messages.onSend((content) => {
  let next = String(content || "");
  for (const [pattern, replacement] of rewrites) {
    next = next.replace(pattern, replacement);
  }
  return next;
});

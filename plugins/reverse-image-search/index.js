// @description Opens a message image in a selected reverse image search engine
// @version 0.1.0
// @author Raven
// @permissions http
// @platform desktop
// @enabled false

const ENGINES = [
  ["Google Lens", "https://lens.google.com/uploadbyurl?url="],
  ["Bing Visual Search", "https://www.bing.com/images/search?view=detailv2&iss=sbi&q=imgurl:"],
  ["TinEye", "https://www.tineye.com/search?url="],
  ["Yandex Images", "https://yandex.com/images/search?rpt=imageview&url="],
  ["SauceNAO", "https://saucenao.com/search.php?url="],
];

function imageUrls(message) {
  if (!message) return [];
  const candidates = [];
  for (const attachment of message.attachments || []) {
    if (attachment.content_type?.startsWith("image/")) candidates.push(attachment.url);
  }
  for (const embed of message.embeds || []) {
    if (embed.image?.url) candidates.push(embed.image.url);
    if (embed.thumbnail?.url) candidates.push(embed.thumbnail.url);
  }

  const unique = [];
  for (const candidate of candidates) {
    if (typeof candidate !== "string") continue;
    const url = candidate.trim();
    const authority = url.match(/^https:\/\/([^/?#\s]+)(?:[/?#]|$)/i)?.[1];
    if (!authority || authority.includes("@")) continue;
    if (/[\u0000-\u0020<>"`]/.test(url)) continue;
    if (!unique.includes(url)) unique.push(url);
    if (unique.length >= 5) break;
  }
  return unique;
}

function openSearch(context, baseUrl) {
  const image = imageUrls(context.message)[0];
  if (!image) {
    raven.ui.toast("No image URL is available in this cached message.");
    return;
  }
  if (typeof raven.ui.openUrl !== "function") {
    raven.ui.toast("This Phoenix build cannot open external links from plugins.");
    return;
  }
  try {
    raven.ui.openUrl(baseUrl + encodeURIComponent(image));
  } catch (error) {
    raven.log.warn("Could not open the reverse image search", String(error));
    raven.ui.toast("Could not open the image search.");
  }
}

raven.ui.addMessageAction({
  label: "Search image",
  visible: (context) => imageUrls(context.message).length > 0,
  children: ENGINES.map(([label, baseUrl]) => ({
    label,
    onPress: (context) => openSearch(context, baseUrl),
  })),
});

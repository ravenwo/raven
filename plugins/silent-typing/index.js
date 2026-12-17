// @description Suppresses outgoing typing indicators
// @version 0.1.0
// @author Raven
// @permissions discord
// @platform desktop,mobile
// @enabled false

const settings = raven.settings.define({
  allowChannels: {
    type: "text",
    title: "Channels that may show typing",
    description: "One channel ID per line. All other typing indicators are blocked while this module is enabled.",
    multiline: true,
    default: "",
  },
});

function allowedChannelIds() {
  return new Set(
    String(settings.allowChannels || "")
      .split(/[\s,]+/)
      .map((id) => id.trim())
      .filter((id) => /^\d{17,20}$/.test(id))
      .slice(0, 200),
  );
}

raven.discord.onRequest(
  { method: "POST", pathPrefix: "/channels/" },
  (request) => {
    const match = request.path.match(/^\/channels\/(\d+)\/typing$/);
    if (!match) return;
    if (allowedChannelIds().has(match[1])) return;
    return false;
  },
);

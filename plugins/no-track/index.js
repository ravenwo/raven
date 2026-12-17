// @description Blocks selected analytics and client metrics requests
// @version 0.1.0
// @author Raven
// @permissions discord
// @platform desktop

const settings = raven.settings.define({
  blockScience: {
    type: "switch",
    title: "Block analytics events",
    default: true,
  },
  blockMetrics: {
    type: "switch",
    title: "Block client metrics",
    default: true,
  },
});

raven.discord.onRequest(
  { method: "POST", pathPrefix: "/science" },
  () => (settings.blockScience ? false : undefined),
);

raven.discord.onRequest(
  { method: "POST", pathPrefix: "/metrics/v2" },
  () => (settings.blockMetrics ? false : undefined),
);

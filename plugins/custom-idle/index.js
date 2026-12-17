// @description Forces outgoing idle status updates to online while enabled
// @version 0.1.0
// @author Raven
// @permissions gateway-send
// @platform desktop
// @enabled false

const settings = raven.settings.define({
  preventIdle: {
    type: "switch",
    title: "Force idle updates to online",
    description: "Phoenix does not identify automatic versus manual idle updates here.",
    default: true,
  },
});

raven.gateway.onSend(3, (payload) => {
  if (!payload || typeof payload !== "object") return;
  if (!settings.preventIdle || payload.status !== "idle") return;
  return { ...payload, status: "online", since: null };
});

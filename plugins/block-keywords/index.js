// @description Hides incoming messages matching configured keywords
// @version 0.1.0
// @author Raven
// @permissions gateway rewrite
// @platform desktop
// @enabled false

const settings = raven.settings.define({
  keywords: {
    type: "text",
    title: "Blocked keywords",
    description: "Comma-separated keywords to hide from incoming messages",
    default: "",
  },
});
function terms() {
  return String(settings.keywords || "").split(",").map((s) => s.trim().toLowerCase()).filter(Boolean);
}
if (raven.gateway.messageCreate !== undefined) {
  raven.hook(raven.gateway.messageCreate, {
    before: (payload) => {
      const list = terms();
      if (!list.length || !payload || typeof payload.content !== "string") return;
      const lower = payload.content.toLowerCase();
      if (list.some((term) => lower.includes(term))) {
        return false;
      }
    },
  });
}

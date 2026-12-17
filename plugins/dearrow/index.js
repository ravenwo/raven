// @description Shows DeArrow crowdsourced titles for YouTube links in chat
// @version 0.1.0
// @author Raven
// @permissions http
// @platform desktop
// @enabled false

const cache = new Map();
function extractVideoId(text) {
  const m = String(text || "").match(/(?:youtube\.com\/watch\?v=|youtu\.be\/)([A-Za-z0-9_-]{11})/);
  return m ? m[1] : null;
}
raven.ui.addMessageAccessory({ priority: 40, render: (context) => {
  const id = extractVideoId(context && context.message && context.message.content);
  if (!id) return null;
  if (!cache.has(id)) {
    cache.set(id, null);
    raven.fetch(`https://sponsor.ajay.app/api/branding?videoID=${id}`).then((res) => {
      if (res && res.status === 200) {
        const data = JSON.parse(res.body);
        const title = data && Array.isArray(data.titles) && data.titles[0] && data.titles[0].title;
        if (title) cache.set(id, String(title));
      }
    }).catch(() => {});
  }
  const title = cache.get(id);
  return title ? { text: `DeArrow: ${title}`, color: 0xFF7CB0FF } : null;
}});

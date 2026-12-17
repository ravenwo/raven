// @description Translates messages on demand from the message menu
// @version 0.1.0
// @author Raven
// @permissions http
// @platform desktop
// @enabled false

const settings = raven.settings.define({
  target: {
    type: "text",
    title: "Target language code",
    description: "Language code to translate messages into (e.g. en, es, fr, de, ja)",
    default: "en",
  },
});
raven.ui.addMessageAction({
  label: "Translate Message",
  priority: 25,
  onPress: (msg) => {
    const text = String((msg && msg.content) || "").trim();
    if (!text) {
      raven.ui.toast("Message has no text to translate.");
      return;
    }
    const lang = encodeURIComponent(String(settings.target || "en").trim() || "en");
    const url = `https://translate.googleapis.com/translate_a/single?client=gtx&sl=auto&tl=${lang}&dt=t&q=${encodeURIComponent(text)}`;
    raven.fetch(url).then((res) => {
      if (!res || res.status !== 200) {
        raven.ui.toast("Translation request failed.");
        return;
      }
      const data = JSON.parse(res.body);
      const translated = Array.isArray(data && data[0]) ? data[0].map((part) => (part && part[0]) || "").join("") : "";
      raven.ui.showSheet({ title: "Translated Message", text: translated || "No translation returned." });
    }).catch(() => raven.ui.toast("Translation request failed."));
  }
});

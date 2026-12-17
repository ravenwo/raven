// @description Applies literal text replacement rules before sending
// @version 0.1.0
// @author Raven
// @permissions messages
// @platform desktop
// @enabled false

const settings = raven.settings.define({
  rules: {
    type: "text",
    title: "Replacement rules",
    description: "One literal rule per line: find => replacement",
    multiline: true,
    default: "",
  },
});

function parseRules(source) {
  return source
    .split(/\r?\n/)
    .map((line) => {
      const splitAt = line.indexOf("=>");
      if (splitAt < 0) return null;
      const find = line.slice(0, splitAt);
      const replacement = line.slice(splitAt + 2);
      return find.length ? { find, replacement } : null;
    })
    .filter(Boolean)
    .slice(0, 100);
}

raven.messages.onSend((text) => {
  let output = text;
  for (const rule of parseRules(settings.rules)) {
    output = output.split(rule.find).join(rule.replacement);
  }
  return output === text ? undefined : output;
});

// @description Shows attachment filenames below messages
// @version 0.1.0
// @author Raven
// @permissions
// @platform desktop,mobile
// @enabled false

const MAX_NAMES = 4;
const MAX_NAME_LENGTH = 120;

raven.ui.addMessageAccessory({
  priority: 20,
  render: (context) => {
    const attachments = context.message?.attachments;
    if (!Array.isArray(attachments)) return undefined;

    const names = attachments
      .slice(0, MAX_NAMES)
      .map((attachment) => attachment?.filename)
      .filter((name) => typeof name === "string" && name.length > 0)
      .map((name) => name.slice(0, MAX_NAME_LENGTH));

    if (!names.length) return undefined;
    return names.join(" · ");
  },
});

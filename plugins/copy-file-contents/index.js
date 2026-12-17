// @description Views and copies small text attachments on demand
// @version 0.1.0
// @author Raven
// @permissions http
// @platform desktop
// @enabled false

const MAX_BYTES = 512 * 1024;
const TEXT_EXTENSION = /\.(txt|md|json|log|csv|xml|yaml|yml)$/i;

function isTextAttachment(attachment) {
  return !!attachment &&
    (String(attachment.content_type || "").startsWith("text/") ||
      TEXT_EXTENSION.test(String(attachment.filename || "")));
}

function isTrustedDiscordCdn(url) {
  return /^https:\/\/(cdn\.discordapp\.com|media\.discordapp\.net)\//i.test(url);
}

raven.ui.addMessageAction({
  label: "View text attachment",
  visible: (context) => (context.message?.attachments || []).some(isTextAttachment),
  onPress: async (context) => {
    const attachments = (context.message?.attachments || []).filter(isTextAttachment);
    if (!attachments.length) return;

    let attachment = attachments[0];
    if (attachments.length > 1) {
      const selected = await raven.ui.choose({
        title: "Choose a text attachment",
        options: attachments.map((item) => item.filename),
      });
      if (selected < 0) return;
      attachment = attachments[selected];
    }

    if (!isTrustedDiscordCdn(attachment.url)) {
      raven.ui.toast("This attachment URL is not on a supported Discord CDN host.");
      return;
    }
    if (attachment.size > MAX_BYTES) {
      raven.ui.toast("This file is larger than Raven's 512 KiB limit.");
      return;
    }

    try {
      const response = await raven.fetch(attachment.url);
      if (!response.ok) {
        raven.ui.toast("Could not download the attachment.");
        return;
      }

      const contents = await response.text();
      if (contents.length > MAX_BYTES) {
        raven.ui.toast("This file is larger than Raven's 512 KiB limit.");
        return;
      }

      const action = await raven.ui.showSheet({
        title: attachment.filename,
        text: contents,
        monospace: true,
        options: ["Copy contents"],
      });
      if (action === 0) {
        raven.ui.copy(contents);
        raven.ui.toast("Copied attachment contents.");
      }
    } catch (error) {
      raven.log.warn("Could not read text attachment", String(error));
      raven.ui.toast("Could not read the attachment.");
    }
  },
});

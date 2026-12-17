// @description Double-taps a message to reply or edit
// @version 0.1.0
// @author Raven
// @permissions hooks
// @platform desktop
// @enabled false

const settings = raven.settings.define({
  doubleTapAction: {
    type: "select",
    title: "Double-tap action",
    options: [
      { value: "reply", label: "Reply" },
      { value: "edit", label: "Edit my messages" },
    ],
    default: "reply",
  },
});

raven.ui.onEvent(
  "rowDoubleTap",
  (event) => {
    if (!event.messageId || !event.press) return false;

    const action = settings.doubleTapAction;
    if (action === "edit" && event.message?.author?.id !== event.currentUserId) return false;

    event.press("message.actions." + action);
    return true;
  },
  { intercept: true },
);

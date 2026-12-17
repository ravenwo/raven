// @description Turns off reply mentions for messages you send
// @version 0.1.0
// @author Raven
// @permissions discord
// @platform desktop
// @enabled false

raven.discord.onRequest(
  { method: "POST", pathPrefix: "/channels/", pathSuffix: "/messages" },
  (request) => {
    const body = request.json();
    if (!body || typeof body !== "object" || !body.message_reference) return undefined;

    const allowedMentions = body.allowed_mentions && typeof body.allowed_mentions === "object"
      ? body.allowed_mentions
      : {};
    return {
      body: Object.assign({}, body, {
        allowed_mentions: Object.assign({}, allowedMentions, { replied_user: false }),
      }),
    };
  },
);

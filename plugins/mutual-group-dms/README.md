# Mutual Group DMs

Adds a profile section showing group DMs from the signed-in account's private-channel list that include the viewed user. It performs one request on first use, caches at most 500 channel summaries for five minutes, and clears the data on account switch or unload.

This uses Discord's account-scoped `GET /users/@me/channels` route through the host. It makes no request for the viewed user's private data and does not expose conversations the signed-in account cannot access. Discord may change or restrict the route; failures are logged at debug level and the section is omitted. Off by default; requires `discord`.

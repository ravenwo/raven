# No Blocked Messages

After Raven loads this module's account relationship state, it drops new gateway message-create and edit events from blocked users, optionally from ignored users, and filters those authors from fetched channel message lists. It reads the current account's relationship endpoint and Phoenix's cached relationship rows; all IDs stay in memory and are cleared on account switch or unload.

This does not request or reveal hidden-channel data. It does not rewrite read-state counts, and messages already drawn before the relationship list loads may remain until Phoenix fetches them again. If both relationship sources are unavailable, the feature fails open and does not hide messages. Off by default; requires `discord` and `gateway`.

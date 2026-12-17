# Silent Typing

Drops outgoing `POST /channels/{id}/typing` requests while enabled. You can list up to 200 channel IDs that should continue to advertise typing. This does not hide Phoenix's local typing UI, and it does not affect messages or read receipts.

The module is off by default and requires the `discord` capability. Discord does not document the typing endpoint as a stable plugin API, so the module may need an update if Phoenix changes how it sends typing indicators.

# Valid Reply

When a message is a reply and Phoenix has no cached `referenced_message`, adds a compact local preview of the referenced message below it. Requests use the signed-in account and Discord's normal access checks, are capped at 20 per minute, and results are cached in memory for the module's lifetime (up to 64 targets).

This supplements Phoenix's reply UI; it cannot replace the client's missing-message placeholder or add the original hover behavior. Deleted or inaccessible replies stay unavailable. Off by default; requires `discord`.

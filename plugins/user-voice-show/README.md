# User Voice Show

Adds an “In voice” marker beside users whose voice state Phoenix has delivered to the signed-in account. The marker uses the host's member decoration UI. State is in memory, capped at 10,000 users, refreshed from guild snapshots, and cleared on account switch or unload.

It does not enumerate private channels or request additional voice/member data. The plugin needs the `gateway` capability, is off by default, and requires a Phoenix build that exposes voice-state events and member decorations.

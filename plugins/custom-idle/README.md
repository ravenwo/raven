# Custom Idle

Changes outgoing `idle` presence updates to `online`, while preserving other presence fields. Phoenix does not identify whether an idle update came from its inactivity timer or a manual status choice, so this also overrides manual idle status while enabled. It uses the host's gateway-send hook and is off by default. Phoenix does not expose its inactivity timer, so changing the delay before idling is unavailable. Discord's server remains authoritative for presence.

# Message Latency

Shows an accessory on your own messages when the observed time from the outgoing message request to its gateway echo reaches the configured threshold. It applies only to messages observed while enabled. The plugin keeps bounded, short-lived fingerprints of outgoing text for matching, never the text itself; results and pending matches are in memory and are cleared on account switch or unload.

This is a client round-trip estimate, not a server timing guarantee. Local clock scheduling, connection retries, and duplicate identical messages can affect matching. The module is off by default and needs the `discord` and `gateway` capabilities.

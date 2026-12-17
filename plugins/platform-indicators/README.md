# Platform Indicators

Shows Desktop, Mobile, Web, Embedded, or Console markers beside users, based only on presence data Phoenix has already received. Choose which platforms to show in the module settings. Presence state is held in memory, capped at 5,000 users, and cleared on account switch or unload.

Indicators begin updating after the module is enabled and Phoenix delivers a presence event; the host may not provide an initial snapshot for users already online. The feature makes no extra API requests, is off by default, and needs `gateway` events plus member-decoration support in the active Phoenix build.

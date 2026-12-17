# Clear URLs

Raven's first feature module removes a conservative set of common tracking parameters from links in outgoing messages. Unknown query parameters are preserved.

The plugin's `index.js` contains the transformation and connects it to the host's message-send hook.

The message transformation logic is implemented, but the Raven native plugin runtime is not available yet, so this feature cannot run inside Phoenix in the current bootstrap.

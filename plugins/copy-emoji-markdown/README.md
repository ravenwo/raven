# Copy Emoji Markdown

Adds a message action that lists custom emojis found in the cached message and copies the selected Discord markup (`<:name:id>` or `<a:name:id>`). Duplicate custom emoji markup is listed once, with a cap of 40 choices.

The host does not expose right-click actions on individual emoji, so the action is attached to the message and covers custom emoji markup in its text only. Unicode emoji and emoji found only in embeds are not included. It is off by default and reads only the message Phoenix already has cached.

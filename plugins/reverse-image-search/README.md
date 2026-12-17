# Reverse Image Search

Adds a message menu with Google Lens, Bing Visual Search, TinEye, Yandex Images, and SauceNAO for HTTPS images in the cached message's attachments or embeds. It searches the first image URL, supports up to five discovered candidates for eligibility, and does not fetch image data itself.

Choosing an engine sends that image URL to the selected external service. The action is user initiated, the plugin is off by default, and it needs the host's `http` capability to open external links. Standalone image-viewer context menus are not exposed by the current host API.

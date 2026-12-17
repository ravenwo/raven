# Message Click Actions

Lets the user choose whether double-tapping a message opens reply or edit. Edit only runs for the signed-in user's own messages. It uses the Phoenix view-event hook, so the plugin requests the host's higher-privilege `hooks` capability.

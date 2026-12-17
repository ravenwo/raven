# Call Timer

Shows how long the signed-in user has been in the current voice channel in Phoenix's account panel. It observes the user's own gateway voice-state updates and only tracks elapsed time locally. It does not control the call.

The timer starts from the first voice-state event seen after the plugin loads, so it cannot recover time from a call that was already active. It is off by default, desktop-only, and needs `discord` and `gateway` capabilities plus Phoenix voice-state and account-panel support.

Raven for Discord Phoenix on macOS
==================================

Raven adds WebAssembly plugins, CSS themes (including Liquid Glass) and a
settings window to Discord Phoenix. Raven.app is a copy of your installed
Discord Phoenix.app that loads Raven's loader; Discord Phoenix itself is not
changed.


Install
-------

1. Install and sign in to Discord Phoenix (the Rust-based client).
2. Open Raven.dmg and double-click "Install Raven.command".
3. Follow the prompts. The installer asks before it changes anything.

Raven.app is installed to /Applications when that folder is writable, or to
~/Applications otherwise. Open Raven.app (not Discord Phoenix) to start
Discord with Raven. You can add Raven.app to the Dock and turn on "Start
Raven at login" in Raven Settings.

If macOS blocks the downloaded installer, right-click "Install Raven.command"
and choose Open, or run it from Terminal:

    sh "/Volumes/Raven/raven-macos.sh"


What the installer puts where
-----------------------------

  /Applications/Raven.app (or ~/Applications/Raven.app)
      The Discord Phoenix copy that loads Raven. Its Info.plist LSEnvironment
      sets DYLD_INSERT_LIBRARIES to the loader; it is ad-hoc signed so dyld
      accepts the loader.
  ~/Library/Application Support/Raven/libraven_loader.dylib
      The loader, matched to this Mac's architecture (Apple silicon or Intel).
  ~/Library/Application Support/Raven/version
      The installed version, read by Raven's in-app updates.
  ~/Library/Application Support/libdiscord/raven/plugins
      The bundled plugins (when the installer includes them).
  ~/Library/Application Support/libdiscord/raven/themes
      Liquid Glass, as liquid-glass.theme.css.

The loader, Raven.app and the bundled plugins can be updated from inside
Raven (Updater tab). macOS may ask you to confirm the ad-hoc signature when
Raven.app is replaced.


The Liquid Glass theme
----------------------

Liquid Glass is installed as a theme file. Turn it on in Discord: User
Settings > Raven Settings > Themes > Liquid Glass. It follows Discord's dark
and light appearance: translucent glass surfaces with bright hairline edges
and large rounded corners over an opaque blue backdrop.


Uninstall
---------

Run the installer from Terminal with --uninstall:

    sh "/Volumes/Raven/raven-macos.sh" --uninstall

You can also run raven-macos.sh --uninstall from any folder where you kept a
copy of it. It removes Raven.app and ~/Library/Application Support/Raven.
Discord Phoenix and your Raven plugins and themes are left where they are.


Notes
-----

- Raven needs macOS 13 or newer on Apple silicon or Intel.
- Raven is not affiliated with Discord Inc.
- License: EUPL-1.2 (see LICENSE in this disk image).

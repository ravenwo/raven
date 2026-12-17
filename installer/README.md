# Windows installation

Build the package with `powershell -File installer\build-windows.ps1`. It contains `RavenInstaller.exe`, `raven.exe`, `raven_loader.dll`, and the bundled Raven plugins.

Run `RavenInstaller.exe` to choose **Install / Update Raven** or **Uninstall Raven**. It validates the newest installed Phoenix build before changing shortcuts or profile files and reports unsupported builds in its status screen. On a supported build, it copies Raven into `%LOCALAPPDATA%\Raven\versions`, creates `Start menu > Raven > Discord Phoenix`, and redirects matching per-user Phoenix `.lnk` shortcuts on the Start menu, Desktop, and pinned taskbar. Raven stores byte-for-byte backups and restores them on uninstall if the shortcuts still point to Raven. The bootstrap starts Phoenix suspended, loads `raven_loader.dll` into that Phoenix process, then exits; Raven's runtime and settings UI run inside Phoenix.

The installer does not change Phoenix binaries, certificates, registry entries, or account data. It changes only matching per-user shortcuts. Raven plugin settings and Phoenix account data remain in Phoenix's data directory.

Phoenix has no supported public native plugin loader. Directly starting `Discord.exe` does not load Raven, and Phoenix does not load a Raven DLL planted beside its executable. Existing per-user shortcuts route through Raven's validated in-process bootstrap; direct executable launches, protocol handlers, and system-wide shortcuts still bypass Raven because intercepting those would require a global process hook or Phoenix binary modification. Raven refuses to inject into unverified builds and offers to start them without Raven.

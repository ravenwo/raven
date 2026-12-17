# Windows Bootstrap Flow

`RavenBootstrap.exe` is a short-lived GUI-less launcher:

1. Reads the installation config (`install.conf`) and locates the supported Discord Phoenix executable.
2. Starts Phoenix with `raven_loader.dll` injected.
3. Exits immediately once Phoenix is running, leaving no Raven window, overlay, or background service.

If Phoenix updates to an unsupported build, `raven-loader` aborts injection safely instead of forcing incompatible hooks or patching Phoenix binaries.

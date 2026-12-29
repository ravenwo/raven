The patcher's signing identity. Keep these: every patched APK must be signed by them to install
over an earlier one.

- `raven.pk8`, `raven.der`: Raven's key (`CN=Raven`), the one APKs are signed with.
- APKs carry v2 and v3 signatures with Raven's key, so they install on Android 7+.

The key is public: it only keeps patched installs updatable, it does not vouch for anything.

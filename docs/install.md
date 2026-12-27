# Install on Windows

No administrator rights are needed. The app is installed in `%LOCALAPPDATA%\vibeHarness`.

## Get the installer

**From GitHub:** Actions → Installer → Run workflow. When it ends, download `vibeharness-installer`. It is kept for 7 days. Compare the file with the SHA-256 in the run's summary:

```powershell
Get-FileHash .\vibeHarness_0.1.0_x64-setup.exe
```

**Built on this computer**, after the setup in the [README](../README.md):

```powershell
npm --prefix ui ci
cd app
..\ui\node_modules\.bin\tauri build
```

The installer is in `target\release\bundle\nsis`.

## Windows warnings

The installer has no code-signing certificate, so Windows may show a warning for a downloaded file, and Smart App Control may block it.

## Update and uninstall

- Update: run the new installer over the old version.
- Uninstall: Windows Settings → Apps. The data stays in `%LOCALAPPDATA%\com.vibeharness.desktop` unless you choose to delete it.

## Checks on the user's computer

Pending: install, open, close, open twice and uninstall. Record here any warning and whether Smart App Control is on.

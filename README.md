<p align="center"><img src="docs/images/banner.svg" width="100%" alt="Rusty Signal: Watch a region of your screen for a change"></p>
<h1 align="center"><img src="docs/images/icon.svg" width="40" height="40" align="middle" alt=""> Rusty Signal</h1>
<p align="center">
  <a href="https://github.com/rusty-win-tools/Signal/actions/workflows/windows.yml"><img src="https://github.com/rusty-win-tools/Signal/actions/workflows/windows.yml/badge.svg?branch=main" alt="Windows CI and release"></a>
  <a href="https://github.com/rusty-win-tools/Signal/actions/workflows/security.yml"><img src="https://github.com/rusty-win-tools/Signal/actions/workflows/security.yml/badge.svg?branch=main" alt="Repository security"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue" alt="MIT license"></a>
</p>
<p align="center"><a href="#windows-downloads">Install</a> &middot; <a href="#start-a-watch">Start a watch</a> &middot; <a href="#privacy-and-limits">Privacy</a> &middot; <a href="#local-build">Build</a> &middot; <a href="https://github.com/rusty-win-tools/Signal/blob/main/docs/images/icon.ico?raw=true">Windows icon</a></p>

Watch one visible rectangle of your Windows desktop and get a local alert when something changes. Signal never uploads screenshots and does not need a browser extension, cloud account or background service.

## Windows downloads

Choose the download that matches **Settings > System > About > System type**. No GitHub account is required.

| Your PC | Installer | Portable |
| --- | --- | --- |
| Intel or AMD (x64) | [Install x64](https://github.com/rusty-win-tools/Signal/releases/latest/download/Signal-windows-x64.msi) | [x64 ZIP](https://github.com/rusty-win-tools/Signal/releases/latest/download/Signal-windows-x64.zip) |
| Windows on Arm (ARM64) | [Install ARM64](https://github.com/rusty-win-tools/Signal/releases/latest/download/Signal-windows-arm64.msi) | [ARM64 ZIP](https://github.com/rusty-win-tools/Signal/releases/latest/download/Signal-windows-arm64.zip) |

- **Installer:** Close the app before updating. Run the MSI, then open **Rusty Signal** from Start. It installs for your account only. Uninstall in **Settings > Apps** without removing your data or portable copies.
- **Portable:** Extract the **entire ZIP** into a new folder and run `Signal.exe`. Keep `rusty-signal-engine.exe`, the runtime, resources and subfolders together.

Both formats contain the WinUI 3 app, its local Rust engine, .NET and the Windows App SDK.
`Signal.exe` alone is not a portable copy. To check the download in PowerShell, run
`Get-FileHash .\Signal-windows-x64.msi -Algorithm SHA256`, replacing the filename with your MSI or ZIP.
Compare the hash with the entry in [SHA256SUMS.txt](https://github.com/rusty-win-tools/Signal/releases/latest/download/SHA256SUMS.txt) from the same release.

## Start a watch

1. Make the target visible. Choose **Pick region** (`Ctrl+R`), then drag around it on one display. `Esc` or right-click cancels. The picker draws an overlay; it does not read the screen.
2. Review the rectangle and check **Allow local capture of this region for this session**. Select a rule. **Preview once** minimizes Signal, takes one sample and restores the window without alerting.
3. Set the check interval, consecutive confirmations and cooldown. Choose **Start watch** (`Ctrl+Enter`). By default Signal minimizes so it will not cover the target.
4. **Pause watch** stops sampling. `Ctrl+Alt+P` also brings Signal back and pauses while the global shortcut is available. Otherwise reopen it from the taskbar. Resuming creates a fresh baseline. `Ctrl+B` toggles the navigation rail.

| Rule | What triggers an alert |
| --- | --- |
| Image changes | At least the configured percentage of pixels differs from the initial image or last alert by more than 24 in any RGB channel. |
| Text changes | Repeated readings of new, nonblank text. Case and whitespace are ignored. |
| Text appears | A chosen phrase is visible, for example **Add to cart**. |
| Number falls below | One readable number is strictly below the limit. For a $500 alert, select only the price and enter `500`. Both `1,234.56` and `1.234,56` are supported; avoid multiple amounts, space-separated thousands or unusual number formats. |
| Color or button appears | Enough pixels match the chosen RGB color within the per-channel tolerance. Click a preview pixel to sample the enabled button color. For an unlabelled progress bar, crop its inner track and set the fill-color area to about 98%. |
| Progress completes | The first visible percentage reaches 100%, or the selected label reads **Done**, **Complete**, **Completed** or **Finished**. |

Presence, price, color and completion rules can fire if already true when started. They rearm only after consecutive nonmatches. A condition still present at the end of a cooldown can trigger then. The interval is the wait **between** completed checks; OCR processing adds time. Brief changes can be missed.

Signal requests a Windows notification, flashes the taskbar and optionally plays a Windows sound. Windows can suppress notifications or sounds. The **Alerts** page retains up to 50 events in memory. Right-click an alert or recognized text to copy it.

## Privacy and limits

- The rectangle is fixed in physical screen coordinates, not tied to a window. Moving, covering or scrolling the target changes what is read. Signal suspends checks if its own window overlaps the region; minimize or move it. Use a fresh region after display changes. Protected or locked content may be unavailable or black.
- Choosing another region requires new consent. Unchecking consent while paused discards the preview. **Privacy → Forget watch & readings** stops the watch and, after confirmation, removes the rule, region, consent, preview and alert history. Closing the app stops capture. No automatic restart.
- Pixels and recognized text are processed in memory. Appearance settings, optional update settings and an app lock are stored by Signal. Windows may retain generic rule notifications, and content you explicitly copy goes to the Windows clipboard.
- Image and color rules need no OCR. Text, price and completion use offline **Windows.Media.Ocr**. If unavailable, install OCR for your language in **Settings → Time & language → Language options**, then restart. OCR can misread text, especially small or low-contrast labels. This is a visual aid, not a guarantee of availability or a safety-critical alarm.

## App updates

**App updates > Check for updates** compares this copy with the latest stable release on GitHub.
Turn on **Check automatically** for daily checks while the app is open and an in-app notice for each new version.
Checks are optional and off by default. They request only this app's public release address, never upload
your files or install anything. Check preferences and results are saved locally.

## Worksets and offline guide

Open **Worksets** from the sidebar or press **Ctrl+Alt+J**. Search page names,
saved worksets and the built-in guide. Press Enter to open the first matching page.
Choose **Build**, add pages in the order you use them, rearrange the steps and
save a named workset. Reopen it under **Saved** and choose a step to go there.
Press **Ctrl+Alt+J** again to pick up at the next step. A step changes the view;
it never automatically runs a command. Up to 24 worksets are stored locally in
`worksets.txt` alongside appearance settings.

## WinUI 3 and local builds

The Windows downloads use WinUI 3 and a local Rust engine. Settings and
Worksets live in `%LOCALAPPDATA%\Rusty\Signal.WinUI`, separate from the classic app.

For a framework-dependent build, use the .NET 10 SDK, Windows App Runtime 2, stable Rust
for MSVC, Visual C++ tools and the Windows SDK:

```powershell
dotnet build .\winui\RustySignal.csproj -c Release -r win-x64 -p:Platform=x64
cargo test --locked --release --manifest-path .\winui\engine\Cargo.toml
```

Open `Signal.exe` in the build output. Keep `rusty-signal-engine.exe` and
the other output files beside it. Press **Ctrl+Alt+J** for Worksets and help.

For a self-contained build, run `.\release.ps1` from the repository root.
It checks the Rust engine, publishes the WinUI project and verifies the ZIP
under `dist`. The root Cargo project also contains the classic interface.
GitHub Actions builds x64 and ARM64, checks the installers against the ZIPs,
and publishes both formats and checksums only for the PR merge at the tip of `main`.

## Local build

Use stable Rust MSVC, Visual Studio C++ build tools and a Windows SDK with `rc.exe`. All application code and the `pulse_ui` shell are in this repository.

```powershell
.\release.ps1
cargo test --locked
cargo test --locked -- --include-ignored
```

The optional native OCR test requires an en-US OCR language pack and draws a synthetic price using the Windows Arial font. Tests never sample your desktop.

### Build the Windows installer

From the repository root in PowerShell 7.3 or later, with the .NET 10 SDK:

```powershell
.\release.ps1 -Architecture x64
.\installer\build.ps1 -Architecture x64
```

Use `arm64` in both commands for Windows on Arm. The installer script restores WiX 5.0.2
in a temporary folder and checks every installed file against the ZIP before writing
the MSI to `dist`.

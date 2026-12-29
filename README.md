# Rusty Signal

![Rusty Signal](docs/images/banner.svg)

Watch one visible rectangle of your Windows desktop and get a local alert when something changes. Signal never uploads screenshots and does not need a browser extension, cloud account or background service.

[Download the latest release](https://github.com/rusty-win-tools/Signal/releases/latest) for Windows x64 or ARM64. Extract the ZIP and open **Signal.exe**.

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
- Pixels and recognized text are processed in memory. Only appearance settings and an app lock are stored by Signal. Windows may retain generic rule notifications, and content you explicitly copy goes to the Windows clipboard.
- Image and color rules need no OCR. Text, price and completion use offline **Windows.Media.Ocr**. If unavailable, install OCR for your language in **Settings → Time & language → Language options**, then restart. OCR can misread text, especially small or low-contrast labels. This is a visual aid, not a guarantee of availability or a safety-critical alarm.

## Local build

Use stable Rust MSVC, Visual Studio C++ build tools and a Windows SDK with `rc.exe`. All application code and the `pulse_ui` shell are in this repository.

```powershell
.\release.ps1
cargo test --locked
cargo test --locked -- --include-ignored
```

The optional native OCR test requires an en-US OCR language pack and draws a synthetic price using the Windows Arial font. Tests never sample your desktop.

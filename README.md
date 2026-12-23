<img src="assets/displayrig.png" width="64" height="64" alt="">

# DisplayRig

DisplayRig is a Windows system tray app for **switching between saved display profiles** and **adjusting monitor brightness**. Save one layout for your desk monitors and another for your TV, then switch between them with a keyboard shortcut.

[Download from Microsoft Store](https://apps.microsoft.com/detail/9p0vgmpcnxvk) · [Windows x64 installer](https://github.com/bmrc01/DisplayRig/releases/latest) · [Watch the 15-second demo](assets/displayrig-demo.mp4)

![DisplayRig shows brightness controls for two monitors and the active Desk profile. The profile switcher highlights TV.](assets/displayrig-screens.png)

[Privacy policy](PRIVACY.md) · Analytics and diagnostics sharing is optional and off by default.

## Download

Download the latest Windows x64 installer from the [Releases page](https://github.com/bmrc01/DisplayRig/releases/latest) or get DisplayRig from the Microsoft Store:

<a href="https://apps.microsoft.com/detail/9p0vgmpcnxvk">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://get.microsoft.com/images/en-us%20light.svg" />
    <source media="(prefers-color-scheme: light)" srcset="https://get.microsoft.com/images/en-us%20dark.svg" />
    <img src="https://get.microsoft.com/images/en-us%20dark.svg" width="161" alt="Get it from Microsoft" />
  </picture>
</a>

The GitHub installer is unsigned, so Windows may show a SmartScreen warning.

## How to switch display profiles on Windows

1. Open **Display settings → New profile**. Choose and arrange your desk monitors, then save the layout as **Desk**.
2. Create another profile with just the TV enabled, then save it as **TV**.
3. Press **Ctrl + Alt + Shift + P** to open the profile picker. Keep the modifier keys held, press **P** again to cycle, then release to apply. Press **Esc** to cancel.

You can also pick a profile from the app or the system tray. Profiles that need a disconnected screen are unavailable until it reconnects.

### How do I switch HDR with a profile?

Select a display in the profile editor and set **HDR** to **On**, **Off**, or **Leave unchanged**. For example, save a gaming profile with HDR on and a desktop profile with HDR off. New and existing profiles leave HDR unchanged by default.

The HDR control appears for supported displays. For an inactive display, DisplayRig checks support after activating it. If Windows cannot apply the requested HDR mode, DisplayRig attempts to restore the previous settings.

### What happens if a display layout doesn't work?

When applying a profile with confirmation, you have 15 seconds to keep the new layout. If you don't confirm, DisplayRig restores the previous layout. A shortcut assigned directly to a profile applies it immediately without confirmation.

## How to adjust monitor brightness from the system tray

Click the DisplayRig icon and move a monitor's brightness slider. If you don't see the icon, open **Show hidden icons** next to the Windows clock. You can also use **Ctrl + Alt + Shift + ↑ / ↓** to raise or lower brightness. Change the default keys under **Shortcuts**.

### How do I adjust SDR brightness with HDR on?

On **Home**, turn on **Use HDR** for a supported monitor, then adjust **SDR content brightness** for desktop apps and other SDR content. In the tray flyout, click **HDR** beside the monitor name and use the **SDR** slider. The sun icon marks the separate hardware brightness slider when available.

### Why is brightness unavailable for my external monitor?

External monitor hardware brightness requires **DDC/CI** support. Turn it on in the monitor's own settings menu, then select **Refresh** in DisplayRig if the slider is still unavailable. DisplayRig uses Windows for HDR and SDR content brightness, so both can work without DDC/CI.

<details>
<summary>Profile editor, keyboard controls, and JSON import/export</summary>

- In the editor, press **Enter** to select a focused display, **Shift + arrow keys** to move it, or **Shift + F10** for display options. The profile thumbnail highlights the primary display.
- Use **…**, right-click, or **Shift + F10** on a saved profile to move, duplicate, or delete it. The order also applies to the tray and picker. Duplicates do not inherit shortcuts, and deleting a profile does not change the active display layout.
- Go to **Settings → Display profiles** to export layouts to JSON or import them as new profiles. Name conflicts create numbered copies. Shortcuts stay local. Imported layouts may need edits on another PC because they reference the original Windows display IDs.

</details>

## For developers

DisplayRig is built in Rust with [Fluent GPUI](crates/fluent-gpui). Small and blazingly fast, as tradition demands.

### Build from source

On Windows, install [Rust](https://rustup.rs/), the MSVC C++ build tools, and the Windows SDK. Run `cargo build --release --locked`, then open `target/release/displayrig.exe`.

### Test diagnostics locally

Run `cargo run --locked -- --settings-preview` and open **Diagnostics & feedback**. Turn on **Diagnostic data** and look for `[local only] analytics_enabled` in the terminal. Reopen the preview to verify that `app_started` uses the same random ID. Turn sharing off and back on to get a new ID. Use **Save** or **Create package** to check the local report.

Run `cargo run --locked -- --welcome-preview` to test onboarding or add `--consent-only` after `--welcome-preview` to see the shorter prompt for existing installations. The debug previews share a separate consent file in `%LOCALAPPDATA%\DisplayRig\preview`. They print events locally without starting PostHog or the remote log exporter.

### Check the interface

Run `cargo run --locked --features visual-tests -- --fluent-smoke` on Windows to exercise navigation and capture the Home, Shortcuts and Settings pages in hidden windows. The fixtures use simulated monitors and write compact dark and regular light PNGs to the build directory. The visual test feature is optional.

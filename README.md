<img src="assets/displayrig.png" width="64" height="64" alt="">

# DisplayRig

DisplayRig is a **Windows 11** system tray app for **switching between saved display profiles**, **adjusting per-monitor brightness**, and **controlling HDR**. Save one layout for your desk monitors and another for your TV, then switch between them with a keyboard shortcut.

[Download from Microsoft Store](https://apps.microsoft.com/detail/9p0vgmpcnxvk) · [Windows x64 installer](https://github.com/bmrc01/DisplayRig/releases/latest)

![DisplayRig shows brightness controls for two monitors and the active Desk profile. The profile switcher highlights TV.](assets/displayrig-screens.png)

Requires Windows 11 (x64). [Privacy policy](PRIVACY.md) — analytics and diagnostics sharing is optional and off by default.

## Download

Get DisplayRig from the Microsoft Store for automatic updates, or download the latest Windows x64 installer from the [Releases page](https://github.com/bmrc01/DisplayRig/releases/latest):

<a href="https://apps.microsoft.com/detail/9p0vgmpcnxvk">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://get.microsoft.com/images/en-us%20light.svg" />
    <source media="(prefers-color-scheme: light)" srcset="https://get.microsoft.com/images/en-us%20dark.svg" />
    <img src="https://get.microsoft.com/images/en-us%20dark.svg" width="161" alt="Get it from Microsoft" />
  </picture>
</a>

The GitHub installer is unsigned, so Windows may show a SmartScreen warning.

## Display profiles

1. Open **Display settings → New profile**. Choose which screens are active, arrange them, pick your main display, and save the layout as **Desk**.
2. Create another profile with just the TV enabled and save it as **TV**.
3. Press **Ctrl + Alt + Shift + P** to open the profile picker. Keep the modifier keys held, press **P** again to cycle, then release to apply. Press **Esc** to cancel.

You can also switch profiles from the app or by right-clicking the system tray icon. Double-click the tray icon to open DisplayRig. Profiles that need a disconnected screen stay unavailable until it reconnects.

### Switch HDR with a profile

Select a display in the profile editor and set **HDR** to **On**, **Off**, or **Leave unchanged** (the default). For example, save a gaming profile with HDR on and a work profile with HDR off.

The HDR option appears for supported displays. For an inactive display, DisplayRig checks support after activating it. If Windows cannot apply the requested HDR state, DisplayRig attempts to restore the previous settings.

### Safe layout confirmation

When applying a profile with confirmation, you have 15 seconds to keep the new layout. If you don't confirm, DisplayRig restores the previous layout automatically. A shortcut assigned directly to a profile applies it immediately without confirmation.

## Brightness, HDR, and monitor power

Click the DisplayRig icon in the system tray to adjust brightness per monitor, toggle **HDR**, or turn off individual monitors or all active screens at once. If you don't see the icon, open **Show hidden icons** next to the Windows clock.

You can also press **Ctrl + Alt + Shift + ↑ / ↓** to adjust brightness with a compact on-screen indicator (configurable under **Settings** and **Shortcuts**), and optionally restore your last saved per-monitor brightness automatically on startup.

### Adjust SDR brightness with HDR on

On **Home**, turn on **Use HDR** for a supported monitor, then adjust **SDR content brightness** for desktop apps and everyday content. In the tray flyout, click **HDR** beside the monitor name to use the separate **SDR** slider. The sun icon marks the hardware brightness slider when available.

### Why is brightness unavailable for my external monitor?

External monitor hardware brightness and power-off commands require **DDC/CI** support. Enable DDC/CI in the monitor's on-screen menu, then select **Refresh** in DisplayRig if the slider is still unavailable. HDR and SDR content brightness use Windows controls and work without DDC/CI.

<details>
<summary>Profile editor, keyboard controls, and JSON import/export</summary>

- In the editor, press **Enter** to select a focused display, **Shift + arrow keys** to move it, or **Shift + F10** for display options. Press **Alt + Left** or use the Back button to return. The profile thumbnail highlights the primary display.
- Use **…**, right-click, or **Shift + F10** on a saved profile to move, duplicate, or delete it. The order also applies to the tray menu and profile picker. Duplicates do not inherit shortcuts, and deleting a profile does not change the active display layout.
- Go to **Settings → Display profiles** to export layouts to JSON or import them as new profiles. Name conflicts create numbered copies. Shortcuts stay local. Imported layouts may need edits on another PC because they reference the original Windows display IDs.

</details>

## Building from source

DisplayRig is written in Rust with [Fluent GPUI](crates/fluent-gpui) — a native Windows 11 Fluent UI layer built on GPUI without the Windows App SDK.

On Windows, install [Rust](https://rustup.rs/), the MSVC C++ build tools, and the Windows SDK, then run:

```powershell
cargo build --release --locked
```

The compiled executable is written to `target\release\displayrig.exe`. For local preview flags, diagnostics testing, and visual smoke tests, see [CONTRIBUTING.md](CONTRIBUTING.md).

## License

DisplayRig is licensed under the [MIT License](LICENSE).

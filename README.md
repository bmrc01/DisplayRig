<img src="assets/displayrig.png" width="64" height="64" alt="">

# DisplayRig

A small, blazingly fast Windows tray app for adjusting monitor brightness and switching between saved display layouts.

![DisplayRig showing display profiles, tray brightness controls, and keyboard shortcuts](assets/displayrig-screens.png)

[Watch the 15-second demo](assets/displayrig-demo.mp4)

## Install

[Download the Windows x64 installer](https://github.com/bmrc01/displayrig/releases/latest). The installer is unsigned, so Windows may show a warning.

Click the tray icon to adjust brightness. If the icon is hidden, open the tray overflow. For external monitors, enable DDC/CI in the monitor menu.

## Display profiles

Open **Display settings → New profile**, choose and arrange your screens, then save. Apply a profile from the app, tray or picker. Confirm within 15 seconds to keep the layout, or let DisplayRig restore the previous one.

| Default shortcut | Action |
| --- | --- |
| Ctrl + Alt + Shift + P | Open the picker. Press P again to cycle, release the modifiers to apply, or press Esc to cancel. |
| Ctrl + Alt + Shift + ↑ / ↓ | Raise or lower brightness. |

Customize these keys under **Shortcuts**. A shortcut assigned directly to a profile applies it immediately without confirmation.

In the editor, focus a display and press **Enter** to select it, **Shift + arrow keys** to move it, or **Shift + F10** for display options.

The profile thumbnail highlights the primary display. Profiles that need a disconnected display are unavailable until it reconnects. Use **…**, right-click or press **Shift + F10** on a profile to move, duplicate or delete it. The order also applies to the tray and picker. Duplicates have no shortcut. Deleting a profile leaves your current display settings unchanged.

Under **Settings → Display profiles**, export layouts to JSON or import them as new profiles. Name conflicts create numbered copies. Shortcuts stay local. Layouts refer to the original Windows display IDs, so you may need to edit them on another PC.

If brightness becomes unavailable, DisplayRig retries three times in the background. If the control doesn't return, check the monitor's DDC/CI setting and select **Refresh**.

## Check the interface

Run `cargo run --locked --features visual-tests -- --fluent-smoke` on Windows to exercise navigation and capture the Home, Shortcuts and Settings pages in hidden windows. The fixtures use simulated monitors and write compact dark and regular light PNGs to the build directory. The visual test feature is optional.

## Build from source

On Windows, install [Rust](https://rustup.rs/), the MSVC C++ build tools, and the Windows SDK. Run `cargo build --release --locked`, then open `target/release/displayrig.exe`.

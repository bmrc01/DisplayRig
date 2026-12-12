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

## Build from source

On Windows, install [Rust](https://rustup.rs/), the MSVC C++ build tools, and the Windows SDK. Run `cargo build --release --locked`, then open `target/release/displayrig.exe`.

<img src="assets/displayrig.png" width="64" height="64" alt="">

# DisplayRig

Adjust monitor brightness and switch between display layouts from the Windows system tray. Save one layout for your desk and another for your TV, then switch with a shortcut.

![DisplayRig showing display profiles, tray brightness controls, and keyboard shortcuts](assets/displayrig-screens.png)

[Watch the 15-second demo](assets/displayrig-demo.mp4)

## Install

[Download the Windows x64 installer](https://github.com/bmrc01/displayrig/releases/latest). The installer is unsigned, so Windows may show a warning.

After installing, click the DisplayRig icon in the system tray. If you don’t see it, check the hidden icons.

## Use DisplayRig

- **Brightness:** Drag the sliders in the tray popover. External monitors need DDC/CI enabled in their own menu.
- **Profiles:** Open **Display settings → New profile**. Choose which screens to use, arrange them, and save. Apply a profile from the app or the tray. If you don’t confirm within 15 seconds, DisplayRig restores your previous layout.
- **Shortcuts:** Press **Ctrl + Alt + Shift + P** to open the profile picker, or use the same modifiers with **↑ / ↓** to change brightness. Customize these on the **Shortcuts** page.

## Build from source

On Windows, install [Rust](https://rustup.rs/), the MSVC C++ build tools, and the Windows SDK. Run `cargo build --release --locked`, then open `target/release/displayrig.exe`.

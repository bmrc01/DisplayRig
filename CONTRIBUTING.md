# Developing DisplayRig

DisplayRig is a native Windows 11 Rust application built with [Fluent GPUI](crates/fluent-gpui).

## Prerequisites

On Windows 11 (x64):

- [Rust](https://rustup.rs/) (toolchain pinned in [rust-toolchain.toml](rust-toolchain.toml))
- MSVC C++ build tools
- Windows SDK

## Build and test

```powershell
cargo build --release --locked
cargo test --locked
```

## Translating the interface

DisplayRig embeds the English and Brazilian Portuguese catalogs in `locales/`. Shared controls keep their own messages in `crates/fluent-gpui/locales/`. Use `tr!("save")` for a static app label and `tr!("apply_named", name = name)` for a message containing `%{name}`. Translate complete messages so each language can place parameters naturally. Keep technical identifiers and user data independent of the locale.

Run `cargo test --locked --test i18n` to check catalog parity, language switching, and direct string literals in common GPUI label calls. The syntax check does not follow variables or inspect every custom widget. Review new controls and longer translations in both languages.

## Local UI and diagnostics previews

Debug builds expose preview modes that use simulated state or isolated local files under `%LOCALAPPDATA%\DisplayRig\preview`:

- **Settings & local diagnostics:**
  ```powershell
  cargo run --locked -- --settings-preview
  ```
  Open **Diagnostics & feedback** and toggle **Diagnostic data** to see `[local only] analytics_enabled` in the terminal. Reopen the preview to verify that `app_started` reuses the same random ID, and toggle sharing off and back on to verify ID rotation. Use **Save…** or **Create package…** to inspect local exports. Preview builds never start PostHog or the remote log exporter.

- **Onboarding / consent prompt:**
  ```powershell
  cargo run --locked -- --welcome-preview
  cargo run --locked -- --welcome-preview --consent-only
  ```

- **Brightness HUD preview:**
  ```powershell
  cargo run --locked -- --brightness-hud-preview
  cargo run --locked -- --brightness-hud-preview=2
  ```

## Visual smoke tests

Run the optional visual smoke suite on Windows to exercise navigation and render the Home, Shortcuts, and Settings pages into hidden windows with simulated monitors:

```powershell
cargo run --locked --features visual-tests -- --fluent-smoke
```

## Fluent GPUI

To run the control gallery or check WinUI parity tests inside `crates/fluent-gpui`:

```powershell
Push-Location crates/fluent-gpui
cargo run --locked --example gallery
./tools/test-winui-parity.ps1
Pop-Location
```

See [crates/fluent-gpui/README.md](crates/fluent-gpui/README.md) and [crates/fluent-gpui/WINUI-PARITY.md](crates/fluent-gpui/WINUI-PARITY.md) for details.

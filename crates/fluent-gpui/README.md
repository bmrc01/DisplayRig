# Fluent GPUI

![Fluent GPUI Gallery on Windows, showing the Home page](docs/gallery-home.png)

Fluent GPUI provides Fluent-inspired controls for GPUI 0.3.10 without requiring the Windows App SDK.

For examples, run the [Gallery](examples/gallery.rs) from the crate directory with `cargo run --locked --example gallery`.

## Source layout

- `src/controls/` contains the single implementation of each control. Consumers use the public types re-exported by `src/lib.rs`.
- `src/primitives/` provides shared painting, interaction and animation helpers.
- `src/material/` defines material tokens and handles Windows backdrop effects.
- `src/generated/` contains private data exported from [WinUI](WINUI-LICENSE.txt) and the [Windows Community Toolkit](TOOLKIT-LICENSE.txt), including colors, metrics, animation tracks and test fixtures. These resources support the controls without defining a second public API.

Ordinary builds use the bundled Rust sources and require no PowerShell or XAML downloads.

## WinUI parity

Selected visual properties and behavior tests come from pinned WinUI sources. Coverage is partial, and appearance and behavior can differ from WinUI.

Run [`./tools/test-winui-parity.ps1`](tools/test-winui-parity.ps1) to check generated files against the pinned sources and run library tests.

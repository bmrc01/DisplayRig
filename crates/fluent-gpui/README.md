# Fluent GPUI

![Fluent GPUI Gallery on Windows, showing the Home page](docs/gallery-home.png)

Fluent GPUI provides Fluent-inspired controls for gpui-pre 0.3.16 without requiring the Windows App SDK.

For examples, run the [Gallery](examples/gallery.rs) from the crate directory with `cargo run --locked --example gallery`.

## Source layout

- `src/controls/` contains the single implementation of each control. Consumers use the public types re-exported by `src/lib.rs`.
- `src/primitives/` provides shared painting, interaction and animation helpers.
- `src/material/` defines material tokens and handles Windows backdrop effects.
- `src/generated/` contains private data exported from [WinUI](WINUI-LICENSE.txt) and the [Windows Community Toolkit](TOOLKIT-LICENSE.txt), including colors, metrics, animation tracks and test fixtures. These resources support the controls without defining a second public API.

Ordinary builds use the bundled Rust sources and require no PowerShell or XAML downloads.

## Window materials

Call `SystemMaterial::apply_surface` when opening a window or changing its theme or material. Keep the returned surface, use `surface.background()` for the root fill and insert `surface.grain()` before the controls. For a popup, use `surface.flyout_stroke(light)` to avoid drawing a second border over the native one.

On Windows, gpui-pre 0.3.16 uses the lower DirectComposition target for its own swapchain. Desktop Acrylic uses DWM's transient backdrop with a GPUI tint and grain. Base and Thin approximate the WinUI recipes and share the same system blur. Run `cargo run --locked --example materials_smoke --features visual-fixture -- --require-native` to verify the DWM backdrops and GPUI layer.

## WinUI parity

Selected visual properties and behavior tests come from pinned WinUI sources. Coverage is partial, and appearance and behavior can differ from WinUI.

Run [`./tools/test-winui-parity.ps1`](tools/test-winui-parity.ps1) to check generated files against the pinned sources and run library tests.

## License

Fluent GPUI is licensed under the [MIT License](../../LICENSE). Bundled upstream notices are included in [WINUI-LICENSE.txt](WINUI-LICENSE.txt), [TOOLKIT-LICENSE.txt](TOOLKIT-LICENSE.txt), [GPUI-LICENSE-APACHE.txt](GPUI-LICENSE-APACHE.txt), and [examples/assets/fluent-system-icons-LICENSE.txt](examples/assets/fluent-system-icons-LICENSE.txt).

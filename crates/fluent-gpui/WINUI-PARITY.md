# WinUI primitives and parity plan

Reference: [microsoft-ui-xaml at 68e78f2212bf](https://github.com/microsoft/microsoft-ui-xaml/tree/68e78f2212bfde7eea23c3b069b57ab6d3805852). Compare at the same theme, system accent, DPI and reduced-motion setting.

The examples use [WinUI Gallery v3.0.4](https://github.com/microsoft/WinUI-Gallery/tree/v3.0.4) as their UX reference. The Gallery exporter pins the search metadata, title-bar search width and sidebar glyphs; it does not generate control implementations. Unsupported input, list and menu variants are not shown as if implemented.

The Home has its own Fluent GPUI brand and hero illustration. The upstream resource links, sample thumbnails, and featured catalog are provided under the Microsoft MIT notice in `WINUI-LICENSE.txt`. GPUI implements the carousel, history, and favorites. Cards for controls not ported here lead to a clearly marked reference page. Verify the upstream data and assets with `tools/export-winui-home.ps1 -SourceDir <WinUI-Gallery-v3.0.4-checkout> -Check`.

The category pages use the pinned Gallery's card metadata and thumbnails, ordered by title. Their title stays fixed over a vertically scrolling card grid. The Fluent GPUI-specific samples remain available under their own titles. The Materials page can apply Desktop Acrylic to the whole window on supported Windows versions; it does not claim that inline overlays use the system backdrop.

## Control translations

Run `tools/test-winui-locales.ps1` to compare English and Brazilian Portuguese labels against the pinned WinUI sources. The check reads the TitleBar, NavigationView and InfoBar RESW files. For native controls, it checks the IDs in [localizedResource.h](https://github.com/microsoft/microsoft-ui-xaml/blob/68e78f2212bfde7eea23c3b069b57ab6d3805852/dxaml/xcp/inc/localizedResource.h) and the corresponding text recorded from the en-US and pt-BR Microsoft.ui.xaml.dll.mui files in Windows App Runtime 2.7.2.0. Recheck the native strings when updating the runtime reference.

The [InfoBar announcement](https://github.com/microsoft/microsoft-ui-xaml/blob/68e78f2212bfde7eea23c3b069b57ab6d3805852/controls/dev/InfoBar/InfoBar.cpp#L193-L197) uses the icon name followed by the title and message. The navigation pane button names describe the action available in the current state.

Fluent GPUI supplies its own labels for the child navigation group, its expand and collapse buttons, scrollable content, the default combo box prompt, the two default dialog actions and the native menu window titles. These ten strings have no matching default in the checked WinUI resources.

## Source organization

Handwritten controls follow WinUI family names under `src/controls/`; single-file families may use either `family.rs` or `family/mod.rs`. CheckBox, ProgressBar, ScrollViewer, TextBox and ToolTip now use family directories. This follows the pinned source's dedicated `controls/dev/ProgressBar` and `controls/dev/NavigationView` families and shared templates in `controls/dev/CommonStyles` (including CheckBox, ScrollViewer, TextBox and ToolTip). Keep the crate-root re-exports in `src/lib.rs` stable for consumers. Handwritten implementations stay under `controls/`; exporter outputs stay under `generated/`. CommunityToolkit Settings controls have separate upstream provenance, pin and license; a future Toolkit-named handwritten/generated submodule migration is still pending and must preserve the public re-exports.

| WinUI control | Template / behavioral primitives | Status in this crate |
| --- | --- | --- |
| Button | ContentPresenter; layout and typography; fill and elevation strokes; Normal, PointerOver, Pressed, Disabled and focus; 83 ms background BrushTransition | Shared solid tokens and color motion in place. Elevation ramp and double focus stroke implemented; visual comparison against native rendering still pending. |
| ComboBox | Header/content presenter; differentiated trigger; AnimatedIcon; popup with ScrollViewer and item presenter; selection pill; SplitOpen/SplitClose; TextBox only in editable mode | Non-editable control in Gallery, including clip growth and chevron motion. Matching Acrylic fallback color, not native material. Editable text, full keyboard/type-ahead parity and native accessibility verification remain. |
| NavigationView | SplitView pane and overlay geometry; menu/footer item repeaters and scroll hosts; item presenter, focus, selection indicator, content surface; page transitions are a separate frame responsibility | Lateral modes, measured geometry and indicator motion implemented. Keyboard traversal, hierarchical/top navigation, and native visuals are not complete. |
| TitleBar | Header/content slots; text and icons; back/pane commands use Button styles; drag hit testing and window caption controls | Separate component in the Gallery. Do not replace native minimize/maximize/close behavior with ordinary buttons. Back and pane-themed button content can share tokens. |

## Control implementation priorities

1. **Control colors and brush motion.** Share WinUI common fill, text, stroke and focus tokens. Port the Button background transition independently of routing or windowing.
2. **Focus and elevation.** Button now paints the light/dark elevation ramp and inner/outer focus strokes without changing layout. Next apply the shared painter to ComboBox, TitleBar command buttons and navigation items where their templates agree, then validate native accessibility semantics.
3. **Popup, list and scrolling.** Pull anchored placement, light dismiss, item clipping, scrolling, keyboard traversal and Selected/Focused roles into reusable pieces. Reuse in ComboBox, ToolTip, and relevant flyouts; verify long lists and window edges separately.
4. **Slider and ToggleSwitch.** Verify tracks, thumbs, switch states and keyboard interaction against the pinned templates.
5. **TextBox and CheckBox.** Verify selection, IME and caret behavior for TextBox. Check both CheckBox cycles, keyboard activation, focus, and reduced motion.
6. **Materials, navigation and TitleBar parity.** Distinguish solid fallback and native Acrylic/Mica. Compare the nav pane/item/overlay and caption commands with reference captures.

For each port, record the reference template, token values, timing and visual states. Build a Gallery example, test keyboard/click/disabled/reduced-motion behavior as applicable, and compare against the corresponding WinUI control. Keep differences documented; never mark a native effect as exact just because the solid fallback looks similar.

## NavigationView dependency order

Work from the leaves toward composition. The [control template](https://github.com/microsoft/microsoft-ui-xaml/blob/68e78f2212bfde7eea23c3b069b57ab6d3805852/controls/dev/NavigationView/NavigationView.xaml) and its theme resources are the source of truth.

1. **Visual leaves:** reusable typography and text/icon presenters, divider stroke, surfaces, focus, spacing, and motion. The item separator is ported for side and top layouts; its default brushes are dark white at 0x15 alpha and light black at 0x0F. High contrast can be provided by the host but is not auto-detected here.
2. **Item building blocks:** NavigationViewItemHeader (including compact visibility motion), NavigationViewItemPresenter (icon/content slots, chevron, selection indicator, pointer/focus states), and navigation command buttons. Optional item tooltips and child flyouts need shared popup behavior. Preserve the existing indicator motion when migrating the presenter.
3. **Hosts:** ScrollViewer/scrollbar plus ItemsRepeater-style layout, separate menu and footer hosts, nested items, keyboard/focus traversal, and top overflow flyout. Overflow-only separators belong to the host, not the standalone divider.
4. **Pane and content:** SplitView geometry and overlay/light-dismiss; content presenters for pane title, header, footer and search; optional AutoSuggestBox depends on TextBox and popup/list. Native Acrylic/Mica are separate from solid fallback brushes.
5. **Composition:** wire the above into NavigationView, including top overflow and responsive states. NavigationFrame stays independent; run the Gallery regressions.

### Port status and verification

- Header: 40 DIP row, 16/12 DIP lateral/top inset, 14 DIP semibold secondary text. Visibility storyboard uses the 100 ms opening delay and the 100 ms spline (0,.35,.15,1); reduced motion jumps to the resolved state. GPUI's glyph shaping is not XAML optical side-bearing trimming. The Gallery NavigationView sample demonstrates the component independently; the main Gallery sidebar also uses mixed header/separator entries. Those entries are not keyboard focus targets.
- Lateral item presenter: default WinUI pointer brushes when enabled in the Gallery, keyboard focus strokes and stable focus handles. Up/Down move focus, Home/End target the current group. Selection motion remains owned by NavigationView and clipped independently to the menu and footer viewports.
- Scroll hosts: each group has a real GPUI scroll handle and uses WinUI's height-sharing rules for fixed-height lateral rows. Overflow separator visibility is tied to combined demand. Scrollbar painting and dragging landed for vertical scroll hosts. Overpan, virtualization and precise footer anchoring are still open.
- Lateral SplitView composition: inline and overlay/compact layouts, plus pointer light-dismiss. Compare Escape/focus restoration, overlay corner and material, and mode changes in the real Gallery before declaring native parity.
- Still open: child flyout and full chevron interaction states, native tooltip/flyout behavior, top overflow layout, custom pane/search slots, and same-DPI/theme side-by-side visual and motion verification.

Scrollbar source checkpoint: [ScrollBar_themeresources.xaml](https://github.com/microsoft/microsoft-ui-xaml/blob/68e78f2212bfde7eea23c3b069b57ab6d3805852/controls/dev/CommonStyles/ScrollBar_themeresources.xaml). This is ScrollViewer's standard ScrollBar, not AnnotatedScrollBar or the newer independent ScrollView control. Vertical panning indicator is 2 DIP wide, has 32 DIP minimum height, and a 2 DIP right inset; the interactive thumb has 30 DIP minimum height, 8 DIP compact width, and expands to ScrollBarSize=12. The Rectangle has a 6 DIP stroke and 3 DIP radius, so element dimensions are not the same as the visible fill. Template expand/contract take 167 ms and specify spline (0,0,0,1); opacity and color use 83 ms. Read the actual transition and preceding visibility state before applying the template's begin offsets (00:00:00.40 and 00:00:00.50). Default strong fill is white at 0x8B alpha (dark) and black at 0x72 (light). Use the reference for idle hiding, mouse entry/exit, drag capture, track paging and arrows; wheel scrolling alone is not the complete ScrollBar.

The Gallery Navigation scrolling page now exercises the vertical scrollbar in both hosts. Windows smoke test verified wheel scrolling and thumb dragging independently of the footer. Pointer width/track and timing are ported, but the track uses the Acrylic solid fallback, and OS always-show/idle hiding, touch indicators, press-and-hold repeat and horizontal orientation are still open.

Inline hierarchy checkpoint: NavigationViewItem accepts controlled children/expanded state and NavigationView reports expansion changes. Children are indented 31 DIP per level as in NavigationViewItemBase.h. The Gallery Scrolling group was collapsed and reopened on Windows: selection stayed on the child while the visible indicator moved to the parent, then restored when expanded. Chevron normal state timings come from AnimatedChevronUpDownSmallVisualSource.cpp; it is a GPUI vector port, not the full composition visual, and hover/pressed segments remain open. Compact top-level items and top primary items use a child flyout in WinUI (NavigationViewItem::ShouldRepeaterShowInFlyout). Implement that next using a shared anchored flyout with light dismissal, keyboard focus restoration, and viewport clipping before declaring the hierarchy complete.

Flyout template checkpoint: ChildrenFlyout is an attached Flyout on the item root, RightEdgeAlignedTop. Top overflow is BottomEdgeAlignedRight on the overflow button. Both presenter styles use 0 DIP horizontal / 2 DIP vertical padding and a scroll host; keep anchor geometry and focus rules distinct.

Compact child flyout verified in the Windows Gallery (Scrolling → Use compact pane): aligned to the right/top of the parent, bounded with long lists, opens with Enter, Home/Down+Enter selects a child, Escape and click outside close, and focus returns to the parent. Flyout uses Acrylic fallback, only immediate children, and approximation for fitting at window edges. Top mode and its overflow layout, full native effects and a side-by-side comparison remain open.

## Deterministic WinUI reference

The [source layout](README.md#source-layout) separates control behavior from the pinned exports. The scripts in `tools/` write private Rust resources and imported test scenarios to [src/generated](src/generated). Cargo builds from these files directly. Run the exporters only to update or check the pinned inputs.

On Windows with PowerShell 7, run from this crate:

```powershell
./tools/export-winui-navigation.ps1
./tools/export-winui-navigation.ps1 -Check
cargo test --locked --lib
```

The exporter reads a fixed Microsoft source revision, extracts the IDL defaults
and named XAML resources, converts XAML ARGB to GPUI RGBA, and generates a Rust
reference module. It fails on missing or duplicate input instead of substituting
a default. Use `-SourceDir` with byte-identical upstream files for offline
regeneration. `-Check` compares the generated text without rewriting it. Normal
Cargo builds do not access the network. Change the pinned revision intentionally
and review the generated diff before treating a new WinUI revision as the target.

The adaptive tests cover both sides of the breakpoints, automatic reopen,
and an explicit close surviving a resize. The C++ state transitions are ported
by hand: this checks the Rust state machine against the reviewed scenario, not
against a running WinUI process. Same-DPI screenshot and animation comparison is
a separate, still-open validation layer.

Top navigation checkpoint: the Windows Gallery Navigation scrolling page now has Use top navigation. Width allocation shapes labels with GPUI rather than estimating from character count. The smoke test opened More navigation items and selected Section 12; it moved into the visible strip, the previous last primary item moved to overflow, and the footer stayed visible. The simple split follows the protected-selection rule but not the full stateful WinUI recovery/reordering algorithm or top selection transition. Nested top items, custom slots and image/motion diffs remain open. The generated source constants now feed this layout too.

### Imported Microsoft test scenarios and generated code

Run `./tools/test-winui-parity.ps1` to verify both generated artifacts against
the pinned source and execute the Rust tests. Use `-TargetDir <path>` to reuse
an existing build directory.

- `export-winui-navigation.ps1` now recognizes the ordered width comparisons
  and enum assignments in C++ `UpdateAdaptiveLayout`'s Auto block and emits the
  actual Rust display-mode function, as well as IDL/XAML resource constants.
  It does not translate the rest of the method or arbitrary C++.
- `import-winui-pane-tests.ps1` extracts actions and assertions from Microsoft's
  `PaneOpenCloseTest` and `PaneOpenForceCloseTest`. It emits typed Rust steps
  that the Rust state-machine test executes. It requires reviewed method body
  hashes and refuses to silently skip changes. It starts wide on desktop,
  maps native width categories to values around the exported thresholds, and
  does not execute Microsoft's UIA harness, test pages, or phone setup.
- `-List -SourcePath <test-file.cs>` inventories usable-looking parameterless
  methods for another component. Listing does not mean those methods were
  imported. Extend with explicit mappings for the component's actions,
  assertions and setup; never mark unknown constructs as passed.

### Button

`src/controls/button.rs` builds one GPUI tree for Standard, Accent and Subtle.
`tools/export-winui-button.ps1` reads the three pinned ContentPresenter styles.
It emits private padding, focus margin, background sizing, brush duration and
paint for normal, pointer-over, pressed and disabled states. Standard and Subtle
fill the inner border edge. Accent fills the outer edge. Subtle uses the hover
and pressed fills for its matching border. The host supplies the accent color.

The control handles focus, icons, keyboard input and activation. ContentDialog
selects Standard or Accent through the same variant API. The Gallery shows
each variant once and counts activations.

### CheckBox

`tools/export-winui-checkbox.ps1` exports dimensions, padding, focus margins,
glyphs and paint for twelve state combinations in each theme. It shares the
pinned resource parser and Rust writer in `tools/winui-xaml.ps1` with Button.
`src/controls/check_box/mod.rs` renders both two-state and three-state modes,
reports the accessible toggled state and handles activation. Checked entry
uses the AnimatedAcceptVisualSource track. Indeterminate uses the template
glyph. Reduced motion skips the animation.

Run either exporter with `-Check` to detect drift or without it to regenerate
the corresponding private module. The full check is `./tools/test-winui-parity.ps1`.
Native high contrast and the full composition state graph remain outside this
implementation.

For capture comparisons, `tools/compare-winui-captures.ps1` accepts two same-sized PNGs and can check a region with a chosen per-channel tolerance and maximum changed fraction. Verified on exact-equal, one-pixel-different, and cropped synthetic cases. It does not drive or capture the Gallery: the native WinUI/GPUI snapshot harness is still open.

### Shared AnimatedIcon track experiment

`tools/export-winui-animated-tracks.ps1` recognizes normalized scalar and
vector-two keyframe tracks, named/inline cubic curves, step modes, transition
markers, and open figures made only of line segments from Windows Composition
C++ sources. The asset list is data; the parser does not special-case a widget.
`src/primitives/animated_track.rs` samples both formats and trims open polylines by length.
CheckBox's checked entry uses the generated tick geometry and normal-on TrimEnd
segment. ComboBox's chevron uses the generated offset track instead of manually
copied keyframe numbers; existing slot geometry and trigger behavior are kept.

This is a bounded translation: the GPUI adapters still decide which track to
bind, when to play it, and how to place it. The full AnimatedIcon state graph,
boolean visibility tracks, full composition transforms, curves in path
geometry, and the checked-exit/mixed animations are not ported. No automatic
pixel equivalence has been established.

## Gallery verification

Check each sample in both themes with pointer and keyboard input. Include
disabled states and reduced motion where supported. Verify generated resources
against the pinned templates and document any native fallbacks.

| Control | What to check |
| --- | --- |
| ToggleSwitch | 40 × 20 geometry, state brushes, click, keyboard and drag |
| Slider | Horizontal range, thumb drag, arrow keys and generated brushes |
| NavigationView, NavigationFrame, TitleBar | Overflow, focus and transition timing |
| Button, ComboBox | Standard and accent styles, selection and popup placement |
| ToolTip | Placement and solid Acrylic fallback |
| CheckBox, Expander | Tri-state animation, chevron keyframes and content reveal |
| TextBox | Selection, IME, read-only and disabled fields |
| ProgressBar, InfoBar, ContentDialog | Value changes, status text, initial focus and dismissal |

`export-winui-controls.ps1` emits geometry and light and dark brushes from
the pinned XAML. In the Windows Gallery smoke test, dragging the Slider from
45 to 85 and pressing Left moved it to 80. ProgressBar followed the value.
ToggleSwitch and Expander responded to input. ContentDialog opened with
Cancel focused and closed on Escape.

### ListView, MenuFlyout and DropDownButton

The host supplies the selected item. The Gallery list skips disabled rows
and separates focus movement from activation. The menu accepts Enter, Space,
arrows, Home and End, supports light dismiss and returns focus to its trigger.

The source generator reads MenuFlyout narrow mouse/keyboard padding,
presenter inset, row margins, 28/56 DIP check/icon placeholders, 16 DIP
`IconRoot`, 1 DIP separator with 1 DIP vertical margins, toggle (`\u{e73e}`)
and radio (`\u{e915}`) check glyphs, 24 DIP keyboard accelerator gap,
`MenuFlyoutSubItem` chevron (`\u{e974}` at 12 DIP, 24 DIP gap) and 4 DIP
cascading overlap (`CascadingMenuHelper::m_subMenuOverlapPixels`),
`FlyoutThemeMinWidth` (96 DIP), `FlyoutBase::FlyoutMargin` (4 DIP),
`MenuPopupThemeTransition` timing (`250 ms` open with `closedRatio = 0.5`,
`83 ms` linear close fade), `DropDownButton` chevron metrics and secondary
state brushes, and `ListViewItem` height and selection brushes from the pinned
WinUI revision.

`MenuFlyout` ports `FlyoutBase::CalculatePlacementPrivate` (all 13
`FlyoutPlacementMode` values, defaulting to `Top` with `[Top, Bottom, Left, Right]`
fallback order and 4 DIP target margin), `FlyoutBase::UpdateTargetPosition`
for point-anchored context menus, and `CascadingMenuHelper::GetPositionAndDirection`
for nested `MenuFlyoutSubItem` cascades (4 DIP overlap, automatic left/upward
flipping at work-area edges, Windows `SPI_GETMENUSHOWDELAY` hover open/close
timers, and `Right`/`Left`/`Enter`/`Escape` keyboard traversal). Width hugs
shaped item text above the 96 DIP minimum. On supported Windows 11 systems,
in-window `MenuFlyout` instances open by default in a non-activating owned
transient Desktop Acrylic popup (`WS_EX_NOACTIVATE`, `GWLP_HWNDPARENT`,
`DWMSBT_TRANSIENTWINDOW`, single DWM stroke, 2% grain) so the owner window
keeps active Mica and title-bar focus while hover, click and keyboard
navigation stay functional; `MenuFlyout::open_standalone` provides the matching
screen-anchored foreground mode (`SetForegroundWindow`, focus-loss dismiss,
non-activating owned cascading submenus) for system tray icons. Because
Windows 11's `DWMSBT_TRANSIENTWINDOW` fills the full HWND rect (ignoring
`SetWindowRgn` and exposing untinted Acrylic bands when per-frame
`ResizeBuffers` lags behind `SetWindowPos`), native popups stay at their final
size, cloak via `DWMWA_CLOAK` until frame 0 finishes painting, and glide
smoothly into rest with `SWP_NOSIZE` paced by `DwmFlush` (167 ms
`cubic-bezier(0, 0, 0, 1)`, up to 20 DIP); unsupported or headless environments
fall back to the inline presenter running the exact 250 ms clip/translate
`MenuPopupThemeTransition` and 83 ms linear close fade. Native popups close
immediately because DWM owns backdrop opacity. `SplitMenuFlyoutItem` remains
open.

`DropDownButton` composes the WinUI `Button` chrome with the trailing 12 DIP
chevron slot (`\u{e96e}` at 8 DIP, 8 DIP gap) animated by the generated
`AnimatedChevronDownSmallVisualSource` press/release segments and attached to a
`MenuFlyout` (defaulting to `BottomEdgeAlignedLeft`, matching WinUI Gallery).
The Gallery exposes both `MenuFlyout` (AppBarButton sort, toggle items,
cascading `MenuFlyoutSubItem` menus, icons, icons with accelerators, radio
items, context menu) and `DropDownButton` (text and icon variants). ListView
remains a short, single-select list, not a replacement for WinUI
virtualization, multiselect or drag reordering.

ToggleSwitch drag follows the WinUI C++ midpoint rule in both directions.
The switch and slider use adapted GPUI motion; declared XAML dimensions,
brushes and selected timing constants are generated. The runtime desktop
theme animation cannot be inferred just from a RepositionThemeAnimation
reference. Expander uses the shared AnimatedIcon reader for its up/down
chevron's path, offset and rotation on normal expand/collapse. Focus, hover
and content reveal are not a complete port of the native state machine.

The current Gallery/GPUI runtime is not a pixel-exact implementation.
Outstanding parity includes native Acrylic, Windows high contrast, complete
AnimatedIcon state graphs, exact frame-by-frame motion and complex top
NavigationView overflow/recovery. The generated-source check verifies drift,
not these runtime differences. Microsoft's source notice is in
[WINUI-LICENSE.txt](WINUI-LICENSE.txt).

### TextBox

The standalone single-line control comprises the header, placeholder,
content viewport, live-accent selection, one-pixel caret, focus border and
non-tab-stop clear button. Source: the pinned
[TextBox template](https://github.com/microsoft/microsoft-ui-xaml/blob/68e78f2212bfde7eea23c3b069b57ab6d3805852/controls/dev/CommonStyles/TextBox_themeresources.xaml)
and the common text-control resources. The generator reads text padding,
focused bottom stroke thickness, state brushes and clear-button geometry
and glyph. It rejects nonzero keyframes or visual transitions rather than
guessing an animation. In this template, focus/hover, disabled appearance
and clear-button visibility are discrete; no fade is added.

GPUI owns the single-line editor and horizontal viewport, Unicode grapheme
navigation, UTF-16 IME ranges, drag selection, clipboard shortcuts and
undo/redo. The caret reads the Windows blink interval and remains visible
with reduced motion; edits restart the visible phase. Gallery demos cover
editable, read-only and disabled fields. The WinUI text-service command
bar, multiscript/bidi visual navigation, multiline layout, high contrast
and exact focused-border painting are not in this pass. GPUI sample attribution
is alongside the adapter.
Windows Gallery smoke: typed Desk, selected with Ctrl+A, cleared with focus retained, restored with Ctrl+Z, verified that read-only rejects typing and disabled does not take focus, and checked both themes.

The normal and pointer-over TextBox border is now resolved from each
state's BorderBrush resource, through the theme aliases into the vertical
LinearGradientBrush and its referenced colors. The shared reader accepts
two-stop absolute vertical gradients and their supported bottom reflection;
it rejects unsupported brushes, directions and transforms. The shared
chrome paints the generated DIP span and stops on the rounded outline
with an inner-edge fill. Focus remains on its existing accent stroke.
A temporary fixture changing the source span from 2 to 2.25 DIP failed
the regeneration check as expected.

### Slider and ToggleSwitch timeline pilot

The library now exports the target, duration and cubic spline tied to
each named visual state. The horizontal Slider samples both XAML
scale axes, requires agreement and starts at the generated resting
scale. Normal and Disabled take 167 ms; PointerOver and Pressed take
250 ms. ToggleSwitch uses the same reader on knob width and height
for both On and Off. The knob translation still approximates the
Windows compositor's RepositionThemeAnimation. In GPUI, interrupting
a resize samples the in-flight curve before starting the next state;
reduced motion jumps to the new target.

The control resource generator now follows explicit resource aliases to
solid brushes with opacity and keeps the raw system accent distinct
from the lighter/darker control accent. For InfoBar the host can provide
the raw color with with_system_accent. This does not change the separate
Button/CheckBox color exporters or add a HighContrast port.

The parity suite runs offline parser fixtures before checking pinned
sources. It detects equal-set state swaps, invalid timeline attributes,
missing or recursive brush aliases, late immediate transitions, and
missing animation elements required by the adapters. The AnimatedIcon
exporter requires the tracks, transition endpoints and drawable geometry
used by CheckBox, ComboBox and Expander; other channels remain intentionally
unported. The Slider source-copy swap also failed the real generator's
-Check. All 44 Rust tests passed. The Windows Gallery smoke confirmed
the Slider value changed by dragging and the Left key, with the
progress indicator following. This does not establish frame-for-frame
rendering parity.

### Live WinUI Gallery 3.0.4 crop comparison

Reference captures were taken from the running WinUI Gallery 3.0.4 and compared
at 1x without resizing. The non-activating GPUI fixture uses a `#202020`
background and the system `AccentLight2` value. Slider and ToggleSwitch each use
a 200x32 DIP surface. The capture window is positioned outside the visible
desktop. Comparisons use `tools/compare-winui-control-crops.ps1`; changed-pixel
fraction counts pixels whose maximum RGB channel delta exceeds the declared
tolerance. Mean absolute RGB delta averages all three channels. P95 is the 95th
percentile of each pixel's maximum RGB delta. Crops contain controls only, with
labels and other text excluded. The references are JPEGs, so tolerances are
part of the result.

The corrected Slider comparison uses equal 200x32 crops: Gallery JPEG source
`(371,280)` and candidate `(0,0)`, tolerance 20. Measured result: 65 pixels over
tolerance (1.0156%), mean RGB channel delta 1.0409, P95 pixel max-channel delta
4 and max 102. The pinned template's 14 DIP pre/post values are vertical row
spacers, not horizontal insets. Its horizontal track spans the full surface; the
18 DIP thumb's center travels from 9 DIP to width minus 9 DIP, and its -2 DIP
outer-border margin produces a 22 DIP visual extent. The 10 DIP thumb corner
radius and 2 DIP track corner radius remain from the pinned [Slider template](https://github.com/microsoft/microsoft-ui-xaml/blob/68e78f2212bfde7eea23c3b069b57ab6d3805852/controls/dev/CommonStyles/Slider.xaml).

ToggleSwitch off/on crops are each 40x20, source `(371,290)` and `(371,486)`,
candidate `(0,6)`, tolerance 32. Off: 63/800 pixels over tolerance (7.88%),
mean delta 10.1638, P95 45, max 170. On: 61/800 (7.63%), mean delta 8.3967,
P95 44, max 71. These are measured comparisons, not evidence that the control
is pixel-exact; this pass changed no ToggleSwitch paint or geometry values.
The Slider comparison uses only the default zero sample, not the Gallery's
separate 500–1000 range sample. This coverage does not establish parity for
other themes, states, DPI scales or controls.

### Windows materials and ContentDialog

The Materials page selects Solid, Mica, Mica Alt, Desktop Acrylic (Base) or Desktop Acrylic (Thin).
`SystemMaterial` uses DWM's `DWMWA_SYSTEMBACKDROP_TYPE` for Mica (`DWMSBT_MAINWINDOW`), Mica Alt (`DWMSBT_TABBEDWINDOW`), and Desktop Acrylic Base/Thin (`DWMSBT_TRANSIENTWINDOW` combined with a calibrated GPUI tint, tiled 2% WinUI noise grain, and single DWM popup border stroke to avoid double-stroked flyouts, with zero Windows App SDK dependency). The renderer preserves alpha for native backdrops, suppresses DWM's native caption color fill (`DWMWA_CAPTION_COLOR = DWMWA_COLOR_NONE`), respects the OS policy for effects and high contrast, and falls back to source-generated opaque colors if effects or DirectComposition cannot run. The Gallery owns this selection. Windows personalization stays unchanged.

Collection actions and the sample item context menu opt in to a transient
Desktop Acrylic HWND. Unsupported devices fall back to the original
in-window MenuFlyout. The GPUI Windows backend does not expose a compositor
brush for a region of its current scene. ComboBox, navigation flyouts and
ToolTip still preserve their inline layout, clipping and focus behavior,
using generated opaque fallback brushes rather than claiming in-app blur.

The material exporter follows each control brush alias to pinned WinUI
resources and emits tint, tint opacity, luminosity opacity, opaque fallback,
layer fills and the dialog's smoke and top overlay. A changed Acrylic
tint in a temporary upstream copy is detected by -Check. The native OS
backdrop owns its own tint, luminance and blur; the XAML AcrylicBrush
parameters are not applied to the HWND.

ContentDialog uses the pinned height cap, command spacing, title inset,
smoke and panel overlay, and generated DialogShowing / DialogHidden scale
and fade timelines. The actual GPUI layout emulates frame scaling rather
than scaling the whole retained scene; reduced motion jumps to the end.
The Gallery shortcut example is simulated.

### ScrollViewer (vertical)

The Gallery's **Scrolling > ScrollViewer** shows bounded overflowing and non-overflowing content. `ScrollViewer` and the NavigationView hosts share GPUI scroll handles and the vertical overlay scrollbar. Wheel, line/page/home/end keys, thumb drag, and clicks on the expanded track are supported. The XAML exporter reads vertical width, offset and opacity timelines independently, including resource-valued delays, and resolves theme paint through theme dictionaries. The track uses the solid Acrylic fallback. Reduced motion snaps each channel. Layout and hit-testing are reconstructed in GPUI. Horizontal scrolling, touch/zoom, repeat buttons, the OS always-visible policy and high contrast are outside this pilot.

### Windows Community Toolkit Settings controls

Port targets [SettingsCard](https://github.com/CommunityToolkit/Windows/blob/432b639f10efa455c11fcc58a093fc643ff226c2/components/SettingsControls/src/SettingsCard/SettingsCard.xaml) and [SettingsExpander](https://github.com/CommunityToolkit/Windows/blob/432b639f10efa455c11fcc58a093fc643ff226c2/components/SettingsControls/src/SettingsExpander/SettingsExpander.xaml), under the MIT license (TOOLKIT-LICENSE.txt). The pinned WinUI revision supplies shared theme brushes, corner radius, Expander chrome and animated chevron tracks. The export-toolkit-settings.ps1 -Check command resolves light/dark resources and compares generated geometry, paint ramps and storyboard timings. The standard parity runner includes it.

SettingsCard uses the Toolkit's right, left and vertical placement, 476/286 DIP breakpoints and passive/clickable variants. SettingsExpander composes a card header and item styles with optional header/footer slots; GPUI uses a measured clip and layout height with the 333 ms open/167 ms close source curves.

Limits: no arbitrary XAML data templates or UI Automation provider parity, no system high-contrast palette or RTL mirroring, and no pixel-by-pixel native comparison.

## Indeterminate progress

`tools/export-winui-progress.ps1` reads the storyboard from `ProgressBar.xaml` and the indicator proportions and offsets from `ProgressBar.cpp` at the pinned WinUI revision. The two tracks use the shared Bézier sampler. Reduced motion freezes the first indicator near the center. Paused and error storyboards are outside this implementation.

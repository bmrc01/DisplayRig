# DisplayRig performance

Run on an interactive Windows desktop, with the same power mode and hardware for comparisons:

```powershell
pwsh -NoProfile -File tools/benchmark-performance.ps1 -Output "$env:TEMP/displayrig-perf.csv"
```

The script builds the release test binary and writes individual samples. It prints median and p95, keeping cold renderer startup, window creation, frame construction, and scripted monitor operations separate. It does not change monitor settings, power, or profiles. UI page timings are time to construct/draw the target frame, not the duration of its navigation animation.

For the optional tray window test, run the following when it is OK for a temporary popover to take focus:

```powershell
cargo test --release --locked --offline --bin displayrig app::performance::native_tray_popover -- --ignored --exact --nocapture
```

It uses Explorer's tray icon position and the app's native popover path with simulated displays. `visible` is native HWND visibility; `composition` additionally waits for a GPUI frame and desktop composition. It begins at the app dispatch, not the physical mouse click.

For memory, record private resident memory, total working set, and private commit separately. Sample the same production process before opening any UI, while the popover/main window is open, immediately after closing, and again once the 10-second grace period and Windows cleanup finish. Report process CPU-time deltas over a fixed wall-time interval; CPU percentage should be labelled per core or whole PC.

## Example run: Windows release, 12 December 2026

| Popover path | Samples | Native window visible, median / p95 | Frame plus composition, median / p95 |
| --- | ---: | ---: | ---: |
| First use in the process | 1 | 249 ms / — | 267 ms / — |
| Reuse before 10-second grace expires | 5 | 4.6 / 5.4 ms | 22.3 / 23.5 ms |
| Recreate after window and renderer release | 5 | 168.4 / 168.5 ms | 181.7 / 185.4 ms |

One physical tray click in the production executable took 224 ms to native visibility; it was a first opening, not a cooled-reopen sample. The five-sample p95s above are effectively the largest observed samples, not population estimates.

Other hidden UI fixtures (105 samples each, median / p95): main-window creation with an already attached renderer 11.10 / 15.55 ms, Home 2.02 / 3.00 ms, Shortcuts 3.27 / 4.21 ms, Settings 1.77 / 2.52 ms, sidebar 1.53 / 2.30 ms, profile editor UI 2.54 / 3.82 ms, profile picker 7.10 / 8.79 ms, profile confirmation 6.54 / 7.89 ms, profile-name dialog 2.47 / 3.61 ms. On the real displays, read-only brightness was available in 120–126 ms. Editor mode enumeration measured 51 ms median in a read-only standalone driver test; it is not in the editor UI timing.

With simulated devices (seven samples), the profile acknowledgement fell from 139 ms to 13 ms median. The post-switch controls still became ready at roughly 138 ms; this does not claim faster physical mode-setting. Simulated brightness writes were 31 ms median for the coalesced burst and 47 ms for the retry path.

For the actual release binaries, private resident RAM went from 14.35 MiB with the old popover hidden to 5.03 MiB settled after eviction. The candidate was around 2.8 MiB before opening any UI and 15.32 MiB with the popover open. After cooldown Windows recorded no CPU time in a 10-second observation; the old hidden popover recorded about 0.04% of total CPU capacity. Total working set is larger because it includes shared pages (48.03 MiB cooled). These are not peak bounds.

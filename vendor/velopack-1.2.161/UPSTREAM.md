# Velopack Rust SDK security pin

This is the Rust SDK from [Velopack 1.2.161](https://github.com/velopack/velopack/tree/92d6a1c91716729d449034df5c50307dcce39493/src/lib-rust), under the accompanying MIT license. The source and tests are from the crates.io package with SHA-256 `4295172ffaad78f9adbab35f7ffefa97e4ceefee9d2c38bda37fdce4d6c66e5a`.

The only SDK dependency change is the exact `zip = "=9.10.1"` pin, with upstream's existing feature flags. The three call sites in `src/bundle.rs` use the new fallible filename API and do not substitute a lossy or unchecked path. The stable registry release restricts Cargo to the affected 8.x line. The 9.10.1 pin is outside all five affected ranges reported for DisplayRig, including [the critical advisory](https://github.com/advisories/GHSA-m665-v7pm-7grj) and [its follow-up](https://github.com/advisories/GHSA-fpwh-q2m5-vfm2).

The `vpk` packaging tool, update feed, and updater executable remain on the existing stable release. Replace this vendored SDK with a crates.io release once a stable Velopack version allows a patched ZIP version and passes the update smoke test.

For the smoke test, put a published `releases.win.json` and corresponding `*-full.nupkg` in a local directory, set `DISPLAYRIG_VELOPACK_FEED_DIR` to that directory, and run `cargo test --locked --test velopack_update_smoke -- --ignored` from the repository root. It verifies the package and reads it through the real updater SDK without applying an update.

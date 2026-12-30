# Microsoft Store listings

DisplayRig manages its Microsoft Store listings with **Microsoft StoreBroker**, using one shared set of text-free screenshots and per-locale `pdp.xml` files.

## Layout

```text
store/
├── sbconfig.json           # StoreBroker submission settings (AppId 9P0VGMPCNXVK)
├── media/                  # Shared 1920x1080 screenshots (reused by all locales)
│   ├── 01-profiles.png
│   ├── 02-layout.png
│   ├── 03-tray.png
│   ├── 04-hdr.png
│   ├── 05-shortcuts.png
│   └── 06-settings.png
└── pdps/
    ├── en-US/pdp.xml
    └── pt-BR/pdp.xml
```

### Adding a language

Add `store/pdps/<locale>/pdp.xml` with translated text and screenshot captions. Set `<AppStoreName>DisplayRig</AppStoreName>` for languages not declared in `packaging/msix/AppxManifest.xml` (leave it empty for languages declared in `AppxManifest.xml`, such as `en-US` and `pt-BR`). Because `MediaFallbackLanguage` points to `media`, every language reuses `store/media/*.png` automatically.

## Commands

### Capture screenshots locally

Captures all 6 scenes with native Windows 11 Mica/Acrylic across the built-in Windows 11 themes (Windows Dark/Light, Glow, Captured Motion, Flow), crops to 16:9 (`1920x1080`), and restores a standard single-file wallpaper, light/dark mode, and open windows afterward (slideshows or per-monitor wallpapers are not restored automatically):

```powershell
cargo build
powershell -NoProfile -ExecutionPolicy Bypass -File tools/capture-store-screenshots.ps1
```

### Validate and build the StoreBroker package locally

Validates XML limits, `AppStoreName` rules, optional release notes version, and PNG screenshot requirements (max 10 desktop screenshots, 16:9, up to 50 MB), then builds `target/store/DisplayRig.json` and `target/store/DisplayRig.zip` without contacting Partner Center:

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File tools/build-store-listing.ps1
```

### Publishing

- **On release tags (`v*`):** `.github/workflows/release.yml` automatically submits the verified MSIX package and all Store listings together in one atomic StoreBroker submission (`-ReplacePackages -UpdateListings -UpdateNotesForCertification`). Remember to update the first line of `<ReleaseNotes>` in every `store/pdps/*/pdp.xml` to `DisplayRig <version>` before tagging.
- **Listing-only updates:** run `.github/workflows/publish-store-listing.yml` manually or invoke `tools/publish-store.ps1` locally without `-ReleaseTag`/`-AppxPath` (updates listings only, preserving packages, pricing, markets, visibility, and trailers, with `-PublishMode Manual` by default).
- **Uncommitted API drafts (`commit: false`):** creates a real pending submission in Partner Center. Do not edit it in the web portal if you plan to finish it via API; either complete it with `Complete-ApplicationSubmission -AppId 9P0VGMPCNXVK -SubmissionId <id>` or discard it before running another submission.

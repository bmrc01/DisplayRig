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

Add `store/pdps/<locale>/pdp.xml` with translated text and screenshot captions. Because the screenshots have no embedded text and `MediaFallbackLanguage` points to `media`, every language reuses `store/media/*.png` automatically.

## Commands

### Capture screenshots locally

Captures all 6 scenes with native Windows 11 Mica/Acrylic across the built-in Windows 11 themes (Windows Dark/Light, Glow, Captured Motion, Flow), crops to 16:9 (`1920x1080`), and restores your wallpaper, theme, and open windows afterward:

```powershell
cargo build
powershell -NoProfile -ExecutionPolicy Bypass -File tools/capture-store-screenshots.ps1
```

### Validate and build the StoreBroker package locally

Validates XML limits and screenshot dimensions, then builds `target/store/DisplayRig.json` and `target/store/DisplayRig.zip` without contacting Partner Center:

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File tools/build-store-listing.ps1
```

### Publish listing updates to Partner Center

Updates listings only (`-UpdateListings`), leaving pricing, markets, age ratings, and packages untouched in Partner Center, with `-TargetPublishMode Manual` by default:

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File tools/publish-store-listing.ps1
```

Set `MSSTORE_TENANT_ID`, `MSSTORE_CLIENT_ID`, and `MSSTORE_CLIENT_SECRET`, and pass `-Commit` to submit for certification.

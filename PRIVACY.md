# DisplayRig privacy policy

Updated December 29, 2026

DisplayRig works without an account. **Sharing usage and diagnostic data is optional.** All display controls, profiles, and shortcuts work normally without sharing any data.

## Your choices

On first launch, DisplayRig shows a welcome window with an option to share usage and crash diagnostics (selected by default; uncheck it before clicking **Open DisplayRig** to keep sharing off). When shown a standalone consent prompt, choose **Allow** or **No thanks**. Closing either window without confirming keeps sharing off. You can change your choice anytime in **Settings → Diagnostics & feedback → Diagnostic data**.

Turning sharing off immediately stops new reports, clears pending local telemetry, and removes your random installation ID. Turning it back on creates a new ID.

## What we collect when you opt in

If you turn sharing on, DisplayRig sends anonymous usage and diagnostic data to [PostHog](https://posthog.com/privacy) (hosted in the United States):

- **Basic app info:** a random installation ID (unrelated to your hardware or Microsoft account), app version, Windows version, and whether you installed from GitHub or the Microsoft Store.
- **Feature usage:** app launches, daily active usage, and high-level actions such as switching profiles, adjusting brightness, toggling HDR, using shortcuts, or checking for updates (including counts like number of monitors or profiles).
- **Errors and crashes:** failure stages, numeric system error codes, and basic crash locations in DisplayRig's source code (which may be saved locally briefly and uploaded on the next launch). Crash reports exclude error messages, full stack traces, and local file paths.

PostHog receives your IP address as part of the standard HTTPS connection. GeoIP location enrichment is disabled.

## What we never collect

DisplayRig does not send profile names, keyboard shortcut combinations, monitor names or serial numbers, display layout files, raw error messages, screenshots, or recordings.

Your layouts, settings, and exported diagnostic logs (**Save…** / **Create package…**) stay on your computer and are never uploaded automatically.

## Updates and links

The GitHub edition checks GitHub for updates independently of diagnostics. The Microsoft Store edition uses Microsoft's update services. Opening external links sends a request through your browser. See the [GitHub privacy statement](https://docs.github.com/en/site-policy/privacy-policies/github-general-privacy-statement) and [Microsoft privacy statement](https://privacy.microsoft.com/privacystatement).

## Contact and deletion requests

Data is retained according to our analytics project's retention settings. For privacy questions or to request deletion of your data, [contact the DisplayRig maintainer](https://github.com/bmrc01) or request a private contact method in the [issue tracker](https://github.com/bmrc01/DisplayRig/issues).

If you plan to request deletion, keep a private copy of your random installation ID from DisplayRig's local `analytics.json` file before turning sharing off. Never post it or any personal information in a public issue.

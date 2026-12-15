# Master Plan: Odin Browser

## Unverified

Each item below rests on a secondary source or could not be confirmed. Each one has the check that settles it and the phase that runs the check.

| # | Claim | What verifies it | Phase |
|---|---|---|---|
| U1 | Since Bug 1568994 the update URL is set at build time, not by the `app.update.url` pref (comment at `browser/app/profile/firefox.js:164`). The exact mechanism is unread. | Read `toolkit/mozapps/update/` at the pinned tag, then build with an Odin URL and watch `about:support` → Update. | 1 |
| U2 | A Windows x64 PGO release build cross-compiled on a 16-vCPU Blacksmith runner takes about 3 h or less. For comparison, Zen's full release run (all platforms, with PGO) took 5–6 h wall clock: run started 2026-12-10T08:18:33Z, updated 13:23:18Z (GitHub API). | Time an unmodified 162.0.1 build in CI. | 0 |
| U3 | Blacksmith rates (2-vCPU x64 at $0.004/min, 3,000 free 2-vCPU min/month) come from secondary sources. The estimate of $10–25/month is derived from them. | Read the Blacksmith pricing page and the first invoice. | 0 |
| U4 | SignPath Foundation accepts artifacts built on Blacksmith runners. Its rules require "fully automated" builds tied to the repository, and Blacksmith runners act as third-party runners. | Ask SignPath while applying. Fallback: run the final packaging job on a GitHub-hosted runner. | 0 |
| U5 | Forks may use Mozilla's AMO, Remote Settings and Shavar endpoints. Zen, LibreWolf and Floorp do so in practice; no Mozilla policy statement was found. | Email Mozilla (trademark and partnership contacts) and record the answer. | 0 |
| U6 | The Disconnect list license is unclear: disconnect.me says CC BY-NC-SA 4.0, while Mozilla's Shavar docs call it a GPL list. Odin is non-commercial, so either license allows use. | Recheck if the funding model ever changes. | — |
| U7 | A free fork may get its own Google Safe Browsing key under the non-commercial terms. No statement specific to forks was found. | Create the key and read the console's terms and quota. | 0 |
| U8 | The name "Odin" is free to use for a browser. Several ODIN marks exist in software classes 9 and 42 (Justia, UK IPO). This is not a legal clearance. | Search USPTO, EUIPO and UK IPO, and consult a trademark attorney before the public beta. | 0 |
| U9 | Firefox 163 ships 2027-01-12 (secondary sources). | Check `whattrainisitnow.com` or `product-details` when the date nears. | — |
| U10 | Fingerprinting protection cut unique users from 75% to 46%. Mozilla's page credits Firefox 143, while its blog post credits 145. | Not needed for the build; cite carefully. | — |
| U11 | Sentry's free plan accepts native minidumps, with a data region in the EU. | Read Sentry's pricing and data-residency docs when creating the project. | 0 |
| U12 | A local full build works on the reference dev machine (Windows 10, about 15 GB RAM). Mozilla's docs list no Visual Studio version. Zen's CI fetches a VS 2026 toolchain through `get_vs.py` with `build/vs/vs2026.yaml`. | Run `mach bootstrap` and `mach build` in Phase 0. | 0 |
| U13 | Quad9's DoH endpoint is `https://dns.quad9.net/dns-query` and its no-logging policy still applies. | Read quad9.net docs and test with `network.trr.mode=3` in a scratch profile. | 2 |
| U14 | Firefox's crash reporter can upload to a Sentry minidump endpoint unchanged, given the right URL build option. | Spike: force a crash with `MOZ_CRASHREPORTER_URL` set and see whether the event appears in Sentry. | 2 |
| U15 | The pref that disables Mozilla's privacy-preserving attribution is not `dom.private-attribution.submission.enabled` in 162. That name is absent from `StaticPrefList.yaml` at the pinned tag. | Search the 162 tree for its current name. | 2 |
| U16 | Mozilla's trademark guidelines allow a factual "based on Mozilla Firefox source code" credit in the About dialog. | Read mozilla.org/foundation/trademarks/policy and ask Mozilla if it stays unclear. | 1 |

## Objective

Build **Odin 1.0**, a public, open-source (MPL-2.0) desktop browser for Windows 10 and 11 (x64). It is a rebranded fork of Firefox Rapid Release with safe defaults and a customization layer of its own. It is for people who want a safe internet without having to configure one.

**Reframed from the seed (owner decisions, 2026-12-15).**
- **Engine:** the seed's "completely new engine" becomes a Gecko fork. Ladybird needed about 7 years and a funded team to reach alpha (2026-11-23, with no Windows build). Servo 0.9 scores about 12 on Speedometer 3.1.
- **Speed:** "shatters speed records" becomes *measured claims only*.

**Odin 1.0 is done when all of these hold:**
1. A signed installer from a public GitHub release installs Odin on clean Windows 10 22H2 and Windows 11 machines.
2. It auto-updates through signed MARs from Odin's own update feed.
3. Its first-run network traffic goes only to the endpoint allowlist (N3).
4. It passes every privacy-default test (F4).
5. It ships every customization feature in F11.
6. It benchmarks within ±3% of the same Firefox version (N2).
7. Odin has followed at least two consecutive Firefox releases within the N1 patch window.

## References

The owner supplied no references beyond the seed.

## Context

**Greenfield.** The project folder was empty on 2026-12-15.

**Reference dev machine** (2026-12-15):
- An 8-core, 16-thread laptop with about 15 GB RAM, running Windows 10.
- Rust 1.100.0, Git, Python and Node installed.

**Constraints that follow:**
- **No spaces in the build path.** Firefox will not build if the path to the source or MozillaBuild contains spaces ([windows_build.md, "Spaces in folder names"](https://raw.githubusercontent.com/mozilla-firefox/firefox/main/docs/setup/windows_build.md)). The project folder has a space in its name, so the Gecko tree lives at `C:\odin\src`. The Odin repo, which holds patches and tooling, can stay anywhere; the recommendation is to clone it to `C:\odin\odin` for consistency.
- **No Dev Drive.** Windows 10 can't use one (Dev Drive needs Windows 11, per the same doc).
- **Disk.** A full Gecko build needs 40 GB free (same doc). The reference machine has room for one source tree plus objdirs.
- **RAM.** About 15 GB is above Mozilla's 8 GB recommendation, but linking `xul.dll` with LTO is heavy. Local builds therefore skip LTO and PGO (Pitfall P7).

**Upstream state** (verified 2026-12-15):
- Firefox Release is **162.0.1**: tag `FIREFOX_162_0_1_RELEASE` on [github.com/mozilla-firefox/firefox](https://github.com/mozilla-firefox/firefox), and `browser/config/version_display.txt`.
- Nightly is 164.0a1 and Beta is 163.0b4. The last release was 2026-12-08 ([product-details](https://product-details.mozilla.org/1.0/firefox_versions.json)).
- Firefox has used a 2-week cadence since Firefox 155 on 2026-09-01 ([Mozilla](https://blog.mozilla.org/sumo/2026/08/19/firefox-new-release-cadence-and-what-to-expect/)).
- Firefox 162 fixed 114 security vulnerabilities ([MFSA 2026-136, via PC-Welt](https://www.pcwelt.de/article/3309272/firefox-162-behebt-mehr-als-100-schwachstellen.html)).

**Conventions to follow:**
- No comments in code, except license headers and constraints forced by external dependencies.
- Rust for Odin's own tooling (the owner's stack).
- Gecko-tree code follows Mozilla's style: ESM `.sys.mjs` modules, Fluent `.ftl` strings, `mach lint`.

## Requirements

### Functional

**F1. Reproducible source.**
- `forge apply` turns `forge.toml` (pinned upstream tag) plus `patches/series` plus `overlay/` into a Gecko tree at `C:\odin\src`.
- `mach build` then produces `odin.exe`.
- *Test:* in CI, two `forge apply` runs on the same commit produce identical `git diff --stat` output against the tag.

**F2. Branding.**
- Product name "Odin", vendor "Odin", app ID and profile folder `%APPDATA%\Odin`, and Odin icons and wordmark.
- No Mozilla or Firefox trademark in the user-visible name, icons or window titles.
- The About dialog credits Gecko and links to the source of the exact release (the wording waits on U16).
- *Test:* a Marionette test walks the main UI surfaces (`about:`, `about:preferences`, menus, installer pages) and checks that no visible text matches `/Firefox|Mozilla/`, except on allowlisted license and credit pages.

**F3. Web identity equals Firefox.**
- `navigator.userAgent`, `navigator.appName`, `navigator.vendor` and HTTP `User-Agent` are byte-identical to Firefox at the same version.
- *Test:* xpcshell compares them against the stock Firefox build of the pinned tag.

**F4. Privacy and security defaults.** These are shipped in `overlay/browser/app/profile/odin.js`. Each pref name was checked in Firefox 162.0.1 (`modules/libpref/init/StaticPrefList.yaml` and `browser/app/profile/firefox.js`):

| Pref | Firefox default | Odin | Why |
|---|---|---|---|
| `privacy.fingerprintingProtection` | false (SPL:18797) | true | Fingerprinting protection in all windows (owner decision) |
| `privacy.resistFingerprinting` | false (SPL:18781) | false | Balanced stance, no RFP |
| `browser.contentblocking.category` | "standard" | "strict" | Strict ETP |
| `privacy.query_stripping.enabled` | false (SPL:19050) | true | Strip tracking query parameters |
| `privacy.bounceTrackingProtection.mode` | 1 (SPL:19084) | 1 | Keep the default |
| `privacy.globalprivacycontrol.enabled` | false (SPL:18734) | true | California AB 566 requires a GPC setting from 2027-01-01 |
| `dom.security.https_only_mode` | false (SPL:5177) | true | HTTPS-Only mode |
| `network.trr.mode` | 0 (SPL:16536) | 2 | DoH first, system DNS as fallback |
| `network.trr.uri` | "" (all.js:3244) | Quad9 (U13) | Owner decision |
| `network.dns.echconfig.enabled` | true (SPL:17498) | true | Keep ECH on |
| `browser.ml.chat.enabled` | true (firefox.js:2410) | false | No AI chatbot calls |
| `app.normandy.enabled` | true (firefox.js:3179) | false | No remote experiments |
| Telemetry, Studies/Nimbus, Pocket, sponsored new-tab content, Mozilla VPN and Relay promos, attribution (U15) | on | off; telemetry also off at build (`MOZ_TELEMETRY_REPORTING` unset) | Zero telemetry |

- The default search engine is DuckDuckGo, set through `distribution/policies.json` `SearchEngines.Default`. The policy exists in 162 with no ESR-only gate (`browser/components/enterprisepolicies/Policies.sys.mjs:3403`).
- *Test:* a `test_odin_defaults.js` xpcshell test reads every pref above on a fresh profile.

**F5. Bundled uBlock Origin.**
- Installed as a distribution extension on first run and enabled by default.
- Updated through AMO like any add-on (U5).
- *Test:* Marionette on a fresh profile finds uBO active and a known ad URL blocked on a local fixture page.

**F6. Safe Browsing.**
- Google Safe Browsing v4 local lists use Odin's own key.
- The key goes in at build time with `--with-google-safebrowsing-api-keyfile` (`toolkit/moz.configure:1255`). The update URL includes `%GOOGLE_SAFEBROWSING_API_KEY%` (`modules/libpref/init/all.js:3384`).
- *Test:* `testsafebrowsing.appspot.com` shows the phishing and malware interstitials. Lists refresh within 30 minutes, as Google's terms require.

**F7. No telemetry.**
- The only network endpoints are the N3 allowlist.
- *Test:* the network-capture harness (Verification V3).

**F8. Opt-in crash reports.**
- The crash reporter asks after each crash. Its checkbox defaults to unchecked (`browser.crashReports.unsubmittedCheck.autoSubmit2=false`).
- Accepted reports upload as minidumps to Sentry's EU region.
- Crashes while a private window is open are never offered for upload.
- Server-side scrubbing rules drop URL and IP fields.
- *Test:* a forced crash (`about:crashparent`) followed by "send" produces a Sentry event. The same crash with a private window open shows no upload option.

**F9. Signed auto-updates.**
- The Mozilla updater verifies MARs signed with Odin's own keys. These replace `release_primary.der` and `release_secondary.der` in `toolkit/mozapps/update/updater/`.
- The update XML is served from Odin's static host (A3).
- The maintenance service updates silently on per-machine installs.
- *Test:* on a clean VM, 0.x.0 auto-updates to 0.x.1. A MAR signed with a wrong key is rejected.

**F10. Installer.**
- Mozilla's NSIS full installer, rebranded and Authenticode-signed through SignPath.
- Supports per-user and per-machine installs, silent install with `/S`, and uninstall that keeps the profile unless the user asks to remove it.
- *Test:* a VM script installs, launches, uninstalls and checks the registry and files.

**F11. Customization** (all in 1.0, owner decision).

- **F11a. Layout editor.**
  - Drag, drop and hide any toolbar item, extending Firefox's CustomizableUI.
  - Choose tabs on top or vertical (`sidebar.verticalTabs`, `firefox.js:2365`).
  - Choose the sidebar side, and a compact mode that auto-hides toolbars.
  - Reset to defaults.
  - *Test:* Marionette moves the URL bar into the sidebar, restarts, and the layout persists. Reset restores the default layout.
- **F11b. Workspaces.**
  - Named tab sets per window, each with an optional default container.
  - Switch with a click or a shortcut. Workspaces persist through SessionStore.
  - *Test:* create 3 workspaces with 5 tabs each, restart, and all 15 tabs come back in the right workspaces.
- **F11c. Themes.**
  - Built-in Odin themes, WebExtension themes, and a theme editor that writes a theme manifest from color tokens.
  - *Test:* applying an editor-made theme changes the computed toolbar color. Built-in themes pass WCAG 2.2 AA text contrast.
- **F11d. CSS mods registry.** Install CSS-only mods from the Odin Mods index.
  - Mods apply **only to browser-chrome documents**, never to web content.
  - Each mod can be turned on or off, exposes options as CSS variables, and declares the Odin versions it supports.
  - The sanitizer rejects remote `url()` and `@import`. Holding Shift at launch starts Odin with every mod disabled (safe mode).
  - *Test:* an installed mod restyles the toolbar, while `getComputedStyle` inside a web page is unchanged. A mod with `url(https://…)` is refused with an error.
- **F11e. Command palette.**
  - Opens on Ctrl+K, which is rebindable (A6).
  - Fuzzy search over every browser command, Odin action, open tab and workspace.
  - *Test:* typing "split" lists "Open in Split View" and runs it.
- **F11f. Key remapping.**
  - Uses Firefox's `about:keyboard` (`customkeys.html`, `browser/components/about/AboutRedirector.cpp:76`), extended to Odin actions.
  - Detects conflicts between bindings.
  - *Test:* remap New Tab to Ctrl+Alt+N and the old binding stops working. A conflicting binding shows a warning.
- **F11g. Export and import.**
  - Layout, workspace definitions (not their tabs), theme, mods list and keymap round-trip through one JSON file.
  - *Test:* export, import into a fresh profile, and the result matches.

**F12. Privacy dashboard.**
- An "Odin Shield" pane in `about:preferences` shows the status of every F4 protection, with per-site exceptions (ETP exceptions are built into Firefox).
- *Test:* toggling a protection there changes the matching pref.

**F13. Upstream tracking.**
- A scheduled workflow polls [product-details](https://product-details.mozilla.org/1.0/firefox_versions.json) `LATEST_FIREFOX_VERSION` every hour.
- On a new version it runs `forge rebase` and opens a pull request, or an issue that lists the conflicting patches.
- *Test:* a dry run against tag `FIREFOX_162_0_RELEASE` → `FIREFOX_162_0_1_RELEASE` opens a PR.

### Non-functional

**N1. Security patch latency.**
- An Odin build reaches the update feed within **48 h** of a Firefox security release.
- For a chemspill (an actively exploited bug), within **24 h**.
- Measured from the Mozilla advisory's timestamp to the update XML's publish time, logged per release in `docs/release-log.md`.

**N2. Performance parity.** On the reference laptop (this machine, on AC power, at rest), Odin compared with stock Firefox at the same version, using PGO+LTO release builds of both:
- Speedometer 3.1 and JetStream 3 medians of 5 runs within ±3%.
- Cold start to first paint within ±5%.
- Private working set with a fixed 10-tab set within ±5%.
- Page-load claim: published only if the p50 load time across a fixed 50-site news list improves by at least 10% with Odin's blocking compared with stock Firefox.

**N3. Network allowlist.**
- On first run and in 10 minutes of idle, the only hosts contacted are:
  - The Odin update host and the Odin mods index host.
  - `safebrowsing.googleapis.com`.
  - `dns.quad9.net`.
  - `addons.mozilla.org`, for uBO updates.
  - `firefox.settings.services.mozilla.com`, for Remote Settings security collections such as CRLite and blocklists.
  - Shavar, for tracking-protection lists (U5).
  - Captive-portal detection, pointed at an Odin host (A9).
- Anything else fails the test.

**N4. Accessibility.**
- All Odin UI is fully keyboard-operable and has accessible names.
- NVDA announces every control in the layout editor, palette, workspaces, mods manager and Shield pane.
- Built-in themes meet WCAG 2.2 AA contrast.

**N5. Mod safety.**
- Mods can't run script or fetch remote resources.
- A mod that fails to parse never blocks startup.
- Safe mode always works.

**N6. Compliance.**
- MPL-2.0 source is published for every binary at the same tag.
- uBO's GPLv3 source link is included in `about:license`.
- The Safe Browsing warnings follow Google's wording and attribution rules.
- The GPC setting is on from the first public build (AB 566 takes effect 2027-01-01).

**N7. Platforms.** Windows 10 22H2 and later, and Windows 11 x64.

## Edge Cases

| Req | Edge case | Expected behavior | Test |
|---|---|---|---|
| F1 | A patch no longer applies after an upstream bump | `forge rebase` stops, lists the failing patch and the conflicting files, and leaves the tree mid-rebase | Unit test with a fixture repo containing a conflicting hunk |
| F1 | The source path contains a space | `forge` refuses to run and prints the path rule | Unit test |
| F1 | Upstream deletes a file an overlay or patch touches | `forge apply` errors and names the file | Unit test |
| F2 | A new upstream string hard-codes "Firefox" | The branding test fails in CI before release | V1 Marionette test |
| F3 | Firefox changes its UA format | Odin inherits the change automatically; the test compares against the stock build, not a constant | xpcshell |
| F4 | A user changes a protected pref, then upgrades | Odin keeps the user's value, because defaults live only in the default branch | xpcshell: set a user pref, run an upgrade migration, check the value |
| F4 | Quad9 is down or blocked (captive network, corporate DNS) | Mode 2 falls back to system DNS. The Shield pane shows "DNS: fallback in use" | Network test with the TRR host blackholed |
| F4 | The OS has enterprise or parental-control DNS | Firefox's heuristics turn DoH off. Odin keeps that behavior and does not override it | Manual check with a policy set |
| F4 | HTTPS-Only on a site that has no HTTPS | Firefox's interstitial offers "Continue to HTTP site" as a per-site exception | Local HTTP fixture |
| F4 | Strict ETP breaks a site | A one-click per-site exception in the shield icon, and a "Report broken site" link that opens a prefilled GitHub issue | Marionette |
| F5 | AMO is unreachable on first run | The bundled uBO still works with its packaged lists, and the update is retried later | Network test with AMO blackholed |
| F5 | The user removes uBO | It stays removed after updates, because distribution add-ons respect uninstall | Marionette uninstall, then update, then check |
| F6 | No network for more than 30 min | Google's rules forbid warning on stale lists; Firefox's implementation enforces the 30-minute freshness rule | Manual check with an offline clock |
| F6 | The key's quota is exhausted | Lookups fail open, as in Firefox. Ask for a higher quota (terms allow it) when usage passes 70% | Monitor the Google console |
| F8 | A crash during private browsing | Upload is not offered | F8 test |
| F8 | Sentry is unreachable | The report is kept locally and offered again on the next start | Network test |
| F9 | Update download interrupted | The updater resumes or restarts. A partial MAR is never applied, because the signature is checked before staging | VM test cutting the network mid-download |
| F9 | Downgrade attempt (an older signed MAR) | Rejected by the updater's version check | Serve an older MAR |
| F9 | MAR certificate rotation | Ship the new certificate as `release_secondary.der` one release before switching signing keys | Drill in Phase 3 |
| F9 | A per-user install without the maintenance service | Updates apply on restart with a UAC-free path | VM test |
| F10 | Firefox is installed side by side | Separate install directory, profile, registry keys and default-browser registration | VM test |
| F10 | The install path has non-ASCII characters | Install and update work | VM test with `C:\Program Files\Odín` |
| F11a | Every toolbar item is hidden, including the URL bar | Ctrl+L and the palette still work, and the layout editor's reset is always reachable from the palette and the app menu | Marionette |
| F11a | Very long translated labels, or RTL (later locales) | Layout uses CSS logical properties so it mirrors correctly | Manual check with `intl.l10n.pseudo=bidi` |
| F11b | A workspace with 0 tabs | Shows the new-tab page. Deleting a workspace asks where its tabs go (move them or close them) | Marionette |
| F11b | 50 workspaces × 100 tabs | Switching takes under 200 ms; tabs not loaded since restart stay unloaded | Perf test |
| F11d | A malicious mod (remote `url()`, `@import`, oversized file, invalid UTF-8) | Rejected at install with a reason. Mod files are capped at 256 KB | Sanitizer unit tests and a fuzz corpus |
| F11d | A mod breaks after a Firefox DOM change | The mod's `odin_max` version gate turns it off automatically, and safe mode is always available | Integration test bumping the version |
| F11d | Registry index unreachable or tampered with | Installed mods keep working. The index is checked against pinned SHA-256 hashes per file, and a mismatch is refused | Network tamper test |
| F11e | No match in the palette | Shows "No results" plus a web-search action | Marionette |
| F11f | Binding a reserved OS key (Win+L) | Refused with a message | Marionette |
| F11g | Importing a file from a newer Odin, or a corrupted file | Unknown keys are ignored, a corrupted file is refused with no partial apply, and the current setup is backed up first | Unit tests |
| F13 | Two Firefox releases land before the first rebase merges | The workflow rebases onto the newest tag only | Workflow test |
| F13 | Chemspill dot-release (e.g. 162.0.2) | Takes the same path with priority labels and skips nightly checks | Workflow dry run |
| N2 | A benchmark regression above 3% | The release is blocked until it is explained (e.g. by a patch) or fixed | V4 |
| N3 | An upstream change adds a new endpoint | The allowlist test fails and blocks the release | V3 |
| N4 | Reduced motion or forced colors (Windows High Contrast) | Odin's animations respect `prefers-reduced-motion`. Custom UI uses system colors under `forced-colors` | Manual check with Windows settings |
| N4 | Dark mode | Every Odin surface has a dark variant that follows the OS | Screenshot test |
| F12 | A Shield toggle conflicts with an enterprise policy | The control is shown locked with "Managed by your organization" | Policy fixture |

## Tech Stack

| Layer | Choice | Pinned version | Serves |
|---|---|---|---|
| Engine and base browser | Firefox Rapid Release source | `FIREFOX_162_0_1_RELEASE`, bumped each release | F1–F13, N1, N2 |
| Fork tooling | `forge`, a small Rust CLI in the Odin repo wrapping `git am -3` and `mach` | Rust 1.100.0 | F1, F13 |
| Browser UI and Odin features | Gecko front end: ESM `.sys.mjs`, custom elements, CSS, Fluent | Same as the engine | F11, F12 |
| Content blocking | Firefox ETP Strict (Disconnect lists via Shavar) plus bundled uBlock Origin | Latest uBO on AMO at release, recorded in `forge.toml` | F4, F5 |
| Malware and phishing protection | Google Safe Browsing v4, Odin key | Firefox's built-in client | F6 |
| Encrypted DNS | Firefox TRR (DoH), Quad9 | Built in | F4 |
| Updates | Mozilla updater, MAR, maintenance service; static update XML | Built in | F9, N1 |
| Installer | Mozilla NSIS installer, rebranded | Built in | F10 |
| CI and release | GitHub Actions on Blacksmith 16-vCPU Ubuntu runners, cross-compiling Windows with Mozilla's win-cross toolchain (Zen's pattern) | Workflow pinned by SHA | N1, F1 |
| Code signing | SignPath Foundation (OSS) | — | F10, N6 |
| Crash reports | Firefox crash reporter → Sentry, EU region | SaaS | F8 |
| Mods registry | `odin-mods` GitHub repo plus a JSON index on GitHub Pages | Schema v1 | F11d |
| Tests | `mach xpcshell-test`, `mach mochitest`, Marionette, `cargo test` for forge | Built in | Verification |
| Benchmarks | crossbench (supports Firefox), Speedometer 3.1, JetStream 3 | crossbench HEAD at measurement time | N2 |

### Stack Verdict

**Engine: Firefox/Gecko fork (owner decision).**
- **Fit:**
  - F4 needs strong fingerprinting and tracking protection without patching the engine. Gecko ships Fingerprinting Protection, Total Cookie Protection (default since June 2022), query stripping and bounce-tracking protection as prefs ([Mozilla FPP](https://blog.mozilla.org/en/firefox/fingerprinting-protections/), [ETP docs](https://support.mozilla.org/en-US/kb/enhanced-tracking-protection-firefox-desktop)).
  - F5 needs full uBlock Origin. Gecko keeps MV2 and blocking webRequest ([Mozilla](https://blog.mozilla.org/en/products/firefox/firefox-manifest-v3-adblockers/)).
  - F11 needs a fully customizable UI. The Firefox front end is HTML/CSS/JS, so a UI patch costs no native compile, and artifact builds can skip compiling C++ and Rust entirely ([artifact builds](https://firefox-source-docs.mozilla.org/contributing/build/artifact_builds.html)).
  - The build fits this laptop: 8 GB+ RAM and 40 GB disk recommended.
  - Security: Fission site isolation since Firefox 95, Win32k lockdown since 100, and RLBox sandboxing for some libraries.
- **Rivals:**
  - *Chromium via CEF with a Rust shell.* Real fingerprinting protection needs Blink patches, which a prebuilt CEF can't take. Building CEF from source brings back Chromium's build needs: more than 16 GB RAM recommended (the reference machine has about 15) and VS 2026 ([Chromium Windows build](https://chromium.googlesource.com/chromium/src/+/main/docs/windows_build_instructions.md)). Chrome-style CEF is required for extensions, and MV2 is gone from Chromium (removed from the Chrome Web Store on 2026-08-31), so F5 fails.
  - *Chromium source fork, Brave-style.* Brave carries at least 1,663 patch files, and Chrome ships every 2 weeks. That is not sustainable for one person on this hardware.
  - *Servo.* It has no Windows sandbox, Cloudflare challenges don't pass, and its accessibility is behind a flag ([Servo 0.9](https://servo.org/blog/2026/12/11/servo-0.9.0-release/)). That fails "safe" and N4.
  - *Ladybird.* No Windows build and no embedding API.
  - *From scratch.* Years of team effort.
- **Cost:**
  - About 15–20% behind Chrome on Speedometer and JetStream (one secondary Windows VM test: Firefox 18.5 vs Chrome 22.3 on Speedometer 3.1; [computingforgeeks](https://computingforgeeks.com/best-web-browsers-for-windows-and-linux/)). Accepted by owner decision; N2 promises parity with Firefox, not Chrome.
  - Rebasing every 2 weeks. Mitigated by keeping patches small (P2) and automating rebases (F13).

**Base channel: Rapid Release, not ESR (owner decision).**
- **Fit:** N1 needs the newest fixes. Rapid Release gets them directly.
- **Rival:** ESR. Mullvad moved its alpha off ESR because each annual ESR rebase meant "many months of stressful work" ([Mullvad](https://mullvad.net/en/blog/2026/3/26/mullvad-browser-alpha-moves-to-firefox-rapid-release-and-adds-linux-arm-support)).
- **Cost:** 26 rebases a year, accepted with the owner working full-time.

**Fork directly, not Zen (owner decision).**
- **Fit:** one upstream, so N1 latency depends only on Odin.
- **Rival:** Zen. It is MPL-2.0, but still in beta (1.26b), and every Firefox fix would wait for Zen first.
- **Cost:** Odin rebuilds features Zen already has. Mitigation: MPL lets Odin reuse Zen files with their license headers kept.

**Fork tooling: `forge` (Rust) over patch files.**
- **Fit:**
  - F1 and F13 need a fork that can be rebased cheaply.
  - The patches-plus-overlay layout keeps the Odin repo small, so the free-disk-limited CI runners only fetch one shallow tag.
  - `git am -3` gives three-way conflict context.
  - The tool is Rust, which is the owner's stack.
- **Rivals:**
  - *Zen's Surfer.* Its npm page says prerelease, and an AUR thread reports breakage across Surfer versions.
  - *A full git fork, Tor Browser style.* Needs multi-GB clones on every CI run.
  - *quilt.* Not available on Windows by default.
- **Cost:** about 500 lines to own. Acceptable because it only orchestrates git and mach.

**Content blocking: ETP Strict plus bundled uBO.**
- **Fit:** F4 and F5 with zero engine patches. Mullvad Browser bundles uBO the same way ([Mullvad](https://mullvad.net/en/browser/mullvad-browser)).
- **Rival:** a native adblock-rust blocker (MPL-2.0). It would need a large Gecko patch on top of a blocker that already works.
- **Cost:** uBO is GPLv3. Distributing it unmodified with a source link satisfies that.

**Safe Browsing: Google v4 with Odin's key.**
- **Fit:** "safe internet" for average users. The local hash lists send only hash prefixes, and only on a match.
- **Rival:** turning it off (LibreWolf) weakens phishing protection, which the owner rejected.
- **Cost:** Google's terms are non-commercial only, which matches the donations-only model ([terms](https://developers.google.com/safe-browsing/terms)).

**Updates: Mozilla updater with MAR and NSIS.**
- **Fit:** F9 and F10 come free from the engine: signature-checked MARs, the maintenance service, and the existing installer ([MAR signing](https://wiki.mozilla.org/Software_Update:MAR_Signing_and_Verification)).
- **Rivals:**
  - *Velopack 1.2.161* and *Inno Setup* (the owner's convention). Both would replace a working, security-reviewed updater and lose the maintenance service and staged updates.
  - *WinSparkle 0.9.4* has no Rust crate.
- **Cost:** you own the MAR signing keys (P6).

**CI: Blacksmith runners (owner decision).**
- **Fit:** N1 needs releases within 48 h. Zen cross-compiles Windows from Linux on Blacksmith (`windows-release-build.yml:58,178-182`).
- **Rival:** free GitHub runners have 4 vCPU and 14 GB SSD ([GitHub docs](https://docs.github.com/en/actions/reference/runners/github-hosted-runners)), against the 40 GB a build needs. The local laptop isn't automated, so SignPath won't sign its output.
- **Cost:** about $10–25/month (U3). U4 is the open risk.

**Signing: SignPath Foundation.**
- **Fit:** free for OSI-licensed projects with automated builds ([signpath.org](https://signpath.org/)).
- **Rivals:**
  - *Azure Artifact Signing* is for individuals in the US and Canada only.
  - *OV certificates* cost $150–300 a year and need an HSM.
  - *EV certificates* no longer bypass SmartScreen ([Microsoft](https://learn.microsoft.com/windows/apps/package-and-deploy/code-signing-options)).
- **Cost:**
  - The publisher field shows "SignPath Foundation".
  - The team needs MFA everywhere and a published signing policy.
  - Each signing request needs manual approval, which adds minutes to every chemspill.

**Crash reports: Sentry, EU region (owner decision).**
- **Fit:** F8 with no server to run.
- **Rival:** self-hosted Socorro means running a whole service.
- **Cost:** a vendor holds the crash data, limited by opt-in and scrubbing.

## Architecture

```
Odin repo (GitHub, public, MPL-2.0)            C:\odin\src (Gecko tree, no spaces)
├─ forge.toml   upstream tag, version          ┌───────────────────────────────┐
├─ patches/series + *.patch  ──forge apply──▶  │ FIREFOX_162_0_1_RELEASE        │
├─ overlay/  (new files)     ──copy─────────▶  │ + Odin patches (small, few)    │
│   ├─ browser/branding/odin/                  │ + browser/components/odin/*    │
│   ├─ browser/components/odin/  (features)    │ + branding, prefs, policies    │
│   ├─ browser/app/profile/odin.js (prefs)     └──────────────┬────────────────┘
│   └─ distribution/ (policies.json, uBO xpi)                 │ ./mach build
├─ tools/forge/ (Rust CLI)                                    ▼
├─ .github/workflows/ (sync, build, release)              odin.exe / installer / MAR
└─ docs/ (release-log, signing policy, spikes)
```

### Odin feature modules (`browser/components/odin/`)

| Module | Responsibility | Built on |
|---|---|---|
| `OdinLayout.sys.mjs` | Layout editor, tab orientation, sidebar side, compact mode, reset | CustomizableUI, `sidebar.verticalTabs`, `sidebar.revamp` (`firefox.js:2355`) |
| `OdinWorkspaces.sys.mjs` | Workspace model, switching, persistence | SessionStore, tab groups (`browser.tabs.groups.enabled`, `firefox.js:1212`), contextual identities |
| `OdinThemes.sys.mjs` | Built-in themes, theme editor → theme manifest | WebExtension theme API |
| `OdinMods.sys.mjs` | Fetch index, verify SHA-256, sanitize CSS, store in `<profile>/odin-mods/`, load **only into chrome windows** with `windowUtils.loadSheet` on `browser.xhtml`, never `nsIStyleSheetService` USER_SHEET (that one also reaches content); version gates; safe mode | CSS parser (`InspectorUtils`) for sanitizing |
| `OdinPalette.sys.mjs` | Command registry (XUL `<command>` elements plus Odin actions, tabs, workspaces), fuzzy matching, UI | Panel UI |
| `OdinKeys` | Extends `about:keyboard` (customkeys) with Odin actions | `customkeys.html` |
| `OdinShield` | `about:preferences` pane: status of protections, exceptions, DNS fallback indicator | Preferences framework |
| `OdinMigration.sys.mjs` | Versioned profile migrations (prefs, mods schema) | `BrowserGlue` migration hook |

### Data model (profile, all local)

- `odin-layout.json`: `{ version, tabs: "top"|"vertical", sidebar: "left"|"right", compact: bool, customizableUIState }`.
- `odin-workspaces.json`: `[{ id, name, icon, containerId?, order }]`. Tabs carry a `workspaceId` in SessionStore's extra data.
- `odin-mods/index-cache.json` plus `odin-mods/<id>/<version>/mod.css` and `manifest.json`.
- Mod manifest: `{ id, name, version, author, license, odin_min, odin_max, files: [{ path, sha256 }], options: [{ var, type, default }] }`.
- Export file: `{ format: "odin-config", version: 1, layout, workspaces, theme, mods, keymap }`.

### Data flows

1. **Upstream sync** (`sync.yml`, hourly cron on a GitHub-hosted runner):
   - Fetch product-details. If there's a new version, `forge rebase FIREFOX_x_y_RELEASE`.
   - On success, push a branch and open a PR. On conflict, open an issue listing the patches.
2. **Release** (`release.yml`, on merge to `release`):
   1. Blacksmith job: `forge apply`.
   2. Cross-compile an instrumented build, run the PGO profile on Windows, then build the final PGO+LTO binary (Zen's `windows-profile-build.yml` and `windows-release-build.yml` pattern).
   3. Package: installer plus complete MAR.
   4. SignPath signs the PE files, then the installer.
   5. `signmar` with the Odin MAR key (GitHub environment `release`, owner approval required).
   6. Create a GitHub Release (binaries plus the source tarball of the exact tree).
   7. Publish the update XML to the update host.
3. **Client update:**
   - Odin polls the update URL (U1) and gets XML listing the newest complete MAR.
   - Download, verify the MAR signature with the embedded `release_primary.der`, stage, apply on restart (or silently through the maintenance service).
4. **Mods:**
   - The user opens the mods manager, which fetches `index.json` from the mods host.
   - Install: download the files, check SHA-256 against the index, sanitize, save, load into the chrome windows.
5. **Crash:**
   - The crash reporter shows its dialog, unchecked by default.
   - The user agrees and the minidump goes to the Sentry EU endpoint (U14).
   - Odin uploads debug symbols for each release in CI.

### Error handling

- `forge` exits non-zero with the failing patch or file name. It never leaves the tree silently half-applied: `git am --abort` is run, or the user is told how to continue.
- Mods: any failure turns that mod off and shows a notification. It never blocks startup.
- Updates: the updater's built-in fallbacks (signature failure → discard; partial failure → full MAR).
- Every network-dependent feature (index, Sentry, AMO) degrades and keeps working offline.

## Implementation Phases

**Phase 0: Spikes and accounts.** The answers here can change the plan.
1. Install MozillaBuild. Clone the Odin repo (empty) and bootstrap the Gecko source at `C:\odin\src`, checking out `FIREFOX_162_0_1_RELEASE`.
2. Build stock 162.0.1 locally (full build, no LTO or PGO). Record time and peak RAM (U12, P7).
3. Install Blacksmith on a public test repo. Cross-compile stock 162.0.1 for Windows x64 with PGO, following Zen's workflow. Record time and cost (U2, U3).
4. Apply to SignPath Foundation and confirm that Blacksmith-built artifacts are acceptable (U4).
5. Trademark search for "Odin" (U8). Register a domain for update, mods and docs hosting (A3).
6. Create the Google Safe Browsing key (U7) and the Sentry EU project (U11).
7. Email Mozilla about AMO, Remote Settings and Shavar use, and about the "based on Firefox" wording (U5, U16).

*Done when:* `docs/spikes.md` records local and CI build times, peak RAM, cost per release, SignPath's answer, the trademark result and the domain, and both builds launch.

**Phase 1: Fork skeleton and branding.**
1. Repo scaffold: `forge.toml`, `patches/`, `overlay/`, `tools/forge` (`fetch`, `apply`, `export`, `rebase`, `status`) with `cargo test` fixtures.
2. `overlay/browser/branding/odin/` (icons, `brand.ftl`, `brand.properties`, configure.sh), plus the `mozconfig` with `--with-branding=browser/branding/odin` and the app name and vendor.
3. Replace the MAR certificates with Odin's own, generated in Phase 0 and kept offline (P6). Set the update URL (U1).
4. Find and fix remaining user-visible "Firefox" strings through patches.
5. Write the About dialog credit (U16).

*Done when:* F1 and F2 tests pass, `about:support` shows Odin, the profile lives in `%APPDATA%\Odin`, and Odin runs side by side with Firefox.

**Phase 2: Privacy and security baseline.**
1. `odin.js` with the F4 prefs, and telemetry turned off at build time.
2. `policies.json` (search default, uBO distribution).
3. Remove UI entry points for Mozilla services: Accounts and Sync, VPN, Relay, Pocket, sponsored content, AI chat.
4. Safe Browsing key in the mozconfig.
5. Crash reporter URL and settings (U14). Quad9 (U13).
6. Build the network-capture harness (V3).

*Done when:* F3–F8 tests and the N3 allowlist test pass on a fresh profile, and `testsafebrowsing.appspot.com` shows warnings.

**Phase 3: Release pipeline.**
1. Workflows `sync.yml`, `build.yml` (PR checks: `forge` tests, `mach lint` on overlay files, artifact-build smoke test) and `release.yml`.
2. SignPath integration and the published signing policy (`docs/signing-policy.md`). MAR signing behind the GitHub environment approval.
3. Update host with XML generation. Sentry symbol upload.
4. Run the release drills: update 0.1.0 → 0.1.1 on clean Windows 10 and 11 VMs, wrong-key MAR rejection, downgrade rejection, certificate-rotation drill, and a `forge rebase` dry run onto the next Firefox release.

*Done when:* the F9, F10 and F13 tests pass and one real Firefox release is followed inside the N1 window, with the release log entry written.

**Phase 4: Customization I.**
1. OdinLayout (F11a).
2. OdinThemes plus the theme editor (F11c).
3. OdinPalette (F11e).
4. OdinKeys (F11f).
5. Run the N4 accessibility pass on each.

*Done when:* the F11a, c, e and f tests pass, an NVDA walkthrough is recorded, and contrast checks pass.

**Phase 5: Customization II.**
1. OdinWorkspaces (F11b).
2. OdinMods, with sanitizer, index, version gates and safe mode (F11d), plus the `odin-mods` registry repo with 3 first-party mods.
3. Export and import (F11g).
4. OdinShield pane (F12).
5. OdinMigration.

*Done when:* the F11b, d and g and F12 tests pass, the sanitizer fuzz corpus (at least 500 inputs) shows no bypass, and the 50×100 workspace performance test passes.

**Phase 6: Verification and public beta.**
1. Benchmark suite (V4) against stock Firefox, and publish `docs/benchmarks.md` with the method.
2. Security review: mods sanitizer, update chain, IPC-free design check, and `about:support` sandbox levels unchanged from Firefox.
3. Docs site with privacy policy, signing policy and known limitations.
4. Public beta (0.9).

*Done when:* N2 holds, the full test suite passes in CI, and the beta is published and auto-updates.

**Phase 7: Odin 1.0.**
1. Fix beta feedback.
2. Follow two consecutive Firefox releases within N1.
3. Release 1.0.

*Done when:* every criterion in the Objective is met.

**Ongoing: release duty** for every Firefox release and chemspill: merge the sync PR, release, and log the latency.

## Pitfalls

**P1. Spaces in the path break the Firefox build.**
- Source: the Windows build doc.
- Countermeasure: the Gecko tree lives at `C:\odin\src`, and `forge` refuses to run on paths with spaces.

**P2. Large patch sets drown a solo fork.**
- Source: Brave has at least 1,663 patch files, and Mullvad called ESR rebases months of work.
- Countermeasures:
  - Put features in new files (`overlay/`) and hook into upstream with the smallest possible patches.
  - Track patch count and size in CI and fail if they grow without an explanation.
  - Prefer prefs and policies over code changes.

**P3. Artifact builds can't change C++ or Rust.**
- Source: the artifact builds doc.
- Countermeasure: keep the front end in JS and CSS so day-to-day UI work uses artifact builds. Any native patch means a full build (~U12 time).

**P4. Every unusual setting splits the anonymity set.**
- Source: Brave dropped Strict fingerprinting mode because under 0.5% of users had it on and they stood out ([Brave](https://brave.com/privacy-updates/28-sunsetting-strict-fingerprinting-mode/)). Mozilla found 80% of unique users are identified by only 8–9 metrics ([fingerprinting.study](https://fingerprinting.study)).
- Countermeasures:
  - The web-facing surface (F3) stays identical to Firefox's.
  - Customization only touches browser chrome, which pages can't see. One side effect: window inner size changes, which every user's window size already does.
  - No niche privacy modes.

**P5. Remote Settings is security infrastructure, not telemetry.**
- It delivers CRLite, certificate blocklists and add-on blocklists.
- Countermeasure: keep it (N3 allowlist). Turn off only Nimbus and Normandy experiments.

**P6. Custody of the MAR signing key.**
- A stolen key can push malware to every user.
- Countermeasures:
  - Generate the key offline.
  - Store it as an encrypted GitHub environment secret that needs the owner's approval to use.
  - Keep a second (rotation) certificate in every build.
  - Rehearse the rotation (Phase 3).
  - Zen had to ship a release just because its Windows certificate was about to expire ([linuxcompatible](https://www.linuxcompatible.org/story/zen-browser-1154b-released)). Track certificate expiry dates.

**P7. RAM.**
- Linking `xul.dll` with LTO is heavy, and the reference laptop has about 15 GB.
- Countermeasures:
  - Local builds use `--disable-lto` with no PGO.
  - If linking runs out of memory, set `mk_add_options MOZ_PARALLEL_BUILD=8`.
  - Release builds run only in CI.

**P8. Microsoft Defender slows or breaks builds.**
- Source: Mozilla doc.
- Countermeasure: add Defender exclusions for `C:\mozilla-build`, `C:\odin` and `%USERPROFILE%\.mozbuild`.

**P9. CSS mods applied with `nsIStyleSheetService` USER_SHEET also restyle web pages.**
- That would be a fingerprinting and privacy leak.
- Countermeasure: load sheets per chrome window only, and test with F11d's content check.

**P10. Mods break when Firefox changes its DOM.**
- Every Firefox release can change the browser's internal DOM structure.
- Countermeasure: `odin_min`/`odin_max` version gates, safe mode, and only first-party mods at launch.

**P11. Safe Browsing terms.**
- Rules: warnings must be hedged, lists must be under 30 minutes old, and Google attribution goes only on Google-listed sites ([Appropriate usage](https://developers.google.com/safe-browsing/reference/Appropriate.Usage)).
- Countermeasure: keep Firefox's compliant UI and don't customize the warning text.

**P12. SmartScreen warnings on new releases.**
- A new signer has no reputation, and EV no longer bypasses SmartScreen.
- Countermeasure: sign consistently with one identity, and document the warning for early users.

**P13. Crash minidumps hold raw process memory, including private browsing data.**
- Source: [Mozilla bug 1733573](https://bugzilla.mozilla.org/show_bug.cgi?id=1733573).
- Countermeasure: F8's private-window exclusion and server-side scrubbing.

**P14. Hidden Mozilla features return with each release.**
- AI chat (`browser.ml.chat.enabled`), "Smart Windows" and new sponsored surfaces can come back.
- Countermeasure: the N3 allowlist test plus a per-release diff of `firefox.js` defaults (`forge status --pref-diff`).

**P15. GitHub Actions quotas.**
- Private repos have limited Actions minutes.
- Countermeasure: keep the Odin repo public, which makes standard runners free. Blacksmith bills separately.

**P16. California AB 566 starts 2027-01-01.**
- Source: [CPPA](https://cppa.ca.gov/announcements/2025/20251008_2.html).
- Countermeasure: GPC is on by default from the first build and has a visible switch in OdinShield.

## Verification

**V1. Unit and integration** (CI on every PR).
- `cargo test` (forge).
- `mach xpcshell-test browser/components/odin/test/xpcshell` (prefs, UA, migrations, sanitizer, export and import).
- `mach mochitest browser/components/odin/test/browser` (layout, palette, workspaces, mods, Shield).
- Marionette branding sweep.

**V2. Release VM suite** (per release, scripted with PowerShell on Hyper-V VMs of Windows 10 22H2 and Windows 11):
- Install, launch, update from N−1, rejection of wrong-key and downgrade MARs, uninstall.

**V3. Network allowlist.**
- Launch a fresh profile under a recording proxy (mitmproxy with Odin trusting a test CA in a test-only build), stay idle for 10 minutes, and compare the hosts seen with the N3 list.

**V4. Benchmarks.**
- crossbench runs Speedometer 3.1 and JetStream 3, 5 times each, Odin against stock Firefox of the same tag. The laptop is on AC with background apps closed.
- WPR measures cold start. A private working set is taken for the 10-tab set.
- The 50-site page-load test runs only before a page-load claim.

**V5. Accessibility.**
- NVDA walkthrough script per Odin surface.
- Keyboard-only run of every F11 test.
- Contrast check of the built-in themes.

**V6. Security.**
- Sanitizer fuzzing (a cargo-fuzz-style corpus run through an xpcshell harness).
- Update-chain drills (Phase 3).
- Check `about:support` → Sandbox against stock Firefox: no level lowered.

**Acceptance:** the Objective's seven criteria.

## Risks

| Risk | Likelihood | Impact | Mitigation |
|---|---|---|---|
| Rebase debt grows until N1 slips | Medium | High (users exposed) | P2 patch budget, F13 automation, overlay-first design, chemspill runbook |
| SignPath refuses Blacksmith-built artifacts (U4) | Medium | Medium | Final package-and-sign job on a GitHub-hosted runner; fallback to an OV certificate (~$150–300/yr) |
| A trademark conflict over "Odin" (U8) | Medium | High (forced rename after launch) | Clear the name in Phase 0, before any public build or domain spend |
| Mozilla objects to a fork using AMO, Remote Settings or Shavar (U5) | Low | High | Ask in Phase 0. Fallbacks: self-host uBO updates, mirror lists. CRLite has no easy substitute, which is a known gap |
| Google limits or revokes the Safe Browsing key | Low | Medium | Monitor quota and request increases early. Fallback: uBO malware lists plus Quad9's malware blocking |
| Owner unavailable during a chemspill | Medium | High | Document the release runbook. The automation leaves only merge, sign approval and publish |
| Blacksmith price or availability changes | Low | Medium | The workflow stays runner-agnostic; GitHub larger runners are the fallback |
| Sentry free tier limits or terms change | Low | Low | Crash upload is opt-in; switch to "save report and open a GitHub issue" |
| Benchmarks show a regression from Odin patches | Low | Medium | V4 blocks the release; bisect the patch series with `forge` |

## Out of Scope

- A new engine, a Servo track, and any engine patch made for speed.
- macOS, Linux, Windows ARM64, Android and iOS.
- Sync, Odin accounts, and any Odin cloud service beyond the update, mods and crash endpoints.
- Built-in VPN or Tor, and AI features.
- Privileged JS mods, and a self-run extension store (AMO is used).
- Locales other than en-US in 1.0.
- Enterprise policy tooling beyond what Firefox already offers.
- "Record speed" marketing.

## Assumptions

- **A1. Installer.** Odin uses Mozilla's NSIS installer and updater, not a custom installer such as Inno Setup, because the updater, the maintenance service and installer registration depend on it.
- **A2. Owner location.** It is irrelevant to signing because SignPath is location-independent. If SignPath declines, Azure Artifact Signing works only if the owner is in the US or Canada.
- **A3. Hosting.** A custom domain is registered in Phase 0, before any public build, because the update URL is baked into binaries. Update XML, the mods index and docs are served from GitHub Pages behind that domain.
- **A4. Repo layout.** The repo is `github.com/<owner>/odin`, public, MPL-2.0 for Odin's own files, and kept outside paths with spaces.
- **A5. Updates.** Only complete MARs at first. Partial (delta) MARs come once the release cadence is stable.
- **A6. Palette shortcut.** The palette opens on Ctrl+K, because Ctrl+Shift+P is Firefox's New Private Window. The search-bar focus that Ctrl+K used to have moves to the URL bar. Rebindable.
- **A7. Support links.** Links to support.mozilla.org stay for Gecko-level features. Odin-specific features link to Odin's docs.
- **A8. Locale.** en-US only for 1.0. Firefox language packs are not supported on Odin until tested.
- **A9. Captive-portal detection.** Pointed at an Odin-hosted `success.txt` on the Odin domain instead of `detectportal.firefox.com`.
- **A10. Mods at launch.** First-party mods only, with community submissions through PR review on `odin-mods` after 1.0.
- **A11. Crash reports from private windows.** Never offered, even with consent (F8).
- **A12. Benchmarks.** The reference hardware for N2 is this laptop. The page-load test uses a fixed list stored in the repo.
- **A13. Installer size.** No size budget is set. Firefox's installer size is the baseline.
- **A14. Odin's version numbers** are independent of Firefox's (Odin 1.0 on Firefox 16x). The About dialog shows both.

## Sources

- Firefox source, Windows build doc and spaces rule: https://raw.githubusercontent.com/mozilla-firefox/firefox/main/docs/setup/windows_build.md
- Firefox repo and tags: https://github.com/mozilla-firefox/firefox
- Firefox version feed: https://product-details.mozilla.org/1.0/firefox_versions.json
- Artifact builds: https://firefox-source-docs.mozilla.org/contributing/build/artifact_builds.html
- Firefox 2-week cadence: https://blog.mozilla.org/sumo/2026/08/19/firefox-new-release-cadence-and-what-to-expect/
- ESR schedule: https://whattrainisitnow.com/release/?version=esr
- Firefox 162: https://www.pcwelt.de/article/3309272/firefox-162-behebt-mehr-als-100-schwachstellen.html , https://phoronix.com/news/Firefox-162-Released
- Firefox Split View (149): https://www.theregister.com/2026/03/02/firefox_149_beta/
- Firefox Fingerprinting Protection: https://blog.mozilla.org/en/firefox/fingerprinting-protections/ , https://blog.mozilla.org/security/2026/11/10/open-research-stronger-privacy-making-firefox-users-harder-to-fingerprint/ , https://fingerprinting.study
- ETP: https://support.mozilla.org/en-US/kb/enhanced-tracking-protection-firefox-desktop
- Shavar and Disconnect: https://firefox-source-docs.mozilla.org/toolkit/components/antitracking/anti-tracking/tracking-lists/index.html , https://disconnect.me/trackerprotection/
- Firefox MV2 support: https://blog.mozilla.org/en/products/firefox/firefox-manifest-v3-adblockers/
- Chrome MV2 timeline: https://developer.chrome.com/docs/extensions/develop/migrate/mv2-deprecation-timeline
- Fission: https://www.mozilla.org/en-US/firefox/95.0/releasenotes/
- Win32k lockdown: https://bugzilla.mozilla.org/show_bug.cgi?id=1767999
- RLBox: https://hacks.mozilla.org/2021/12/webassembly-and-back-again-fine-grained-sandboxing-in-firefox-95/
- MAR signing: https://wiki.mozilla.org/Software_Update:MAR_Signing_and_Verification , https://firefox-source-docs.mozilla.org/update-infrastructure/index.html
- Mozilla trademarks: https://www.mozilla.org/en-US/foundation/trademarks/ , https://www.mozilla.org/en-US/about/partnerships/distribution/
- Zen Browser repo and workflows: https://github.com/zen-browser/desktop , https://www.npmjs.com/package/@zen-browser/surfer
- Mullvad Browser: https://mullvad.net/en/browser/mullvad-browser , https://mullvad.net/en/blog/2026/3/26/mullvad-browser-alpha-moves-to-firefox-rapid-release-and-adds-linux-arm-support
- Brave fingerprinting: https://brave.com/privacy-updates/28-sunsetting-strict-fingerprinting-mode/ , https://github.com/brave/brave-browser/wiki/Fingerprinting-Protections
- Brave patching: https://github.com/brave/brave-core/blob/master/docs/patching_and_chromium_src.md
- Safe Browsing terms and usage: https://developers.google.com/safe-browsing/terms , https://developers.google.com/safe-browsing/reference/Appropriate.Usage
- LibreWolf FAQ: https://librewolf.net/docs/faq/
- SignPath Foundation: https://signpath.org/ , https://signpath.org/terms
- Windows code signing options: https://learn.microsoft.com/windows/apps/package-and-deploy/code-signing-options
- GitHub-hosted runners: https://docs.github.com/en/actions/reference/runners/github-hosted-runners
- Blacksmith pricing: https://docs.blacksmith.sh/blacksmith-runners/pricing
- California AB 566: https://cppa.ca.gov/announcements/2025/20251008_2.html
- EDPB on ePrivacy Art. 5(3): https://edpb.europa.eu/system/files/2024-10/edpb_guidelines_202302_technical_scope_art_53_eprivacydirective_v2_en_0.pdf
- Crash dump privacy: https://bugzilla.mozilla.org/show_bug.cgi?id=1733573
- Chromium Windows build: https://chromium.googlesource.com/chromium/src/+/main/docs/windows_build_instructions.md
- Chrome two-week release: https://developer.chrome.com/blog/chrome-two-week-release
- CEF sandbox: https://chromiumembedded.github.io/cef/sandbox_setup
- Ladybird alpha and Rust: https://ladybird.org/posts/alpha , https://ladybird.org/posts/adopting-rust/ , https://ladybird.org/newsletter/2026-11-30
- Servo 0.9: https://servo.org/blog/2026/12/11/servo-0.9.0-release/
- JetStream 3: https://browserbench.org/announcements/jetstream3
- Speedometer 3.1: https://browserbench.org/Speedometer3.1/
- Windows browser benchmark (secondary): https://computingforgeeks.com/best-web-browsers-for-windows-and-linux/
- crossbench: https://chromium.googlesource.com/crossbench/+/HEAD/README.md
- Arc shutdown: https://techcrunch.com/2026/10/22/arc-browser-sunsets-december-22-as-the-browser-company-doubles-down-on-dia/
- ODIN trademarks (sample): https://trademark.justia.com/865/42/odin-86542570.html , https://trademarks.justia.com/owners/odin-labs-inc-4479168
- Velopack: https://github.com/velopack/velopack/releases
- WinSparkle: https://github.com/vslavik/winsparkle/releases

# Master Plan: Odin on Gungnir

This plan supersedes `master-plans/2026-12-15-odin-browser.md` (the Gecko-fork plan). The owner changed the engine direction on 2026-12-15, after that plan was confirmed. Decisions from the old plan that don't depend on the engine carry over where this plan says so.

Changed by the owners on 2026-12-30: Odin 1.0 ships in 13 languages (F17) instead of en-US only. Sync and accounts stay out of the product and are not planned.

## Unverified

| # | Claim | What verifies it | Phase |
|---|---|---|---|
| G1 | A Servo 0.9 release build fits the reference dev laptop (8 cores, about 15 GB RAM) and GitHub-hosted Windows runners. Servo publishes no build time, disk or RAM figures. Its own CI uses self-hosted Windows runners when available and falls back to GitHub-hosted ones (`.github/workflows/windows.yml:78-153`). | Time a local build and a CI build | 0 |
| G2 | In Servo's multiprocess mode, the content process holds only script and layout. Paint/WebRender, canvas, networking and storage stay in the main process. This decides how much of the Win32k-lockdown refactor is needed. | Read `components/constellation` and `components/servo`, then run the sandbox spike | 0 |
| G3 | One egui window can show a Servo `RenderingContext` and a CEF accelerated-OSR texture side by side. eframe has wgpu and glow backends; CEF's `accelerated_osr` imports into wgpu; Servo renders through WebRender (GL). | Composition spike | 0 |
| G4 | What CEF's Chrome bootstrap contacts by default (component updater, variations, Safe Browsing), and the current names of the switches that turn it off. | Network capture of the fallback process | 4 |
| G5 | Widevine in CEF: castLabs-style VMP signing is documented only for Electron. A Widevine licence for Odin is uncertain. | Ask castLabs and Google | 4 |
| G6 | The CPU cost of making canvas and WebGL readback deterministic. No published benchmark exists. | Benchmark in Phase 3 | 3 |
| G7 | The root cause of Cloudflare Turnstile failing on Servo (issue #34320, open). | Investigate, and contact Cloudflare's Browser Developer Program | 5 |
| G8 | Servo's WebDriver server covers the commands the compatibility crawler needs. A wiki page calls it a "minimal subset", and 79 WebDriver issues are open. | Crawler spike | 0 |
| G9 | windows-rs 0.101.0 lacks constants for Win32k lockdown, ACG, CIG and CFG mitigations, so their 64-bit masks must be defined by hand from the Microsoft Learn values. | Compile the sandbox spike | 0 |
| G10 | The current Inno Setup release is 7.1.1. `jrsoftware.org/isinfo.php` mentions both 6.7.4 and 7.1.1. | Read the download page | 1 |
| G11 | The support status of GStreamer 1.22.8 (the version Servo bootstraps), and the licensing and patent position of H.264/AAC through gst-libav. | Read GStreamer release notes; legal advice | 5 |
| G12 | The CrUX licence: Google says CC BY 4.0, while Tranco's site says CC BY-SA 4.0. | Read the CrUX methodology page | 0 |
| G13 | Servo's default user-agent string on Windows. | Read `components/config` | 3 |
| G14 | Every item carried over from the old plan is still open: the trademark search, SignPath accepting Blacksmith or GitHub-hosted runners, the Safe Browsing key's non-commercial terms, Sentry's EU free tier, and Quad9's DoH endpoint. | `docs/phase0-owner-steps.md` | 0 |

## Objective

Build **Odin 1.0**, a free, open-source (MPL-2.0) Windows 10 and 11 x64 browser. Its own engine, **Gungnir**, is an independent hard fork of Servo written in Rust and merges Servo's monthly releases. A Chromium fallback runs through CEF in a separate process and is used only for sites on a compatibility list or when the user clicks "Open in fallback". Odin's goals are uniform-by-construction privacy, a Windows sandbox as strong as Chromium's, speed shown by measurement, and deep customization in a native egui interface. The owner's long-term ambition is for Gungnir to become an industry-standard engine.

**Odin 1.0 is done when all of the following hold:**
1. **Compatibility.** Every site on a pinned CrUX top-1,000 snapshot passes the compatibility suite on Gungnir. The only exceptions are sites whose core function needs EME/Widevine; those pass in the fallback (A1).
2. **Sandbox.** Gungnir content processes run under LPAC, a job object, Win32k lockdown and CIG. Automated token and mitigation checks prove it (N5).
3. **Uniformity.** Two different Windows machines produce identical fingerprint hashes across the uniformity test suite (F6).
4. **Performance.** Speedometer 3.1 and JetStream 3 match or beat stock Firefox on the reference machine (A2).
5. **Distribution.** Odin installs from a signed Inno Setup installer and auto-updates through Ed25519-signed manifests.
6. **Maintenance.** Odin has stayed within the security-latency targets (N1) for two consecutive months.

## References

The owner supplied no references beyond the seed. The decisions were made over two grilling sessions on 2026-12-15. The superseded Gecko plan sits next to this file.

## Context

**Repository.** `github.com/inspectsoftware/odin` is public and MPL-2.0. On `main` it holds the README, LICENSE, `.gitignore`, the superseded plan and the Phase 0 docs (`docs/spikes.md`, `docs/phase0-owner-steps.md`). There is no code yet.

**Reference dev machine.** An 8-core, 16-thread laptop with about 15 GB RAM, Windows 10 x64, Rust 1.100.0, VS 2022 Build Tools with the Windows SDK, Git and Python.
- Servo needs the "C++ ATL for v143" component, LLVM/clang, CMake, Ninja, uv, GStreamer 1.22.8 and moztools 4.0. `mach bootstrap` installs most of these ([Servo book: Windows](https://book.servo.org/building/windows.html)).
- Servo pins Rust 1.99.1 (`rust-toolchain.toml`), so rustup installs that version alongside 1.100.

**Leftover from the Gecko plan.**
- A Firefox 162.0.1 source tree and a partial object directory at `C:\odin\src`, plus toolchains in `%USERPROFILE%\.mozbuild`. This plan doesn't use them (A12).
- MozillaBuild 4.2.1 is installed. Servo doesn't use it.

**Upstream Servo (verified 2026-12-15).**
- Release 0.9.0 (crate published 2026-12-10). Releases come about monthly, and each breaks the API. An LTS line is cut every 6 months.
- 585 commits from 67 contributors went into 0.9.0. The repo is about 2 GB, with about 23 MB of Rust (roughly 600k lines).
- Licence: MPL-2.0. Governed by Linux Foundation Europe.
- Servo forbids AI-generated issues, PRs and comments ([AI policy](https://book.servo.org/policy/ai-usage.html)).

**Gaps that shape this plan.**
- The Windows sandbox is missing: `content_process_sandbox_profile()` exits on Windows (`components/constellation/sandboxing.rs`).
- Multiprocess mode is off by default.
- MSE isn't implemented (#22416), and neither is EME (#27623).
- WebRTC, WebGL2, WebGPU, IndexedDB, service workers, IntersectionObserver, `execCommand`, container queries, multicol and writing-mode are all behind prefs that default to off (`components/config/prefs.rs`).
- Accessibility (AccessKit 0.25) is behind `accessibility_enabled=false`.
- Turnstile verification fails.
- DNS can't be plugged in (`net/connector.rs` uses the default `HttpConnector`).
- The HTTP disk cache is unfinished.
- WPT test-level pass rate is 67.3%.
- Speedometer 3.1 scores 11.84.
- Found while building the shell on 0.9.0, each needs a change in the engine:
  - The embedder isn't told whether a connection was verified, so Odin can't show a lock.
  - There is no interface for find in page or for downloads.
  - `LoadUrl` is dropped without a message while another load is pending, and a pending load can't be cancelled. The first half is fixed in `gungnir/`, see `GUNGNIR.md`.
  - Cookies reach the disk only on a clean exit. Fixed in `gungnir/`, see `GUNGNIR.md`.
  - The first click on an unfocused `<select>` opens its list and closes it at once, because every focus event except `blur` hides it (`htmlselectelement.rs`, `handle_event`). Odin repeats the press.
  - Without the `no-wgl` feature WebGL runs on the OpenGL driver itself. On an NVIDIA card every WebGL context crashed `nvoglv64.dll` and the whole browser with it, YouTube included. Odin builds with `no-wgl` (ANGLE on Direct3D 11). WebGL still runs in the main process, so a crash of a graphics driver still ends Odin.
  - Going back from a page that has not finished loading reports no load status for the page that returns. Odin asks it for `document.readyState`.
  - `mask-image` and `background-clip: text` are not drawn. Icons on Wikipedia are black squares, and the headline of atomalabs.org is a filled box.
  - Closing the browser could wait for ever, and cookies were lost with it. The causes and the fixes are in `gungnir/GUNGNIR.md`. As a last resort Odin ends itself after 10 seconds.
  - Without `config_dir`, `temporary_storage` still leaves a cache in `%TEMP%`, so private windows keep it off, together with IndexedDB.

**Strengths to build on.**
- Canvas 2D already renders on the CPU through `vello_cpu`, which helps uniformity.
- `WebViewDelegate::load_web_resource` intercepts every resource load, which is where content blocking hooks in.
- Content processes can already be launched on Windows, just without a sandbox.
- An AccessKit tree reaches the embedder through `notify_accessibility_tree_update`.
- There is a WebDriver server.

**Conventions.**
- No code comments beyond license headers and constraints forced by external dependencies.
- Rust everywhere in Odin, with egui for the UI.
- Installers are built with Inno Setup.

## Requirements

### Functional

**F1. Gungnir fork and upstream sync.**
- `inspectsoftware/gungnir` is a GitHub fork of `servo/servo`.
- A monthly workflow merges the newest Servo release tag into a `sync/<tag>` branch, runs the test gates and opens a PR.
- SpiderMonkey (`mozjs`) bumps track Firefox ESR security releases.
- *Test:* the sync workflow's dry run against 0.8.0 → 0.9.0 opens a PR with green checks.

**F2. Odin shell (egui).** One window holds tabs and a URL bar with search, history and bookmark suggestions.
- Navigation: back, forward, reload and stop.
- Page tools: find in page, zoom, a downloads manager, history, bookmarks, private windows, settings and the Shield panel.
- Import of bookmarks and history from Chrome, Edge and Firefox (A9).
- *Test:* an integration test drives the shell through AccessKit or UI automation.

**F3. Bifröst routing.**
- Each top-level navigation picks an engine before the request starts. The inputs are the signed compatibility list, the user's per-site override and the "Open in fallback" button.
- Iframes always use their parent's engine.
- Lookup takes 1 ms or less (p99).
- *Test:* a site on the list opens in the fallback, an unlisted site opens in Gungnir, the button reroutes the page and remembers the choice, and the router has a microbenchmark.

**F4. CEF fallback process.**
- `odin-fallback.exe` is CEF's `bootstrap.exe` renamed, and it loads `odin_fallback.dll`, which exports `RunWinMain`. This is CEF's M138+ sandbox layout, which cef-rs supports.
- The process starts only when the first fallback tab opens and exits 60 s after the last fallback tab closes.
- It renders through accelerated OSR into Odin's window and talks to Odin over IPC.
- Every fallback tab shows a persistent "Reduced privacy: fallback engine" badge.
- *Test:* opening a listed site starts the process, the badge shows, and the process exits after the idle timeout.

**F5. Shared logins.**
- Odin's cookie store is the canonical one.
- Before CEF loads a site, Odin pushes that site's cookies in with `SetCookie`. Changes come back through `CanSaveCookie` plus a `VisitUrlCookies` diff when the tab navigates away or closes.
- localStorage is synced only for an origin being handed over.
- *Test:* sign in to a test site on Gungnir, open it in the fallback and stay signed in, then sign out in the fallback and Gungnir reflects it.

**F6. Uniform by construction** (on for everyone). These values ship identical for all users:
- **Web fonts:** a bundled font set. System fonts are never exposed to web content.
- **Canvas 2D:** deterministic output through `vello_cpu` with bundled fonts.
- **WebGL:** normalized parameters and renderer string, and readback either deterministic or permission-gated (A3).
- **Timers:** fixed clamps (A4).
- **Hardware:** `navigator.hardwareConcurrency` fixed (A5).
- **Screen and window:** values rounded to fixed buckets, with letterboxing (A6).
- **User agent and platform:** one value for everyone (A7).
- **Locale:** Accept-Language follows the browser language only.
- **Consistency rule:** every reported attribute describes the same "Odin device", so no pair of values contradicts another (FP-Inconsistent risk).
- *Test:* the fingerprint suite (V3) produces identical hashes on two different machines and finds no inconsistent attribute pairs.

**F7. Content blocking.**
- `adblock` 0.13.7 checks every request through `load_web_resource` before it is sent.
- Lists: EasyList, EasyPrivacy and uBlock filters, self-hosted on Odin's domain and signed (N3).
- Cosmetic filtering through `user_content_manager` stylesheets and scripts.
- Per-site toggle in Shield.
- *Test:* known tracker requests are cancelled on fixture pages, and an exception lets them through.

**F8. Network privacy.**
- **DoH:** through `hickory-resolver` 0.26.4 to Quad9. This patches `net/connector.rs` to use `HttpConnector::new_with_resolver`. DoH is tried first, with system DNS as a fallback, and the Shield panel shows when the fallback is in use.
- **ECH:** on, using rustls 0.23.49 `EchMode::Enable` with HTTPS DNS records.
- **HTTPS-Only:** on, with an interstitial and per-site exceptions.
- **GPC:** every request carries `Sec-GPC: 1`.
- **Cookies:** third-party cookies are blocked and storage is partitioned by top-level site. CHIPS partitioned cookies are allowed.
- **Query stripping:** known tracking parameters are removed.
- *Tests:* the resolver test confirms DNS traffic goes to Quad9, the header test sees GPC, the partition test shows a third-party iframe can't see first-party storage, and the HTTP fixture shows the interstitial.

**F9. Safe Browsing.**
- Odin's own Rust client for Safe Browsing v5 in local-list mode, using Odin's API key.
- It keeps 4-byte SHA-256 hash prefixes, applies removals before additions, and honours `minimum_wait_duration`.
- Warnings use Google's required wording and attribution.
- A site is never flagged if the lists are older than 30 minutes.
- *Test:* `testsafebrowsing.appspot.com` pages show warnings, and stale lists suppress them.

**F10. Windows sandbox for Gungnir content processes.**
- **Containment:** LPAC with no capabilities, a job object (one active process, UI limits), and child-process creation blocked.
- **Mitigations:** Win32k lockdown, CIG enabled after the process has loaded its own DLLs, CFG and CET where the OS supports them. ACG is off while the JIT runs (A8).
- **IPC:** the IPC pipe is passed through `PROC_THREAD_ATTRIBUTE_HANDLE_LIST`.
- **Remoted services:** fonts go through a font proxy in the main process, GPU work stays outside content processes (G2), and accessibility trees travel over IPC.
- **Site isolation:** one content process per site.
- *Test:* the V5 checks read every content process's token and mitigation policies, and a red-team harness inside the content process tries to open a file, open a socket, call into Win32k and spawn a process. Every attempt must fail.

**F11. Telemetry and crashes.**
- No telemetry.
- Crash reports are opt-in for each crash. `crash-handler` 0.8.1 and `minidumper` 0.11.0 capture out of process, and `sentry` 0.49.6 uploads to an EU project.
- Crashes while a private window is open are never offered for upload.
- *Test:* a forced crash with consent appears in Sentry; with a private window open, nothing is offered.

**F12. Installer and updates.**
- An Inno Setup per-user installer (no admin needed) installs into `%LOCALAPPDATA%\Programs\Odin` and sets LPAC ACLs on the install directory. All binaries are Authenticode-signed through SignPath.
- `odin-update` fetches `manifest.json` together with an Ed25519 signature (`ed25519-dalek` 3.0.0). The manifest carries the version, an expiry date and the SHA-256 of each file.
- The updater refuses a downgrade or an expired manifest. It accepts either of two pinned keys, which allows key rotation.
- It stages files and swaps them on restart.
- *Test:* the VM suite covers a normal update, a tampered file, a wrong key, an expired manifest and a downgrade.

**F13. Customization** (carried over, rebuilt in egui).
- **F13a. Layout editor.** Tabs on top or vertical, every toolbar item movable or hideable, sidebar on either side, compact mode, reset.
- **F13b. Workspaces.**
- **F13c. Themes** and a theme editor.
- **F13d. Data-only mods.** TOML/JSON packs that can carry themes, fonts, spacing, layout presets, keymaps and palette commands. They are validated against a schema and cannot run code. They come from a registry index with a SHA-256 hash for every file, and holding Shift at startup disables them (safe mode).
- **F13e. Command palette** on Ctrl+K.
- **F13f. Key remapping** with conflict detection.
- **F13g. Export and import** of the whole setup as one file.
- *Tests:* each feature has its own scenario test, carried over from the old plan's F11 tests but rewritten for egui.

**F14. Shield panel.** Shows the state of every protection, which engine the page uses, the DNS mode, and blocked-request counts. It offers per-site exceptions.

**F15. Defaults.** DuckDuckGo as the search engine. Private windows that never write to disk.

**F16. Compatibility lab** (`xtask compat`).
- Pins a monthly CrUX top-1k snapshot, filtered to origins that return a 200 HTML document.
- For each site, drives Gungnir through WebDriver and the CEF/Chrome reference through CDP, from the same network with the same pre-seeded consent cookies.
- Records whether the page loaded, JS errors, a perceptual screenshot diff (SSIM) and DOM text parity, and runs a scripted key interaction.
- Outputs a pass/fail report plus the signed compatibility list that F3 uses.
- *Test:* rerunning against a fixed site corpus gives a stable verdict (flake rate under 2%).

**F17. Languages.**
- The interface ships in English, Russian, Ukrainian, German, Spanish, French, Polish, Italian, Portuguese, Turkish, Chinese, Japanese and Korean. The dictionaries come from the Electron version of Odin.
- The English text is the key. A missing translation shows the English text.
- The default follows the language of Windows. Settings can pick another one, and the change applies without a restart.
- Chinese, Japanese and Korean glyphs come from Windows fonts, loaded for the interface only and never exposed to web content (F6).
- *Test:* every dictionary has every key, and no text is cut in the main screens in any language.

### Non-functional

**N1. Security latency.**
- SpiderMonkey ESR security bump in Gungnir: within 7 days of Firefox ESR's release (upstream Servo has taken 1–7 days).
- Servo security fixes merged within 7 days.
- A CEF security build shipped within 3 days of its availability on `cef-builds`.
- Filter lists and the compatibility list refreshed daily.
- Every bump is logged in `docs/release-log.md`.

**N2. Performance** (reference machine, AC power).
- Speedometer 3.1 and JetStream 3 median of 5 runs at or above stock Firefox's (A2). Stretch goal: Chrome.
- Cold start to the first painted Odin window in 1 s or less.
- Bifröst lookup at most 1 ms (p99).
- Tab switch under 50 ms.
- Memory for the 10-tab set no higher than Chrome's.
- Odin claims speed only from published, reproducible measurements.

**N3. Network allowlist.** At idle the only endpoints are:
- Odin's domain (updates, compatibility list, filter lists, mods index).
- `safebrowsing.googleapis.com`.
- `dns.quad9.net`.
- Sentry (only after the user agrees).
- The fallback process, only while it runs; its Google endpoints are blocked or audited (G4).

**N4. Accessibility.**
- The egui UI exposes AccessKit trees; NVDA reads every control.
- Gungnir's web-content accessibility is turned on and finished, with an NVDA pass over the top-50 sites.
- WCAG 2.2 AA contrast for built-in themes.
- Built-in themes and every UI surface work fully from the keyboard.

**N5. Sandbox assurance.** CI and the release VM suite assert each content process's integrity level, AppContainer/LPAC status, job limits and mitigation policies with `GetProcessMitigationPolicy`.

**N6. Compliance.**
- MPL-2.0 source published for Gungnir and Odin at every release tag.
- GStreamer/FFmpeg (LGPL-2.1+) shipped as replaceable DLLs with their licence text.
- A credits and licences page covering Chromium/CEF (BSD and third-party), Servo/Stylo/WebRender/mozjs (MPL), filter lists (GPLv3 / CC BY-SA, with attribution) and the bundled fonts' licences.
- GPC on by default (California AB 566 from 2027-01-01).
- Safe Browsing terms followed.

**N7. Compatibility gate.** F16 must pass on all 1,000 sites, minus the EME exemptions (A1), before 1.0. The pass rate is tracked weekly in `docs/compat.md`.

**N8. Platforms.** Windows 10 22H2 and later, and Windows 11, x64.

## Edge Cases

| Req | Edge case | Expected behavior | Test |
|---|---|---|---|
| F1 | A monthly Servo merge conflicts with Gungnir patches | The sync PR lists conflicting files, and nothing ships until it is resolved. A security fix can be cherry-picked on its own | Sync workflow fixture |
| F1 | SpiderMonkey's yearly major bump, which took upstream about 5 weeks | Start on Firefox ESR's beta. The previous ESR line keeps getting security bumps until the switch | Release-log check |
| F3 | A Gungnir page navigates to a site on the fallback list | The tab switches engine at the top-level navigation, the badge appears, and history and back still work | Integration test |
| F3 | A user overrides a site to Gungnir and it breaks | A "Retry in fallback" banner appears, and the override is stored per site | Integration test |
| F3 | Signing in through a site on the other engine (SSO redirect) | Follows the F5 sync. A login redirect chain stays in the engine where it started until it completes | SSO fixture |
| F4 | The fallback process crashes | Its tabs show a "Fallback crashed, reload" page, and Odin keeps running | Kill-process test |
| F4 | CEF isn't installed or is corrupt | Odin works without it, and listed sites show "Fallback engine unavailable" with an option to open the site in Gungnir | Missing-DLL test |
| F5 | A cookie changes in both engines at once | The most recent change wins, by timestamp, and the conflict is logged | Race fixture |
| F5 | Private window with fallback | Uses an in-memory CEF request context (no `cache_path`), and nothing persists | Integration test |
| F6 | A site detects the uniform canvas as a bot | Expected. Odin's "device" stays consistent, the site goes on the compatibility list as `bot-detect`, and Odin contacts the vendor through Cloudflare's program | Compat lab tags |
| F6 | WebGL readback on a game or map site | Permission prompt (A3). If the user grants it, that site gets real GPU output and Shield notes the reduced uniformity | Fixture |
| F6 | The user zooms or resizes the window | Letterboxing keeps reported sizes in their buckets | Resize test |
| F7 | A filter-list update fails or is tampered with | The last good list stays and a bad signature is rejected | Tamper test |
| F7 | Blocking breaks a site | Per-site toggle and a "Report broken site" link | Fixture |
| F8 | Quad9 is unreachable, or a captive portal intercepts | Falls back to system DNS and Shield shows it. A captive-portal check against Odin's domain opens the login page | Blackhole test |
| F8 | Enterprise or parental DNS policy | Detect managed DNS (Windows NRPT or policy) and stay on system DNS | Policy fixture |
| F9 | Quota exhausted or API down | Fails open and Shield shows "Safe Browsing unavailable" | Mock server |
| F10 | A third-party DLL injected into a content process (antivirus, overlays) | CIG blocks it. The process keeps working, and a log entry names the DLL | Injection test |
| F10 | Font enumeration or rendering inside the sandbox | Served by the font proxy. Content processes never call DirectWrite system collections | Lockdown test |
| F10 | Windows 10 builds without LPAC or CET support | Any mitigation the OS lacks is logged. The minimum supported OS (22H2) has LPAC | VM matrix |
| F11 | Sentry unreachable | The report stays queued locally and is offered again next start | Network test |
| F12 | Update interrupted, or Odin running during the swap | Staged files are applied only on restart; a partial stage is discarded and downloaded again | VM test |
| F12 | Installing to a path with non-ASCII characters | Works, and the LPAC ACLs still apply | VM test |
| F13d | Malformed, oversized or future-schema mod | Rejected with a reason. Files are capped at 256 KB and unknown keys are ignored | Validator tests |
| F13a | Every toolbar item hidden | The palette (Ctrl+K) and reset stay reachable | UI test |
| F16 | Consent banners, geo variants, A/B tests, lazy loading | Pre-seeded consent, fixed region, multiple runs with diff masks, and a scroll-to-bottom step | Lab design |
| F16 | Site needs login for core content | Excluded from the automatic gate and checked by hand with test accounts. Listed in `docs/compat.md` | Manual |
| N2 | Uniform timers slow benchmark harnesses | Benchmarks run with the shipped configuration. A score is reported only if the harness completes | V4 |
| N4 | egui IME issues | Typing Chinese, Japanese and Korean into the address bar and settings must work through the Windows IME. Bugs in egui are fixed or patched before 1.0 | Manual, in all three languages |
| N4 | Reduced motion, high contrast, dark mode | The egui theme follows Windows settings, and animations respect reduced motion | Manual |

## Tech Stack

| Layer | Choice | Version (2026-12-15) | Serves |
|---|---|---|---|
| Engine | Gungnir, a hard fork of Servo | Based on `servo` 0.9.0; merged monthly | F1, F6–F10, F16 |
| JS engine | SpiderMonkey through `mozjs` | `mozjs` 0.28.0 / mozjs_sys 153.8 (0.29.1 / 153.9 available) | N1 |
| Fallback engine | Chromium through CEF, separate process | `cef` 158.1.1+158.0.7 (CEF 158.0.7) | F4, F5 |
| UI | egui and eframe (wgpu backend, pending G3) | 0.38.1 | F2, F13, F14 |
| GPU interop | wgpu | 31.0.1 | F4, G3 |
| Accessibility | AccessKit | 0.25.2 | N4 |
| Sandbox | `windows` crate (windows-rs) with Odin's own `odin-sandbox` crate | 0.101.0 | F10 |
| IPC | ipc-channel (Servo's) plus named pipes to the fallback | 0.23.2 | F4, F10 |
| Content blocking | `adblock` (adblock-rust) | 0.13.7 | F7 |
| DNS | `hickory-resolver` (DoH) | 0.26.4 | F8 |
| TLS | rustls (Servo's), ECH client | 0.23.49 | F8 |
| Safe Browsing | Odin's own v5 client | — | F9 |
| Crash reports | `crash-handler`, `minidumper`, `sentry` | 0.8.1, 0.11.0, 0.49.6 | F11 |
| Update signing | `ed25519-dalek` | 3.0.0 | F12 |
| Installer | Inno Setup | 7.1.1 (G10) | F12 |
| Code signing | SignPath Foundation | — | F12, N6 |
| CI | GitHub Actions; Blacksmith if Servo builds outgrow free runners (G1) | — | N1 |
| Compatibility lab | Servo WebDriver, `webdriver` crate, CDP for the reference | `webdriver` 0.54.0 | F16 |
| Top-sites list | CrUX top-1k rank bucket, pinned monthly | — | F16, N7 |

### Stack Verdict

**Gungnir (hard fork of Servo), owner decision.**
- *Fit:*
  - Rust and MPL-2.0, with an embedding API (`servo` 0.9) built for exactly this: a host app (Odin) that owns the UI.
  - Process separation already exists on Windows, which F10 needs.
  - Canvas renders on the CPU (`vello_cpu`), which makes F6 practical.
  - A request-interception hook serves F7 and F9.
  - Fast-moving upstream: about 600 commits a month, and Speedometer went from 7.66 to 11.84 between 0.6 and 0.9.
- *Rivals:*
  - Ladybird has no Windows build and no embedding API, and won't reach stable until 2028.
  - Writing an engine from scratch is years of team work.
  - Gecko can't be embedded.
- *Cost:*
  - Every gap listed under Context becomes Odin's work, most of all the Windows sandbox and the compatibility campaign toward the top-1,000 gate.
  - Servo's AI policy blocks upstreaming AI-assisted work, so Gungnir carries its patches and pays for that at each monthly merge.

**CEF fallback in its own process, owner decision.**
- *Fit:*
  - Embeddable, Chromium-grade compatibility for EME, Turnstile and WebRTC sites.
  - cef-rs supports the M138+ sandbox layout (`bundle-cef-app`, `RunWinMain`).
  - A separate process keeps Odin's main executable independent of CEF. The roughly 181 MB minimal CEF loads only when needed, and a fallback crash can't take down Odin.
- *Rivals:*
  - Gecko has no desktop embedding.
  - WebView2 is controlled and updated by Microsoft and offers no privacy controls.
  - Running Odin as a DLL inside CEF would load CEF at every startup.
- *Cost:*
  - Cookie sync is eventually consistent, because CEF has no cookie-change events.
  - CEF lags Chrome by about 2 days on point releases and more than a week on major releases.
  - Odin must audit the Chrome bootstrap's background services (G4).

**egui UI, owner decision.**
- *Fit:*
  - The owner's chosen toolkit.
  - AccessKit is on by default in eframe.
  - Immediate mode suits a layout editor whose structure changes at runtime.
  - The UI never depends on Gungnir's own rendering bugs.
- *Rivals:*
  - HTML rendered by Gungnir would let CSS mods work, but the UI would wait on Gungnir's stability and accessibility.
  - Slint has a declarative UI, but the owner chose egui.
- *Cost:*
  - Known IME bugs, which F17 needs fixed for Chinese, Japanese and Korean.
  - Mods become data-only.
  - Compositing Servo's GL output and CEF textures into one window is unproven (G3, Phase 0 spike).

**Odin's own sandbox on windows-rs.**
- *Fit:* F10 needs LPAC, job objects, a Win32k-lockdown policy and the handle list. All of these are reachable through the `windows` crate, with masks defined by hand where constants are missing (G9).
- *Rivals:*
  - gaol has no Windows backend.
  - birdcage covers only Linux and macOS, is GPL and is archived.
  - rappct is a 7-star AppContainer launcher, useful as a reference only.
  - Chromium's `sandbox/win` needs `//base` and Chromium's clang/libc++ (CEF itself stopped shipping it as a library).
- *Cost:* Odin owns security-critical code. Mitigate with the V5 assertions, the red-team harness and a written threat model.

**Inno Setup and an Ed25519-signed Rust updater, owner decision.**
- *Fit:* a mature, scriptable installer with per-user installs. F12's signed manifest with expiry and downgrade checks covers what TUF's rollback and freeze protections cover, sized for one product.
- *Rivals:*
  - Velopack 1.2.161 has a Rust crate and delta updates, but its update-integrity model is unverified for this threat model.
  - Mozilla's updater went with Gecko.
- *Cost:* no delta updates in 1.0, so full downloads of roughly 250 MB or more including CEF (A10).

**adblock-rust, hickory-resolver, rustls ECH, own Safe Browsing client.**
- *Fit:*
  - adblock-rust is MPL-2.0, proven in Brave, and its 0.13.7 release came out 2026-12-10.
  - hickory-resolver ships DoH features (`https-ring`).
  - rustls is already Servo's TLS library, and it supports ECH on the client side.
  - No mature Safe Browsing v5 crate exists (`safebrowsing` 0.1.0 has about 400 downloads), so Odin writes its own client against Google's v5 reference.
- *Cost:* the Safe Browsing client is new security-relevant code; spec-conformance tests reduce the risk.

**CrUX top-1k as the gate list.**
- *Fit:* real origins loaded by Chrome users, per-country data, and a permissive licence (G12).
- *Rivals:*
  - Tranco mixes in CDN, API and typo domains from DNS sources.
  - Cloudflare Radar data is non-commercial and DNS-based.
- *Cost:* sites are unordered within the bucket, which doesn't matter for a pass/fail gate.

## Architecture

```
odin.exe  (browser / broker process, unsandboxed, Medium IL)
 ├─ egui UI (eframe)  ── AccessKit ── NVDA
 ├─ Bifröst router  ── compat list (signed, daily)
 ├─ Gungnir embedder (servo crate): constellation, net (adblock, DoH, SB, HTTPS-only, GPC),
 │   storage, cookie store (canonical, partitioned), paint/WebRender (G2), font proxy
 ├─ profile store (SQLite): history, bookmarks, settings, permissions
 ├─ odin-update client, crash monitor client
 │
 ├──IPC (ipc-channel)──▶ gungnir content process ×N  (one per site)
 │                         LPAC + job + Win32k lockdown + CIG (+ACG when JIT off)
 │                         script (SpiderMonkey) + layout
 │
 ├──IPC (named pipe + DXGI shared textures)──▶ odin-fallback.exe (CEF bootstrap + odin_fallback.dll)
 │                                              CEF browser/renderer/GPU processes (CEF sandbox)
 │
 └──▶ odin-crash.exe (minidumper server) ──(consent)──▶ Sentry EU
```

### Repositories and crates

- `inspectsoftware/gungnir`: a fork of servo/servo. Gungnir's patches live on `main`, and upstream merges arrive through `sync/*` PRs. A `GUNGNIR.md` file lists every divergence from Servo.
- `inspectsoftware/odin` is a Cargo workspace:
  - `odin-app`: the egui shell. `odin-bifrost`: the router and compatibility list. `odin-fallback`: the cdylib with `RunWinMain`.
  - `odin-sandbox`: LPAC, job objects, mitigations and the launcher. `odin-net`: the adblock, DoH, Safe Browsing and HTTPS-only hooks. `odin-privacy`: uniformity profiles and the font set.
  - `odin-lang`: dictionaries and the choice of language. `odin-profile`: storage, and cookie handover between the two engines (F5). `odin-mods`: schema, validator and registry. `odin-update`. `odin-crash`.
  - `xtask`: `compat`, `bundle`, `release` and `sign-manifest`.
  - `installer/odin.iss`.
- Gungnir is pulled in as a git dependency pinned by commit.

### Key interfaces

- **Router:** `Bifrost::route(top_level_url) -> Engine::{Gungnir, Fallback(Reason)}`. Reads a compiled in-memory map from the signed `compat.json`, which has the shape `{version, generated, entries: [{site, reason, since}]}`.
- **Fallback IPC messages:** `Navigate`, `Resize`, `Input`, `FrameReady{shared_handle}`, `CookiesPush{site, cookies}`, `CookiesChanged{site, cookies}`, `TitleChanged`, `LoadState`, `Crashed`.
- **Sandbox launcher:** `odin_sandbox::spawn(profile: SandboxProfile, exe, args, handles) -> Child`. `SandboxProfile` sets the token, LPAC, job limits, the mitigation mask and delayed mitigations.
- **Update manifest:** `{product, version, channel, expires, files: [{path, sha256, size}], min_updater}`, followed by an Ed25519 signature over the canonical JSON bytes.
- **Mod pack:** `{id, name, version, odin_min, odin_max, kind: theme|layout|keymap|palette|bundle, files: [{path, sha256}]}`, validated against a JSON Schema.

### Data (profile at `%LOCALAPPDATA%\Odin\Profiles\<id>\`)

- `odin.sqlite`: history, bookmarks, permissions and site overrides.
- `cookies.sqlite`: canonical cookies, keyed by `(partition_site, host, name, path)`.
- `storage/`: Gungnir web storage. `fallback/`: CEF `cache_path`.
- `layout.toml`, `workspaces.toml`, `keymap.toml`, `mods/`.
- Private windows: everything is held in memory.

### Error handling

- **Engine processes:** any crash is contained to its tabs and shows a reload page. The router falls back only by user choice or the list, never silently.
- **Network services:** every one (Safe Browsing, lists, DoH, updates) fails open on availability and closed on integrity. If a service is down, browsing continues and Shield shows the state. A bad signature always means rejection.

## Implementation Phases

### Phase 0: Spikes and accounts

**Steps:**
1. Fork `servo/servo` to `inspectsoftware/gungnir`. Clone it to `C:\odin\gungnir` and run `mach bootstrap` and a release build. Record the time and peak RAM (G1).
2. **Composition spike:** a minimal eframe app showing one Servo WebView and one CEF OSR view in a separate process, side by side (G3).
3. **Sandbox spike:** launch a Servo content process under LPAC, a job object and Win32k lockdown, then list what breaks (G2, G9).
4. **Crawler spike:** run the stock Servo 0.9 WebDriver against 20 sites (G8). Then run the first baseline compatibility run across the pinned CrUX top-1k list.
5. **Owner accounts:** the steps in `docs/phase0-owner-steps.md` that still apply (domain, trademark, SignPath, Safe Browsing key, Sentry), plus applying to Cloudflare's Browser Developer Program. The email to Mozilla is no longer needed.
6. **CI:** time a Gungnir build on GitHub-hosted Windows runners, and use Blacksmith if it doesn't fit.

**Done when** `docs/spikes.md` records:
- build times and peak RAM, local and in CI;
- whether the composition spike worked;
- the list of what breaks under the sandbox;
- WebDriver coverage gaps;
- **the baseline top-1k pass rate**.

The roadmap in Phase 5 gets re-estimated from these numbers.

### Phase 1: Foundations

**Steps:**
1. Create the workspace skeleton.
2. Build the Gungnir sync workflow (monthly merge PR) and the mozjs bump workflow.
3. Build the egui shell: tabs, URL bar, navigation, history and bookmarks, in all languages of F17.
4. Profile store.
5. Inno Setup installer, `odin-update`, the signing pipeline (SignPath plus the Ed25519 manifest) and the release workflow. These come early so the developer dogfoods real updates from day one.

**Done when:**
- F1 and F2 basics and F12 pass;
- Odin 0.1 installs and auto-updates to 0.1.1 on a clean VM;
- the sync dry run passes.

### Phase 2: Security core

**Steps:**
1. `odin-sandbox`, with LPAC, job objects and mitigations.
2. Turn on multiprocess and site-per-process.
3. Font proxy and accessibility over IPC. Move GPU work out of content processes if G2 shows it there.
4. CIG enabled after startup.
5. `odin-net`: DoH, ECH, HTTPS-Only, GPC, partitioned cookies, third-party cookie blocking and query stripping.
6. Safe Browsing v5 client.
7. adblock-rust with the signed lists.
8. Crash reporting.

**Done when** the F7–F11 and N5 tests pass, the red-team harness fails every escape attempt, and the N3 allowlist test passes.

### Phase 3: Uniformity

**Steps:**
1. Bundled font set, with no system fonts for web content.
2. Deterministic canvas.
3. WebGL normalization and readback permission.
4. Timer clamps.
5. Screen buckets and letterboxing.
6. hardwareConcurrency and the UA profile.
7. The fingerprint suite (V3): run it on two or more different machines and check consistency across APIs. Benchmark the CPU readback cost (G6).

**Done when** F6 passes with identical hashes across machines and no inconsistent attribute pairs, and N2 shows no more than a 5% regression from uniformity.

### Phase 4: Bifröst and fallback

**Steps:**
1. `odin-fallback` (cef-rs, `bundle-cef-app`) with accelerated OSR into the shell.
2. Router and signed compatibility list.
3. "Open in fallback" button and the badge.
4. Cookie and localStorage sync.
5. Harden CEF: switches plus a network capture (G4).
6. Widevine inquiry (G5).

**Done when** the F3–F5 tests pass, the fallback's idle network traffic contains only audited endpoints, and SSO fixtures work across engines.

### Phase 5: Compatibility campaign

This is the longest phase. It can overlap Phase 6.

**Steps:**
1. Weekly F16 runs, with failures triaged into engine work items.
2. Feature work driven by the failure list. Expected items, from Servo's defaults:
   - MSE (YouTube-class sites)
   - WebRTC (`gstwebrtc` exists)
   - IndexedDB
   - Service workers
   - IntersectionObserver
   - `execCommand` / contenteditable stability
   - Container queries, multicol, writing-mode
   - WebGL2
   - The HTTP disk cache
   - The Turnstile fix (G7)
3. Every fix lands in Gungnir with a WPT or regression test.

**Done when** N7 passes (1,000 sites minus the EME exemptions) on two consecutive weekly runs.

### Phase 6: Customization and Shield

**Steps:**
1. F13a–g in egui.
2. Data-mod schema, validator and registry repo (`odin-mods`) with 3 first-party packs.
3. Shield panel (F14).
4. Import from Chrome, Edge and Firefox.

**Done when** the F13 and F14 tests pass, the mod validator fuzz corpus (at least 500 inputs) produces no panics or accepted invalid packs, and keyboard-only and NVDA runs are recorded.

### Phase 7: Performance, accessibility, beta

**Steps:**
1. Performance campaign toward N2: profile with samply or WPR, add parallel layout threads, measure against Firefox and Chrome, and publish `docs/benchmarks.md`.
2. NVDA pass over the top-50 sites (N4).
3. Security review: sandbox threat model, updater, Safe Browsing client and IPC fuzzing.
4. Public beta.

**Done when** N2 and N4 pass and the beta auto-updates for 2 weeks.

### Phase 8: Odin 1.0

**Done when** every criterion in the Objective is met.

### Ongoing duty

- Monthly Servo merge.
- SpiderMonkey ESR bumps.
- CEF security builds.
- Daily filter and compatibility list refresh.
- Weekly compatibility runs.

## Pitfalls

**P1. No sandbox on Windows.** Servo's content processes on Windows are unsandboxed. Under Win32k lockdown, anything that loads user32, DirectWrite, COM or the GPU fails. Firefox could only lock down after WebRender moved all drawing out of content processes ([Mozilla](https://hacks.mozilla.org/2022/05/improved-process-isolation-in-firefox-100/)).
- *Countermeasures:* the G2 spike first, a font proxy, and accessibility over IPC.

**P2. LPAC needs ACLs.** "ALL RESTRICTED APPLICATION PACKAGES" must be granted access to every file the content process loads, including Odin's install directory ([Chromium sandbox doc](https://chromium.googlesource.com/chromium/src/+/HEAD/docs/design/sandbox.md)).
- *Countermeasure:* the Inno Setup installer and the updater set these ACLs after every file swap.

**P3. CIG blocks Odin's own non-Microsoft DLLs.**
- *Countermeasure:* enable it after startup with `SetProcessMitigationPolicy`, once Odin's own DLLs are loaded, as Chromium does.

**P4. JIT vs ACG.** SpiderMonkey's JIT writes executable memory, so ACG and the JIT can't run in the same process (A8).

**P5. SpiderMonkey's yearly ESR jump.** Upstream took about 5 weeks for 153, with MSVC/lld breakage.
- *Countermeasures:* start on ESR beta, and keep the old ESR patched until the switch.

**P6. Monthly merge debt.** Upstream lands about 600 commits a month, and Servo's AI policy prevents upstreaming AI-assisted patches.
- *Countermeasures:* keep Gungnir's patches small and listed in `GUNGNIR.md`, put new subsystems in new crates, and merge every month without skipping.

**P7. Uniform values must not contradict each other.** Mismatched outputs get flagged by Picasso-style canvas challenges and FP-Inconsistent attribute pairs ([Picasso](https://research.google/pubs/pub45581/), [FP-Inconsistent](https://arxiv.org/abs/2406.07647)).
- *Countermeasure:* one consistent "Odin device" profile, tested by V3.

**P8. A system font with the same name can override a bundled font** ([Tor #18097](https://trac.torproject.org/projects/tor/ticket/18097)).
- *Countermeasure:* web content loads fonts only from Odin's bundle, by file, never by system name.

**P9. Timer clamps.** 100 ms breaks animations. 16.667 ms is Firefox RFP's tested compromise (`nsRFPService.cpp`), but Speedometer must still run (A4).

**P10. Bot detection.** Cloudflare lists heavily modified engines as unsupported or "best-effort" ([Cloudflare](https://developers.cloudflare.com/cloudflare-challenges/reference/supported-browsers/)).
- *Countermeasure:* join the [Browser Developer Program](https://blog.cloudflare.com/announcing-the-cloudflare-browser-developer-program) in Phase 0.

**P11. Widevine.** An open-source independent browser was refused before, and Zen is still waiting.
- *Countermeasure:* keep EME sites in the fallback and outside the gate (A1).

**P12. No cookie-change events in CEF.** Login redirect races are possible.
- *Countermeasure:* a redirect chain stays in one engine (F3 edge case).

**P13. CEF's Chrome bootstrap runs Chrome's background services** (component updater, possibly variations).
- *Countermeasures:* switches plus an N3 capture (G4).

**P14. GStreamer and FFmpeg are LGPL, and old (1.22.8).**
- *Countermeasures:* ship them as replaceable DLLs, plan an upgrade, and get legal advice on codecs (G11).

**P15. Top-sites lists contain non-browsable domains.**
- *Countermeasure:* filter to 200 HTML documents (F16).

**P16. egui IME bugs.** These limit Chinese, Japanese and Korean input, which F17 needs.
- *Countermeasure:* test the IME in Phase 1 with the address bar, and carry a patch for egui if upstream has no fix.

**P17. The 15 GB machine.** Linking Servo, mozjs and WebRender in release mode may come close to the RAM limit.
- *Countermeasures:* sccache, `CARGO_BUILD_JOBS=8` if linking runs out of memory, and release builds in CI.

**P18. Servo's monthly API breaks.** Gungnir pins its own fork, so Odin sees only the breaks you merge. Odin's embedder code must be updated in the same sync PR.

## Verification

**V1. Unit and integration** (every PR):
- `cargo test` for the Odin crates.
- Gungnir WPT subsets touched by the PR, plus `./mach test-unit`.
- egui UI scenario tests.
- Router microbenchmark.

**V2. Release VM suite:**
- Windows 10 22H2 and Windows 11.
- Install, update, tampering, downgrade, wrong key and expired manifest.
- Fallback process lifecycle.
- Uninstall.

**V3. Fingerprint suite:**
- Collects canvas, WebGL, audio, fonts, timers, screen, navigator, UA and client hints.
- Compares hashes across at least 2 machines.
- Runs FP-Inconsistent-style pair checks.

**V4. Benchmarks:**
- Speedometer 3.1 and JetStream 3, 5 runs each, Odin against stock Firefox and Chrome on the reference machine.
- WPR cold start.
- Memory for the 10-tab set.

**V5. Sandbox assertions:**
- A token and mitigation dump for every content process.
- The red-team escape harness.

**V6. Compatibility lab:** F16 runs weekly, with results in `docs/compat.md`.

**V7. Network allowlist:** a 10-minute idle capture compared against N3, run with and without the fallback.

**V8. Accessibility:** NVDA scripts for the UI and the top-50 sites, plus a keyboard-only run.

**Acceptance:** the six Objective criteria.

## Risks

| Risk | Likelihood | Impact | Mitigation |
|---|---|---|---|
| A solo developer can't close the top-1k gap in reasonable time; Ladybird needed a funded team | High | High | Phase 0 baseline sets real estimates. Phases are gated, and the owner may revise the gate with data |
| The Windows sandbox refactor (fonts, GPU, accessibility) runs far longer than estimated | Medium | High | G2 spike first. Phase 2 ships nothing until V5 passes |
| Servo's monthly merges become unmanageable as Gungnir diverges | Medium | High | Small patches, new subsystems in new crates, never skip a month |
| SpiderMonkey security lag exposes users | Medium | High | N1 7-day target, ESR-beta tracking, release-log monitoring |
| Uniformity triggers bot walls on major sites | Medium | Medium | Consistent device profile, Cloudflare program, `bot-detect` fallback entries |
| CEF lag or background traffic undermines privacy claims | Medium | Medium | Badge, audits, 3-day CEF update target |
| Widevine never available | High | Low | EME sites stay in the fallback (A1) |
| Trademark conflict on "Odin" | Medium | High | Search in Phase 0, before any public build |
| Composition of Servo GL and CEF textures in egui fails (G3) | Low | High | Phase 0 spike; fallback design: a child HWND per engine view |

## Out of Scope

- WebExtensions (owner decision for 1.0).
- Code-running mods (WASM).
- Sync and accounts (not planned for later either).
- macOS, Linux, ARM64 and mobile.
- Languages beyond the 13 of F17, and right-to-left layouts.
- Built-in VPN or Tor.
- AI features.
- EME/Widevine in Gungnir.
- Upstreaming to Servo (blocked by its AI policy, and the owner chose independence).
- Delta updates.

## Assumptions

- **A1. DRM exemptions.** Sites whose core function needs EME/Widevine are exempt from the Gungnir gate and must pass in the fallback. The owner's gate said "top 1,000 pass", but DRM is impossible on Gungnir.
- **A2. Performance gate.** At or above stock Firefox on Speedometer 3.1 and JetStream 3 for 1.0. Chrome parity is a stretch goal. The owner asked for "unmatched speeds".
- **A3. WebGL readback.** Needs a per-site permission, like Tor's canvas prompt. Without permission, WebGL readback returns the uniform deterministic output.
- **A4. Timers.** `Date` and event timestamps are clamped to 16.667 ms, and `performance.now()` to 100 µs (20 µs on cross-origin-isolated pages). These will be tuned in Phase 3 against two tests: Speedometer must still run, and timing-based fingerprints must stay uniform.
- **A5. Hardware concurrency.** `navigator.hardwareConcurrency` reports 4 for everyone.
- **A6. Screen size.** Reported screen size equals the viewport rounded to 200×100 steps, and letterboxing pads the content area.
- **A7. User agent.** One UA string for all users: a Firefox-compatible pattern with a Gungnir token (G13).
- **A8. JIT on, no ACG.** The JIT runs in content processes and ACG stays off there. "JIT only where you trust it" is a 1.x item.
- **A9. Import.** 1.0 imports bookmarks and history from Chrome, Edge and Firefox. A password manager with DPAPI encryption ships in 1.0, with autofill on Gungnir only.
- **A10. Downloads and branch.** Installer and update downloads are full packages (no deltas), and Odin has a single stable branch.
- **A11. CI.** Blacksmith carries over from the old plan but is adopted only if G1 shows GitHub-hosted runners can't build Gungnir.
- **A12. Leftover Firefox files.** `C:\odin\src`, its objdir and `.mozbuild` can be deleted to free disk space. They are kept until the owner approves.
- **A13. Carried over.** Domain on GitHub Pages (`odinbrowser.org` recommended), DuckDuckGo, Quad9, donations only (so Safe Browsing stays non-commercial), opt-in Sentry EU, SignPath, phase gates and no deadline.

## Sources

**Servo:**
- https://github.com/servo/servo , https://book.servo.org/building/windows.html , https://book.servo.org/embedding/lts-release.html , https://book.servo.org/policy/ai-usage.html
- https://servo.org/blog/2026/12/11/servo-0.9.0-release/ , https://servo.org/about/ , https://wpt.servo.org/scores.json , https://docs.rs/servo/0.9.0
- Issues #22416 (MSE), #27623 (EME), #34320 (Turnstile)

**CEF:**
- https://crates.io/crates/cef , https://github.com/tauri-apps/cef-rs , https://chromiumembedded.github.io/cef/sandbox_setup , https://chromiumembedded.github.io/cef/branches_and_building.html
- https://cef-builds.spotifycdn.com/index.json , https://cef-builds.spotifycdn.com/docs/158.0/classCefCookieManager.html , https://groups.google.com/g/cef-announce/c/s1WaovAopFo

**Windows sandbox:**
- https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-updateprocthreadattribute , https://learn.microsoft.com/en-us/windows/win32/api/userenv/nf-userenv-createappcontainerprofile
- https://chromium.googlesource.com/chromium/src/+/HEAD/docs/design/sandbox.md , https://www.chromium.org/developers/design-documents/directwrite-font-proxy/
- https://hacks.mozilla.org/2022/05/improved-process-isolation-in-firefox-100/ , https://github.com/servo/gaol , https://github.com/cpjet64/rappct

**Privacy:**
- https://support.torproject.org/anti-fingerprinting/ , https://blog.mozilla.org/security/2026/11/10/open-research-stronger-privacy-making-firefox-users-harder-to-fingerprint/
- https://research.google/pubs/pub45581/ , https://arxiv.org/abs/2406.07647 , https://www.w3.org/TR/gpc/ , https://rfc-editor.org/rfc/rfc9849

**Rust crates:**
- https://github.com/brave/adblock-rust , https://crates.io/crates/hickory-resolver , https://docs.rs/rustls/latest/rustls/client/enum.EchMode.html

**Safe Browsing:**
- https://developers.google.com/safe-browsing/reference/Local.Database , https://developers.google.com/safe-browsing/terms

**Compatibility:**
- https://developer.chrome.com/blog/crux-rank-magnitude , https://developer.chrome.com/docs/crux/methodology , https://tranco-list.eu/methodology , https://arxiv.org/html/2512.15804v1
- https://developers.cloudflare.com/cloudflare-challenges/reference/supported-browsers/ , https://blog.cloudflare.com/announcing-the-cloudflare-browser-developer-program

**DRM:**
- https://developers.google.com/widevine/drm/overview , https://www.theregister.com/2019/04/03/googles_widevine_drm/

**Ladybird:**
- https://ladybird.org/newsletter/2026-05-31/ , https://www.ghacks.net/2026/11/27/ladybird-browser-enters-alpha-bringing-a-fourth-independent-engine-to-the-web/

**Tooling:**
- https://crates.io/crates/egui , https://github.com/AccessKit/accesskit , https://jrsoftware.org/isinfo.php , https://signpath.org/

# Phase 0 spike results

Plan: `master-plans/2026-12-15-odin-gungnir.md`, Phase 0. The Phase 5 roadmap is re-estimated from these numbers.

## Gungnir build (G1, P17)

| Item | Result |
|---|---|
| Machine | Reference dev laptop: 8 cores, 16 threads, about 15 GB RAM, Windows 10 |
| Fork | `inspectsoftware/gungnir` (GitHub fork of `servo/servo`, created 2026-12-15). Local branch `gungnir-0.9.0` at tag v0.9.0, commit `d3c09dcb1` (shallow clone) |
| Source | `C:\odin\gungnir` (no spaces in the path) |
| Toolchain | Rust 1.99.1 (pinned by `rust-toolchain.toml`), VS 2022 Build Tools (MSVC 14.44, SDK 10.0.26100) **without** the ATL component, which the build did not need. winget is unavailable on this Windows edition, so `mach bootstrap` can't run: CMake 4.5.1, Ninja 1.13.2, uv 0.13.15 and LLVM 23.1.7 are portable copies in `C:\odin\tools` (CMake SHA-256 and LLVM/uv GitHub attestations verified), put on PATH only for the build. `mach bootstrap-gstreamer` installed GStreamer 1.22.8; moztools 4.0 came with the first build |
| Build time | 10 min 49 s for a clean `mach build --release` (cargo: 10 min 34 s) |
| Peak RAM | 14.2 GB system-wide, from an 8.5 GB idle baseline, so about 5.7 GB for the build; peak commit 25.1 GB. |
| Launches | Yes. `servoshell -z -o shot.png <url>` rendered servo.org and an English Wikipedia article; layout, fonts and images matched the live sites by eye. Gaps seen: Wikipedia's CSS-mask icons draw as black squares, and headless servoshell doesn't exit after writing `-o` output (killed by timeout) |
| Disk | `target` is 6.8 GB after one release build; source checkout 1.4 GB |

## CI build (G1, A11)

Time a Gungnir release build on GitHub-hosted Windows runners. Blacksmith only if it doesn't fit. Pending.

## Composition spike (G3)

An eframe window showing one Servo WebView and one CEF OSR view from a separate process, side by side. Pending.

## Sandbox spike (G2, G9)

A Servo content process under LPAC, a job object and Win32k lockdown. Record what breaks and which mitigation masks windows-rs lacks. Pending.

## Crawler spike and baseline (G8, G12)

Stock Servo 0.9 WebDriver against 20 sites, then the first full run on the pinned CrUX top-1k snapshot. Pending.

| Item | Result |
|---|---|
| WebDriver gaps | pending |
| CrUX snapshot | pending |
| Baseline pass rate | pending |

## Owner steps (G14)

See `docs/phase0-owner-steps.md`. Pending.

## Superseded: Gecko build

The Firefox 162.0.1 build under the earlier Gecko plan (`master-plans/2026-12-15-odin-browser.md`) was stopped on 2026-12-15 when the engine changed to Gungnir. No build metrics were recorded.

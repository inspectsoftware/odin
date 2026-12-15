# Phase 0 spike results

Plan: `master-plans/2026-12-15-odin-gungnir.md`, Phase 0. The Phase 5 roadmap is re-estimated from these numbers.

## Gungnir build (G1, P17)

| Item | Result |
|---|---|
| Machine | Reference dev laptop: 8 cores, 16 threads, about 15 GB RAM, Windows 10 |
| Fork | `inspectsoftware/gungnir` from `servo/servo` v0.9.0: pending |
| Source | `C:\odin\gungnir` (no spaces in the path) |
| Toolchain | Rust 1.99.1 (pinned by `rust-toolchain.toml`), VS 2022 with C++ ATL for v143, LLVM, CMake, Ninja, uv, GStreamer 1.22.8, moztools 4.0 via `mach bootstrap` |
| Build time | pending |
| Peak RAM | pending |
| Launches | pending |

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

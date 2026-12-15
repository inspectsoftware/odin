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

**Part 1 (CPU frames): works**, 2026-12-15. One window shows Gungnir and CEF side by side, both rendering the same Wikipedia article.

| Item | Result |
|---|---|
| Host | `odin-spike` on Gungnir branch `spike/composition` (`ports/odin-spike`). It follows servoshell's pattern: winit window, `WindowRenderingContext` (ANGLE), Servo drawing into an `OffscreenRenderingContext` blitted by an `egui_glow` paint callback. It uses `EguiGlow` directly, not eframe, because Servo needs to own the GL context |
| Fallback | `spikes/odin-fallback` in this repo: a standalone exe on `cef` 158.1.1 (CEF 158.0.7, Chromium 158), windowless rendering, `no_sandbox`. It writes each `OnPaint` BGRA frame (800×600) to stdout; the host uploads it as an egui texture. Closing stdin ends the process |
| Build | Fallback: 2 min 15 s clean (the `cef-dll-sys` build downloads CEF). Host: Servo crates rebuilt for the spike's feature set (several minutes), then 5 s incremental |
| Memory | Host 268 MB working set; fallback 6 processes, 322 MB in total |
| Lifecycle | Killing the host left no fallback processes behind |
| Not covered | Input forwarding (mouse, keyboard) to either view, resizing the CEF view, and GPU sharing. CPU frames copy about 1.9 MB per frame through a pipe |

**Part 2 (GPU sharing): pending.** CEF accelerated OSR (`shared_texture_enabled`) hands over a D3D11 shared texture handle. Servo's GL runs on ANGLE (D3D11), so the next step is importing that handle with ANGLE's `EGL_ANGLE_d3d_texture_client_buffer` and drawing it as a GL texture in the same egui pass. That would remove the per-frame copy.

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

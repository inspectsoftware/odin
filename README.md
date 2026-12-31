<img src="crates/odin-app/assets/logo.png" alt="" width="128" height="128">

# Odin

The browser built for those who want a safe internet.

Odin is a free, open-source desktop browser for Windows. The goal is a browser on **Gungnir**, its own web engine written in Rust, with a sandbox on every site, the same fingerprint for every user, and deep customization of its own interface.

**Status:** early development. The browser itself is there, and the pages of its engine run in a sandbox; the fingerprint protection is missing. The [latest release](https://github.com/inspectsoftware/odin/releases/latest) has an installer for Windows 10 (1809 or later) and 11, 64-bit; it is not code-signed yet, so SmartScreen warns about it. What comes next is in [docs/next.md](docs/next.md).

What works today:

- Tabs on any side, pinned tabs, workspaces, a sidebar with sites that stay beside the page, private windows, saved sets of tabs, quick commands, keys you can change, and a session that comes back after a restart or a crash.
- Two engines. Pages open in Gungnir. Known sites with video and sound open in Chromium, which runs in processes of its own; on any other page one click switches the engine, and Odin remembers the choice for the site. The address bar shows which engine is at work.
- A sandbox around Gungnir pages: each site runs in a Windows app container of its own, without access to your files, the network, other programs or other pages.
- Blocking of ads and trackers, clean links, https first, permissions for each site. Cookies of other sites are removed from requests and answers, and the Global Privacy Control signal is sent.
- Downloads with pause and resume, find in page, bookmarks, history, crash reports that stay on the computer.
- A builder for the look of the browser, ready-made mods, eight themes and own colours, sounds.
- A cleaner, limits for memory, processor and network, a list of hot tabs, a player for the sound of Chromium tabs, videos and pages in small windows.
- 13 languages.

What does not work yet, so please don't rely on it:

- **There is no fingerprint protection yet, and the sandbox has a gap:** a page that takes over its process can't reach your computer, but it can still ask the browser for cookies and pages of other sites. Pages can also still reach the part of Windows that draws windows, where security holes are common.
- Fonts installed for one user only are not used in pages.
- Gungnir plays no video and no sound. Such pages need the Chromium part.
- Scripts in embedded frames of other sites can still set and read cookies of their own.
- Gungnir is Servo 0.9.0 with a few fixes, listed in [gungnir/GUNGNIR.md](gungnir/GUNGNIR.md). Many large sites look wrong in it or don't work, and printing is possible on Chromium pages only.
- The Chromium part has no H.264, AAC or Widevine: many videos on Twitch, Reddit, X and Instagram, and services such as Spotify and Netflix, do not play.
- No extensions, no password manager, no developer tools, no sharing of the screen, no choice of Secure DNS, and one normal window at a time.
- The profile on the disk is not encrypted.
- Odin looks for updates in the releases of this repository, but nothing is published yet, and the installer is not signed.
- The processor limit relies on Windows, which holds small limits only roughly.

Made by [Atoma Labs](https://atomalabs.org).

## Planned for 1.0

- **Gungnir engine.** Renders the web's top 1,000 sites. A Chromium-based fallback opens only for sites that need it, such as DRM video, and every fallback tab is clearly marked.
- **Uniform by construction.** Canvas, fonts, timers, screen size and the user agent are identical for every Odin user, so sites can't tell users apart.
- **Sandboxed sites.** Each site runs in its own locked-down process with no access to your files, network or other programs.
- **Private by default.** Built-in ad and tracker blocking, encrypted DNS, HTTPS-Only mode, partitioned cookies and Global Privacy Control.
- **No telemetry.** Crash reports are sent only when you choose to, one crash at a time.
- **Safe browsing.** Phishing and malware warnings that use locally stored lists.
- **Customization.**
  - A layout editor: tabs on top or vertical, any toolbar arrangement, compact mode.
  - Workspaces, themes and a theme editor.
  - Mods: theme, layout, keymap and command packs that can't run code.
  - A command palette and remappable keyboard shortcuts.
- **13 languages.** The interface follows the language of Windows: English, Russian, Ukrainian, German, Spanish, French, Polish, Italian, Portuguese, Turkish, Chinese, Japanese and Korean.
- **Measured speed.** Every speed claim links to published, reproducible benchmarks.

## Building

Needed: Windows 10 or 11 (x64), Visual Studio 2022 or later with the C++ build tools, CMake, Ninja, Python 3.11 or later on `PATH`, and LLVM with `LIBCLANG_PATH` pointing at its `bin` folder. `rustup` picks the right Rust by itself.

```
cargo xtask build
```

The first build compiles the engine and takes a while. The command also puts `libEGL.dll` and `libGLESv2.dll` next to `odin.exe`; Odin draws through them (ANGLE on Direct3D 11) and does not start without them. `cargo test --release` runs the tests; run `cargo xtask build` first, and put the Chromium part (see below) into `C:/odin-build/target/release/fallback`, because one test needs it. They include one that drives the real window without showing it.

`.cargo/config.toml` puts the build in `C:/odin-build/target`, because the paths of the engine's build are too long for a deeper folder.

| Crate | What it holds |
| --- | --- |
| `odin-app` | the window, tabs, pages of the browser and input |
| `odin-profile` | history, bookmarks and settings in SQLite |
| `odin-lang` | the dictionaries; the English text is the key |
| `odin-link` | the messages between Odin and its Chromium part |
| `odin-shield` | blocking of ads and trackers, clean links |
| `odin-downloads` | downloads |
| `odin-keep` | saved tabs, bookmark files, crash reports, updates |
| `odin-keys` | commands and their keys |
| `odin-mods` | mods and pictures for the look |
| `odin-sounds` | sounds of the interface and the player |
| `odin-cleaner` | what can be cleaned, and the cleaning |
| `odin-control` | measuring and the limits |
| `xtask` | the build and installer commands |

`gungnir/` holds the crates of the engine that differ from Servo.

`cargo xtask installer` packs Odin, its Chromium part and the Visual C++ runtime into `C:/odin-build/target/release/installer/Odin-<version>-setup.exe`. It needs [Inno Setup 7](https://jrsoftware.org/isdl.php), [cargo-about](https://github.com/EmbarkStudios/cargo-about) for the licences, and the built Chromium part (see below). `cargo xtask release` also signs it for the updater; see [docs/release.md](docs/release.md). The installer is not signed yet, so Windows warns about it. It installs for one user, without administrator rights, into `%LOCALAPPDATA%\Programs\Odin`; removing Odin keeps the profile unless you choose otherwise.

`fallback/` is the Chromium part. It is a build of its own, on CEF 158.0.7: set `CEF_PATH` to an empty folder, into which the build downloads CEF, and `RUSTFLAGS` to `-Ctarget-feature=+crt-static`, then run `cargo build --release` in `fallback/`. The library lands in `C:/odin-build/target/release`. Odin looks for the result in a folder `fallback` beside `odin.exe`: the files of CEF, `bootstrap.exe` of CEF as `odin-fallback.exe`, and the built `odin_fallback.dll` as `odin-fallback.dll`. Without it Odin runs with Gungnir alone.

## License

The interface icons in `crates/odin-app/assets/icons.json` are from [Lucide](https://lucide.dev) (ISC), in part from Feather (MIT); see [LICENSE-lucide.txt](crates/odin-app/assets/LICENSE-lucide.txt). The brand icons are from [Simple Icons](https://simpleicons.org) (CC0 1.0), and the brands belong to their owners. `gungnir/ipc-channel` is under MIT or Apache 2.0. Everything else:

[Mozilla Public License 2.0](LICENSE). Gungnir is an independent fork of [Servo](https://servo.org) and is not affiliated with or endorsed by the Servo project.

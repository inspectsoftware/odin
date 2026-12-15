# Phase 0 spike results

Plan: `master-plans/2026-12-15-odin-browser.md`, Phase 0.

## Local build (U12, P7)

| Item | Result |
|---|---|
| Date | 2026-12-15 |
| Machine | Reference dev laptop: 8 cores, 16 threads, about 15 GB RAM, Windows 10 |
| MozillaBuild | 4.2.1 (installer signed by Mozilla Corporation, SHA-256 `8EF5B3D2087E4867DC75BF19F5E62F12E917F518239415723CC70896B6F1E3D8`) |
| Source | `C:\odin\src`, shallow clone of tag `FIREFOX_162_0_1_RELEASE`, commit `ce6adfe35a9021167733ceda961c17a59df8928b`, 4.4 GB working tree |
| Bootstrap | `./mach --no-interactive bootstrap --application-choice=browser` succeeded. mach downloads its own clang, Rust dist toolchain, NSIS and VS/Windows SDK packages into `%USERPROFILE%\.mozbuild` (`vs`, `windows-rs`, `winappsdk-*`), so the local VS 2022 Build Tools are not used |
| mozconfig | `--enable-application=browser`, `--with-ccache=sccache`, `--disable-lto`, objdir `obj-odin` |
| Build time | pending |
| Peak RAM | pending |
| Launches | pending |

Helper: `C:\odin\mb.ps1 -Command '<cmd>' [-Log file]` runs a command inside the MozillaBuild environment from `C:\odin\src`.

## CI build on Blacksmith (U2, U3)

Pending. Needs the owner's Blacksmith account and a public repository (`docs/phase0-owner-steps.md` §2–3).

## SignPath (U4)

Pending owner application (§4).

## Name and domain (U8, A3)

Registry lookups done; legal search and registration pending (§1).

## Safe Browsing key (U7), Sentry (U11), Mozilla reply (U5, U16)

Pending owner steps §5–7.

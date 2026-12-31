# What comes next

In the order in which it should be done. The plan for 1.0 is `master-plans/2026-12-15-odin-gungnir.md`; its numbers (F1 to F17) are in brackets.

## Before anyone outside installs Odin

1. **Code signing** (F12). Without it SmartScreen warns, and some antivirus programs delete the setup. Apply at SignPath (`docs/phase0-owner-steps.md`, 3). Owner.
2. **The spare update key** away from the computer that builds (`docs/release.md`). Owner.
3. **The name.** Others hold marks for "ODIN" in software (`docs/phase0-owner-steps.md`, 1). A new name after the first release is expensive. Owner.
4. **Try the setup on a clean PC**, on Windows 11 as well. So far it ran only on the PC it was built on, with Windows 10 19044.

## Safety

5. **The main process has to check what a page may ask for** (F10). It believes a page process about the site it shows. A page that took over its process can ask for the cookies and pages of any other site. The container doesn't help against that. This is the largest hole that is left.
6. **Pages without the window part of Windows** (Win32k lockdown, F10). It needs a page program of its own that never loads `user32.dll`, and fonts read by the main process.
7. **Updates of the engines** (F1, F4). Gungnir is Servo 0.9.0 and the Chromium part is CEF 158. Both get holes fixed every month, so Odin needs a monthly update, at the latest from its first release on.
8. **Safe Browsing and encrypted DNS** (F8, F9). Safe Browsing needs a key from the owner.
9. **Cookies set by scripts in embedded frames** of other sites, and storage kept apart for each site (F8).

## Privacy and the web

10. **The same fingerprint for everyone** (F6). It is the promise of the project, and nothing of it is built for Gungnir.
11. **The compatibility lab** (F16): the top 1,000 sites in both engines, with pictures to compare. It decides which sites belong to Chromium and what to repair first in Gungnir. A first find: many icons on Wikipedia are black squares in Gungnir, probably because it lacks CSS masks.
12. **Sound and video in Gungnir**, or a clear decision to leave them to Chromium.

## The work itself

13. **Checks on each pull request**: `cargo check`, clippy, and the tests of the small crates. The engine takes too long for a free runner, so it needs a cache or a runner of its own.
14. **Test what nobody tested**: the wizard pages of the installer, its question about deleting data, and page containers with third-party antivirus programs.

# Odin

The browser built for those who want a safe internet.

Odin is a free, open-source desktop browser for Windows. It runs on **Gungnir**, its own web engine written in Rust, with a sandbox on every site, the same fingerprint for every user, and deep customization of its own interface.

**Status:** early development (Phase 0). There are no builds to download yet.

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
- **Measured speed.** Every speed claim links to published, reproducible benchmarks.

## License

[Mozilla Public License 2.0](LICENSE). Gungnir is an independent fork of [Servo](https://servo.org) and is not affiliated with or endorsed by the Servo project.

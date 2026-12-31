# Releasing Odin

Installed copies of Odin ask `https://github.com/inspectsoftware/odin/releases/latest/download/latest.json` one minute after the start and then once a day. They accept a description only if one of the two keys in `crates/odin-keep/keys` signed it.

## The keys

`cargo xtask update-key` made them once, on 2026-12-31. The secret halves are in `%USERPROFILE%\.odin`:

| File | Use |
|---|---|
| `update-key-main.pk8` | signs releases |
| `update-key-spare.pk8` | for the day the main key is lost or stolen |

- Move the spare key off this computer, for example onto a USB stick in a drawer, and keep a copy of the main key there too.
- Without both keys, no installed copy can ever be updated again.
- Whoever has a key and can write to the releases of the repository can put a program on every computer with Odin. Never commit or send the files.
- If the main key is stolen: put a new public key in place of the stolen one in `crates/odin-keep/keys/main.txt`, and sign that release with the spare key (`cargo xtask release <file>`).

## A release

1. Raise `version` in `Cargo.toml` (`workspace.package`). An update is only taken if its number is higher.
2. Build the Chromium part if it changed (`README.md`, Building).
3. Run `cargo test --release` with `-- --test-threads 4`.
4. Run `cargo xtask release`. It stops before building if the key is missing, damaged or unknown to Odin.
5. Install the setup from `C:/odin-build/target/release/release` over the version before, and open a few sites in both engines.
6. Publish the three files of that folder in one release that is neither a draft nor a pre-release:

   ```
   gh release create v<version> C:/odin-build/target/release/release/* --title "Odin <version>"
   ```

The files have to stay together: the description names the installer, its size and its SHA-256.

Until the installer has a code signature, Windows SmartScreen warns about it.

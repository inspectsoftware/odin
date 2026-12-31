# Master Plan: contained pages and a first release

## Unverified

- **U1.** Whether every Gungnir feature works inside the container (fonts installed per user, WebGL, IndexedDB, service workers). The window tests and phase 1 settle it.
- **U2.** Behaviour on Windows 11 and on a PC without developer tools. Only Windows 10 19044 is at hand.

## Objective

Odin 0.1.0 can be given to a first circle of testers: a page taken over by an attacker on Gungnir can't read the user's files, open connections, start programs or touch other processes; Gungnir pages get the same cookie and privacy-signal protection as Chromium pages; and a release can be packed, signed for updates and carries its licences.

Done when all window tests pass with containers on, a probe run inside a real page process is refused everything in F1, and `cargo xtask release` makes a folder that the built-in updater accepts.

Tier L, effort high.

## Context

- Installs, tabs, two engines, blocking and updates exist (`README.md`). `master-plans/2026-12-15-odin-gungnir.md` stays the plan for 1.0. This plan builds the first part of its F10, the open parts of F8 and the open part of F12.
- Gungnir starts one process per site with full user rights (`gungnir/servo-constellation/sandboxing.rs`, `spawn_multiprocess`). Servo has no Windows sandbox.
- `ipc-channel` opens the receiving process with `PROCESS_DUP_HANDLE` to hand handles over (`gungnir/ipc-channel/src/platform/windows/mod.rs`, `get_pipe_server_process_handle_and_pid`). A contained process may not, and giving it that right on the main process would undo the container.
- Requests of Gungnir pages pass `load_web_resource` on the interface thread (`crates/odin-app/src/page.rs`), which knows the page in front. `Shield::request_headers` already decides about cookies and the signal, but only the Chromium part asks it.
- The updater is complete and tested, but `FEED` is `None` (`crates/odin-keep/src/updates.rs`).
- Conventions: no comments in code, long names in plain English, 160-column lines as they are, tests that read like sentences, every text in 13 dictionaries, every engine change listed in `gungnir/GUNGNIR.md`.

Measured on this PC with a small program (Windows 10 19044):

| Question | Result |
|---|---|
| Container without a registered profile | `CreateProcessW` fails with error 2 |
| Making a profile / starting the process | 6 to 9 ms / 5 to 7 ms |
| Less privileged container (LPAC) without capabilities | Winsock can't start, so Rust programs abort |
| LPAC with `registryRead` and a capability for the program files | starts; fonts, DirectWrite, Direct3D and user32 load |
| Files of the user, network, loopback, main process, new processes | refused |
| Named pipes | refused, except under `\\.\pipe\LOCAL\` |
| Pipe end inherited from the main process | works |
| Main process opens the contained one, asks both pipe ends for their name | works; both ends give the same name |
| Win32k lockdown | `user32.dll` can't load, so `odin.exe` can't start |

## Session Skills
Status: undecided. Keep the skills below out of commits until the user decides.

| Skill | Path | Use it for |
|---|---|---|
| `build-and-check-odin` | `master-plans/2026-12-31-contained-pages-skills/build-and-check-odin/SKILL.md` | building, testing and packing Odin on this PC |

## Requirements

**F1. Page processes run in a container.** Every process that `spawn_multiprocess` starts, pages and service workers alike, is an LPAC with two capabilities: `registryRead` and `odinProgramFiles`. It may not start processes, load remote or low-integrity images, use extension points or load fonts that aren't files of the system. Each live process has a container of its own, so pages of different sites can't open each other. If a container can't be made, the page doesn't start.

**F2. Handles cross without rights on the main process.** `ipc-channel` works between the main process and contained ones in both directions, for channels, shared memory and messages above 64 KiB. The main process takes handles only out of processes it started itself.

**F3. Cookies of other sites.** On Gungnir pages, requests to another site than the page's carry no `Cookie` header and their `Set-Cookie` answers are ignored, when "Block third-party cookies" is on.

**F4. Global Privacy Control.** Every network request of a Gungnir page carries `Sec-GPC: 1` when the option is on [S3].

**F5. Licences.** The installer carries the licence texts of all Rust libraries of Odin and its Chromium part, and the app opens them from "About".

**F6. Releases.** `cargo xtask release` packs the installer and writes `latest.json` and its Ed25519 signature. The app looks for updates at `https://github.com/inspectsoftware/odin/releases/latest/download/` [S4] and accepts either of two pinned keys.

**F7. Honest tests.** The four tests that fail on this PC for reasons outside the code pass or say why they can't run.

**N1.** A page process starts at most 60 ms later than before (median of 10).
**N2.** No container, folder or registry entry of Odin's page processes is left after uninstalling.
**N3.** Windows 10 1809 and later, x64.

## Edge Cases

| ID | Req. | Case | Expected behaviour | Test |
|---|---|---|---|---|
| E1 | F1 | Two Odin windows (normal and private) or two profiles at once | Each takes other container numbers | window tests run 4 at a time |
| E2 | F1 | Odin was killed and left containers behind | The number is taken again; its old folder is emptied first | unit test: claim, abandon, claim |
| E3 | F1 | Program folder with spaces and non-Latin letters | Works | installer test in `Odin тест 1` |
| E4 | F1 | Program files without the needed right (fresh build, update, copied folder) | Odin grants it to its own program and DLLs at the first page | window tests on a fresh build |
| E5 | F1 | The right can't be granted (read-only folder of another user) | Pages still start if the files are readable for all containers; otherwise they show the crash page | by reasoning; `Program Files` grants it by default |
| E6 | F1 | The page process dies while starting | The page shows as crashed; Odin goes on | window test `a_dead_page_takes_nothing_else_with_it`; spawn returns an error, no panic |
| E7 | F1 | Fonts installed for one user only | Text falls back to another font | recorded in the README |
| E8 | F2 | A receiver made in the main process and moved to a page | The main process remembers where it went and puts handles there | ipc test with a contained child |
| E9 | F2 | A page names a foreign process or the main process as the source of its handles | The message is thrown away | ipc unit test with a forged message |
| E10 | F2 | A page claims a shared memory longer than it is | Refused | ipc unit test |
| E11 | F2 | A process ends before its last handles were fetched | The message is skipped, the channel closes | ipc unit test |
| E12 | F3 | A redirect to another site and back | Decided for each hop | window test |
| E13 | F3 | Protection off for the site, or signing in through an embedded form | Cookies pass | window test with an exception |
| E14 | F3, F4 | Cross-origin request with a preflight | The signal isn't a header the page set, so it triggers no preflight | window test counts `OPTIONS` |
| E15 | F3 | WebSocket to another site | No cookies | code path shared; window test if the engine reports the page |
| E16 | F4 | `file:`, `data:`, `blob:` | Nothing added | `is_network` in `Shield::request_headers`, unit test exists |
| E17 | F5 | A library with an unknown licence | Packing fails and names it | `cargo about --fail` |
| E18 | F6 | No release exists yet, offline, GitHub down | "The check did not work. Odin will try again later." | unit test exists |
| E19 | F6 | Signed with the spare key; with a third key | Accepted; refused | unit tests |
| E20 | F6 | Key file missing or damaged when releasing | Packing stops before it starts, with the reason | xtask test |
| E21 | F6 | `update-key` is run twice | Refuses to overwrite | xtask test |
| E22 | F6 | Tests must not ask GitHub | In test mode only `ODIN_FEED` counts | window tests |

F7 has none: it changes tests only.

## Tech Stack

| Layer | Choice | Version | Serves |
|---|---|---|---|
| Container | Windows AppContainer API through `windows-sys` | 0.61 (in use) | F1 |
| Handle transfer | the patched `ipc-channel` | 0.23.2 (in use) | F2 |
| Licence list | `cargo-about` | 0.9.3 (installed) | F5 |
| Signing | `aws-lc-rs` Ed25519 | workspace version (in use) | F6 |

### Stack Verdict

- **AppContainer, less privileged.** *Fit:* refuses files, network and processes without a broker for each, measured above; the 1.0 plan asks for it. *Rivals:* a restricted token at untrusted integrity needs a second thread token during start and a broker for fonts; low integrity alone still reads every file of the user, which F1 forbids; the crate `rappct` wraps the same calls but hides the process attributes needed here. *Cost:* a registered profile per process, 6 to 9 ms and one folder; Win32k stays reachable. Chromium uses the same capability scheme for its program files [S2].
- **Pulling handles from the page** instead of a broker process. *Fit:* one side is always the main process, which may open its children. *Rivals:* a broker process adds a hop to every message; giving pages rights on the main process breaks F1. *Cost:* two contained processes can't hand handles to each other directly. Servo routes page-to-page messages through the constellation, so nothing found needs it.
- **`100 Continue` as the answer for "go on, with these headers"** from Odin to the engine. *Fit:* uses the existing message, so only `servo-net` changes. *Rival:* new message fields would mean carrying `servo-embedder-traits` and `servo` as changed crates. *Cost:* a convention, listed in `GUNGNIR.md`.
- **GitHub Releases as the update address.** *Fit:* stable address for the newest release [S4], no server, https. *Rival:* `odinbrowser.org`, which isn't registered. *Cost:* GitHub sees the address of everyone who updates.

## Architecture

```mermaid
flowchart LR
  subgraph main["odin.exe, full rights"]
    ui["interface and Shield"]
    con["constellation"]
    net["network, cookies, storage"]
    cont["container.rs"]
  end
  subgraph page["odin.exe --content-process, LPAC"]
    script["script and layout"]
  end
  cont -->|"starts, with one inherited pipe end"| page
  script -->|"handles stay in the page, main fetches them"| con
  con -->|"handles are put into the page"| script
  net -->|"each request"| ui
  ui -->|"100 Continue: Sec-GPC, no cookies"| net
```

**Container** (`gungnir/servo-constellation/container.rs`, Windows only):
- `Slot::claim()` takes the first free number: `CreateMutexW("Local\\Odin.Page.<n>")`, taken when it already exists. Then it deletes and makes the profile `Odin.Page.<n>`. The mutex is held until the process has ended; then the profile is deleted.
- `start(token)` starts the own program with `STARTUPINFOEXW`: security capabilities, LPAC opt-out, child process policy, mitigation policy, and a handle list with one pipe end. The command line stays `--content-process <token>`, which `odin-control` reads. The token is `handle:<number>`.
- `Contained` holds process handle, pid and slot, and gives an `ExitStatus`.
- `grant_program_files()` runs once: it adds a read-and-execute entry for the capability `odinProgramFiles` to the program, the DLLs beside it and their folder, without inheritance, where it is missing.
- `forget_all()` deletes all profiles; `odin.exe --forget-containers` calls it for the uninstaller.

**ipc-channel** (`platform/windows/mod.rs`):
- Pipe names use `LOCAL\` inside a container.
- `connect("handle:<n>")` takes over an inherited pipe end.
- A sender puts handles into the process that holds the receiver, if it may. If not, they stay in the sender, and the message names the sender as their place.
- When the main process sends a receiver away, it remembers the pipe's name and the new process. Later sends into that pipe go there.
- The receiver uses handles that lie in its own process as they are, and fetches others with `DUPLICATE_CLOSE_SOURCE` only from processes registered with `peers::add(pid)`. Messages that the main process sends to itself carry a random seal that pages don't know.
- Shared memory is accepted only if the mapped region is at least as long as claimed.

**Headers:** `RequestInterceptor` treats an interception with status 100 as "go on". `FetchContext` keeps two facts for the current hop: refuse cookies, and send the signal. `http_loader` adds `Sec-GPC` where it adds the other `Sec-` headers, and skips reading and storing cookies.

**Release folder:** `<target>/release/release/` with `Odin-<version>-setup.exe`, `latest.json` and `latest.json.sig`.

## Implementation Phases

**Phase 0. Base.** Commit the installer. *Done when* the branch `contained-pages` holds it.

**Phase 1. Containers** (F1, F2). `ipc-channel` changes with unit tests, `container.rs`, `sandboxing.rs`, `process_manager.rs`, `main.rs` flags, `GUNGNIR.md`. Add a probe order in test mode that makes a page process try the forbidden things. *Done when* all window tests pass with containers, the probe is refused everything, and N1 holds.

**Phase 2. Cookies and signal** (F3, F4). `request_interceptor.rs`, `fetch/methods.rs`, `http_loader.rs`, `websocket_loader.rs`, `page.rs`, settings texts, README. *Done when* E12 to E14 pass.

**Phase 3. Licences and release** (F5, F6). `about.toml`, `about.hbs`, `xtask`, `odin.iss`, `updates.rs`, "About". *Done when* the updater accepts the release folder over a local server and N2 holds.

**Phase 4. Tests and papers** (F7). The four tests, README, `docs/next.md`, `docs/release.md`. *Done when* the whole suite and clippy pass, and the new installer passes the install, upgrade and uninstall check.

## Pitfalls

- **Messages waiting in a receiver when it moves.** Their handles lie in the main process, and the page can't fetch them. Countermeasure: log it; the tests show if Servo does this.
- **Closing the source of handles** in a foreign process damages it. Countermeasure: only registered children.
- **Rights with inheritance on the build folder** would touch thousands of files. Countermeasure: only the program, its DLLs and the folder itself.
- **`Sec-GPC` set too early** counts as a header the page chose and triggers a preflight. Countermeasure: add it at the network step.
- **Cookies judged by an old page address.** Countermeasure: the interface thread decides, in the same order in which it learns of new pages.
- **CI on a public repository** costs no minutes, but an engine build takes long. It stays out of this plan.

## Verification

- `cargo test --release` for the workspace, with 4 test threads; `cargo clippy -D warnings` on changed crates; `cargo test -p ipc-channel`.
- F1: the probe. F2: ipc tests and the window tests. F3, F4: window tests against a local server. F5: the file in the installed folder. F6: unit tests and one update over a local server. F7: the suite.
- N1: time from spawn to first message, 10 runs with and without the container. N2: list profiles after uninstalling. N3: only documented calls that exist since 1809.

## Risks

| Risk | Likelihood | Impact | Mitigation |
|---|---|---|---|
| A page part that silently needs a refused right | Medium | Medium | window tests, a run over known sites, README note |
| A taken-over page asks the main process for things it shouldn't get, such as cookies of other sites | High | High | out of scope here; first item in `docs/next.md` |
| Win32k bugs are still reachable from pages | Medium | High | needs a page program without user32; in `docs/next.md` |
| The update key is lost or stolen | Low | High | two keys, one to be kept offline; `docs/release.md` |

## Out of Scope

In the order in which it should follow, kept in `docs/next.md`: checks in the main process on what each page may ask for; Win32k lockdown with a page program of its own; encrypted DNS; Safe Browsing; uniform fingerprint values; code signing; the compatibility lab; CI; updates of the Chromium part and of Servo.

Publishing: no push, pull request or release without the owner's word.

## Assumptions

The owner asked for the plan to be accepted and questions to be answered with the most logical option. Taken that way:

- **A1.** The next milestone is safety and a first release, not more features.
- **A2.** If no container can be made, Gungnir pages don't start. Chromium pages still work.
- **A3.** The update address is GitHub Releases, not a domain of its own.
- **A4.** The update keys are made on this PC in `%USERPROFILE%\.odin`, outside the repository.
- **A5.** The version stays 0.1.0, because nothing was published.
- **A6.** Commits stay in the local clone `C:\odin-src`, branch `contained-pages`.

## Sources

- **S1.** Named pipes in containers: https://learn.microsoft.com/en-us/windows/win32/api/namedpipeapi/nf-namedpipeapi-callnamedpipew and https://github.com/microsoft/node-pty/issues/1033
- **S2.** Capabilities for program files: https://chromium.googlesource.com/chromium/src/+/refs/heads/main/sandbox/policy/win/sandbox_win.cc and https://github.com/chromiumembedded/cef/issues/3791
- **S3.** Global Privacy Control: https://w3.org/TR/gpc and https://developer.mozilla.org/en-US/docs/Web/HTTP/Reference/Headers/Sec-GPC
- **S4.** Newest release: https://docs.github.com/en/repositories/releasing-projects-on-github/linking-to-releases

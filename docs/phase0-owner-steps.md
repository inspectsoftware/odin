# Phase 0: steps only the owner can do

These need your own accounts, payments, signatures or emails. They close the plan's open item G14 (`master-plans/2026-12-15-odin-gungnir.md`).

## 1. Name and domain

Registry lookups on 2026-12-15 (RDAP, HTTP 404 = not registered):

| Domain | Status |
|---|---|
| odinbrowser.com | free |
| odinbrowser.org | free |
| odinbrowser.net | free |
| odin-browser.com | free |
| odin-browser.org | free |
| odinbrowser.app | free |
| odinbrowser.dev | free |
| getodin.org | taken |

Name collisions found (not a legal clearance):

- ODIN marks in classes 9 and 42 (software) at the USPTO, including Odin Labs, Inc. and a 2016 cloud-software registration (trademark.justia.com).
- A UK ODIN application in classes 9 and 42 (UK IPO Trade Mark Journal 2026/009).
- Unrelated software that shares the name: the Odin programming language, Samsung's "Odin" flashing tool, and Odin-WebUI, a GUI library. These compete for search results.

What to do:
1. Search USPTO (tmsearch.uspto.gov), EUIPO (euipo.europa.eu/eSearch) and WIPO's Global Brand Database for "ODIN" in classes 9 and 42, and look for any mark covering web browsers.
2. Decide whether to consult a trademark attorney before the public beta (the plan recommends it).
3. Register the domain. The plan recommends **odinbrowser.org**, because .org suits a non-commercial project. Domains are case-insensitive.
4. Tell Claude which domain you registered. The update URL is built into every binary, so it has to be fixed before the first public build.

## 2. GitHub repository: done

Created 2026-12-15: https://github.com/inspectsoftware/odin (public, MPL-2.0).

- Turn on 2FA for every account with write access (SignPath requires it).
- Gungnir gets its own public fork, `inspectsoftware/gungnir`. Claude can create it with `gh` when you say so.

## 3. SignPath Foundation

1. Apply at signpath.org/apply. Requirements:
   - An OSI-approved license (MPL-2.0).
   - No proprietary components.
   - A fully automated build.
   - MFA for everyone.
   - A published code-signing policy.
2. In the application, ask: *"Our release binaries are built by GitHub Actions on GitHub-hosted Windows runners, or on Blacksmith runners if the build outgrows them. Are artifacts from third-party hosted runners acceptable for origin verification?"*
3. Record the answer in `docs/spikes.md`.

## 4. Google Safe Browsing key

1. In Google Cloud Console, create a project named "Odin", enable the **Safe Browsing API**, and create an API key.
2. Restrict the key to the Safe Browsing API.
3. Read the terms shown and note the default quota. Odin stays donations-only, so the non-commercial terms apply.
4. Store the key outside the repo, at `C:\odin\keys\safebrowsing.key`. The release build reads it from there. **Never commit it.**

## 5. Sentry

1. Create a Sentry organization with data storage in the **EU** region, then a project with platform "Native" named `odin`.
2. Check that the plan you're on accepts minidump uploads and how many events a month it includes.
3. Copy the project's **Minidump endpoint** URL into `C:\odin\keys\sentry-minidump-url.txt`. Never commit it.

## 6. Cloudflare Browser Developer Program

Cloudflare challenges (Turnstile) don't pass on Servo today (issue #34320). Apply to the program announced at https://blog.cloudflare.com/announcing-the-cloudflare-browser-developer-program so Odin has a contact before the compatibility campaign. Record the reply in `docs/spikes.md`.

## 7. Blacksmith (only if needed)

Skip unless the CI spike shows GitHub-hosted runners can't build Gungnir (A11). Then:
1. Sign up at blacksmith.sh with GitHub and install the Blacksmith GitHub App on the Gungnir and Odin repositories only.
2. Set a spending limit.

## When you're done

Tell Claude which steps are finished. Claude records them in `docs/spikes.md` and starts the matching work: the domain goes into the update URL, the key paths into the release build, and the CI spike onto the chosen runners.

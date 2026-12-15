# Phase 0: steps only the owner can do

These need your own accounts, payments, signatures or emails. Each step names the plan item it closes (`master-plans/2026-12-15-odin-browser.md`).

## 1. Name and domain (U8, A3)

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

- Create a **public** repository for Odin. Public is required because SignPath needs an open-source repo and standard runners are free only for public repos.
- Turn on 2FA for every account with write access (SignPath requires it).
- Claude can run `git init` here and push once you name the repository.

## 3. Blacksmith (U2, U3)

1. Sign up at blacksmith.sh with GitHub and install the Blacksmith GitHub App on the Odin repository only.
2. Set a spending limit. The plan's estimate is $10–25 a month, and the free tier is 3,000 two-vCPU minutes a month.
3. Tell Claude when it's done. Claude will then write the CI spike workflow, which cross-compiles unmodified Firefox 162.0.1 for Windows.

## 4. SignPath Foundation (U4)

1. Apply at signpath.org/apply. Requirements:
   - An OSI-approved license (MPL-2.0).
   - No proprietary components.
   - A fully automated build.
   - MFA for everyone.
   - A published code-signing policy.
2. In the application, ask: *"Our release binaries are built by GitHub Actions workflows running on Blacksmith runners (third-party hosted runners). Is that acceptable for origin verification, or must the signed artifact come from a GitHub-hosted runner?"*
3. Record the answer in `docs/spikes.md`.

## 5. Google Safe Browsing key (U7)

1. In Google Cloud Console, create a project named "Odin", enable the **Safe Browsing API**, and create an API key.
2. Restrict the key to the Safe Browsing API.
3. Read the terms shown and note the default quota.
4. Store the key outside the repo, at `C:\odin\keys\safebrowsing.key`. It goes into builds through `--with-google-safebrowsing-api-keyfile`. **Never commit it.**

## 6. Sentry (U11)

1. Create a Sentry organization with data storage in the **EU** region, then a project with platform "Native" named `odin`.
2. Check that the plan you're on accepts minidump uploads and how many events a month it includes.
3. Copy the project's **Minidump endpoint** URL into `C:\odin\keys\sentry-minidump-url.txt`. Never commit it.

## 7. Email to Mozilla (U5, U16)

Mozilla lists its trademark contact on mozilla.org/foundation/trademarks/. Draft for you to edit and send:

> Subject: Firefox fork "Odin": use of AMO, Remote Settings and Shavar; attribution wording
>
> Hello,
>
> I am building Odin, a free, open-source (MPL-2.0), non-commercial browser for Windows based on Firefox Release source code. It carries its own name and branding, with no Mozilla trademarks.
>
> Two questions:
> 1. Odin keeps Firefox's security infrastructure. It would fetch add-ons and add-on updates from addons.mozilla.org, Remote Settings collections (CRLite, certificate and add-on blocklists) from firefox.settings.services.mozilla.com, and tracking-protection lists from the Shavar service, like other Firefox-based browsers do. Is that acceptable to Mozilla, and are there usage limits or conditions we should respect?
> 2. May the About dialog say "Based on Mozilla Firefox source code", with a link to our source, under your trademark guidelines?
>
> Thank you,
> <your name>

## When you're done

Tell Claude which of steps 1–7 are finished. Claude records them in `docs/spikes.md` and starts the matching work: domain into the update URL, the CI spike, key paths in the mozconfig.

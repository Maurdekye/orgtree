# Releasing Orgtree with GitHub Actions

Orgtree's published builds come from GitHub Actions, not from anyone's PC. Pushing
a version tag builds Windows, macOS and Linux on GitHub's free runners and leaves a
complete, checked **draft** release ("draft ready"). Nothing is public until one
manual command publishes every app's ready draft together:
[Publishing](#publishing). Each app's tag runs once, on its own and in parallel with the
others (USER 2026-11-27 m83564ad801f0, mabde2ca29ca3); there is no rehearsal run first.

`release.yml` runs:

1. **resolve**: checks in seconds that the tag matches the version everywhere and
   that the release notes exist.
2. **windows** (`build-windows.yml`, windows-2025): builds and packages the release
   exactly as `npm run release:windows` does, with the same toolchain versions. It
   then runs the release tool's own artifact gates and a launch smoke on the runner.
   - The gates come from `tools/release-windows.mjs` itself: build provenance, the
     packaged and installer-payload runtime checks, latest.yml, and the canonical
     asset set.
3. **macos** (`build-macos.yml`, macos-15) and **linux** (`build-linux.yml`,
   ubuntu-22.04): the unsigned macOS and Linux prototypes, each with a launch smoke
   on its runner; the Linux build also checks its update feed and updates an
   installed AppImage to a newer one. See [macOS and Linux](#macos-and-linux-prototypes).
   The Linux build runs a second time for arm64 (`linux-arm64`, ubuntu-22.04-arm), and
   its files are part of the release: see [Linux arm64](#linux-arm64).
4. **standalone** (`build-standalone.yml`, ubuntu-22.04 then ubuntu-24.04): the
   official headless engine for Linux servers and its Docker image, each smoked.
   See [Standalone engine](#standalone-engine).
5. **stage**: checks the whole asset set and writes `SHA256SUMS.txt`. Every
   platform must build; a release never goes out with one silently missing.
6. **draft**: `gh release create --draft` with the assets, then the draft itself is
   checked as an installed app will check the release
   (`.github/ci/releasing/verify-published.mjs` in DRAFT mode: every asset re-read from
   GitHub against `SHA256SUMS.txt`, `latest.yml` and `latest-linux.yml` against the
   installer and the AppImage, every `build-info*.json` naming the tag's commit). Green
   means **draft ready**. If any step fails, the summary says **NOT published, draft
   left**: the draft stays, visible only to the repository's members.

The draft holds the same six Windows assets as every 4.0.x release, the macOS and
Linux files, and `SHA256SUMS.txt`:

| Asset | What it is |
|---|---|
| `Orgtree-Setup-<v>.exe` | the Windows installer (not code-signed, like every release so far) |
| `Orgtree-Setup-<v>.exe.blockmap` | lets the updater download only what changed |
| `latest.yml` (`beta.yml`/`alpha.yml` for a prerelease) | the updater feed: version, size and SHA-512 of the installer |
| `build-info.json` | version, commit, mail hub commit and input hashes of the build |
| `engine-hashes.json`, `packaged-hashes.json` | hashes of the engine sources and of the packaged runtime |
| `Orgtree-<v>-arm64.dmg`, `Orgtree-<v>-arm64.zip` | macOS (Apple Silicon), the same app as a disk image and as a zip |
| `Orgtree-<v>.AppImage`, `orgtree_<v>_amd64.deb` | Linux (x86_64): a portable AppImage and an Ubuntu/Debian package |
| `latest-linux.yml` (`beta-linux.yml`/`alpha-linux.yml` for a prerelease) | the AppImage's updater feed: version, size and SHA-512 of the AppImage, and the size of the blockmap embedded in it |
| `build-info-macos.json`, `build-info-linux.json` | the macOS and Linux builds' `build-info.json` |
| `orgtree-engine-standalone-<v>-linux-x86_64.tar.gz` | the standalone (headless) engine for Linux x86_64 servers: the engine binary, a README and the licence |
| `orgtree-engine-standalone-<v>-docker-amd64.tar.gz` | the same engine's Docker image (`docker load`), `ghcr.io/maurdekye/orgtree-engine:<v>` |
| `build-info-standalone.json` | the standalone build's version, commit, file hashes and the image's config digest |
| `orgtree-engine-standalone-<v>-agents-docker-amd64.tar.gz` | the agents image (`docker load`), `ghcr.io/maurdekye/orgtree-engine:<v>-agents`: the same engine with the agent CLIs and tools |
| `build-info-standalone-agents.json` | the agents image's versions (engine, Claude Code, Codex), commit, hashes and config digest |
| `SHA256SUMS.txt` | the SHA-256 of every file above |

Orgtree needs no signing keys: the installer isn't code-signed, and the updater
checks the installer against the SHA-512 in `latest.yml`. The macOS app is only
ad-hoc signed and the Linux packages are unsigned. GitHub's own per-run token
creates the draft. The Windows log still prints `signing with signtool.exe` for every
file: electron-builder 26 logs that line before it finds there's no certificate, so
nothing is signed (inferred from its source; measured: the CI installer's files
match the unsigned 4.0.1, see the comparison below).

## What the Windows launch smoke proves

After the release tool's gates, the Windows job installs and starts the build on the
runner (measured in every green run since 37934531288):
- The installer installs silently, per user.
- The installed engine starts as a throwaway standard user on an empty data root,
  creates its PostgreSQL cluster and answers.
- The installed desktop app starts under a non-admin token, starts its own engine,
  mail hub and PostgreSQL, and stays up. Its engine answers, token-guarded as it
  should be.

The smoke avoids admin rights because PostgreSQL refuses to start under an elevated
token, and GitHub's Windows runners are elevated.

It doesn't prove anything about the UI, sign-in or agent turns, upgrading from an
older version, auto-update or uninstalling.

Open finding: the desktop app started as a separate standard user, not the
installing user, exits with code 1 within about 3 seconds and prints nothing
(measured in every Windows run since 37929303118). A likely cause is that a process started with other
credentials from the runner's service session can't use the interactive desktop
(inferred, unverified). A real install runs as the user who installed it, so this
is probably a limit of the test setup.

## The test gate stays on the release PC

`npm run release:windows` starts with a test gate (`tools/release-verification.mjs`).
It compares the test suites against `docs/test-baseline.json`, and it refuses a
baseline recorded on another machine. A GitHub runner is always another machine,
so the gate can't run in CI. It runs on the release PC before the tag is pushed,
and CI does everything after it.

## Cutting a release

1. Bump the version in one engine commit and one app commit
   (docs/rust-engine/HANDOFF.md, "Building an alpha", step 1):
   - `Rust engine: version X`: `engine/rs/orgtree-engine/Cargo.toml` and `engine/rs/Cargo.lock`;
   - `Orgtree X`: `package.json` and both version fields of `package-lock.json`.
2. Add `docs/release-notes-X.md`; it becomes the draft's text.
3. On the release PC, from the release commit, run the test gate. If the baseline
   is older than 7 days, re-record it first (`node tools/test-baseline.mjs record`,
   then commit `docs/test-baseline.json`).
   ```
   node tools/release-verification.mjs
   ```
4. Push the release commit to `main`, then tag it and push the tag:
   ```
   git tag vX <commit>
   git push origin refs/tags/vX
   ```
5. The **release** workflow starts. It takes as long as the slowest platform plus
   about a minute to stage: about 15 minutes. Measured with warm caches in run
   37952302570: Windows 12.6 minutes, macOS 9.9, Linux 9.8. With cold caches, allow
   about 16 minutes per platform (measured: Windows 14.9, macOS 13.3, Linux about 16).
   - It refuses at once if the tag differs from `package.json`,
     `package-lock.json` or the engine's `Cargo.toml`, or if the notes file is
     missing.
   - Tags take the form `vX.Y.Z`, or `vX.Y.Z-beta.N` / `vX.Y.Z-alpha.N` for a
     prerelease. An `-RC` label is refused, as it is by the release tool.
6. A draft release `vX` appears, and the run's summary says **draft ready** (or **NOT
   published, draft left**). It lists each file's size and SHA-256.

The user's go to publish comes before the tag is pushed (the pre-publish hands-on check
runs on the release candidate). Hubchat's and the mail hub's tags can be pushed at the
same time: no app waits for another's CI.

If one platform's build fails, "Re-run failed jobs" on the run; stage and draft
follow once it passes. If the draft job itself failed after creating the draft, delete
the draft first (`gh release delete vX -R Maurdekye/orgtree --yes` keeps the tag), then
re-run: the job refuses to make a second draft. To release without a platform, remove
its job and its file names from `stage` in `release.yml` in a commit, and tag that
commit. Never add or remove assets of a draft by hand: `SHA256SUMS.txt` would no
longer match.

Optional before publishing: install `Orgtree-Setup-X.exe` from the draft on a test
machine (`gh release download vX -R Maurdekye/orgtree -p 'Orgtree-Setup-*'`).
Installing stops a running Orgtree.

## Publishing

One command publishes every app's ready draft, from any PC with the GitHub CLI signed
in with write access to the three repositories:

```
node tools/publish-release.mjs orgtree=X hubchat=Y mailhub=Z     # any of the three
node tools/publish-release.mjs --check orgtree=X ...             # the checks only
```

1. It checks EVERY named draft first and publishes nothing unless all pass: exactly
   one draft for `v<version>`, the tag on GitHub, the draft's SHA256SUMS, the prerelease
   flag, and a green newest release run for that tag whose draft job passed.
2. It publishes them. A stable version becomes "latest", which every installed app
   updates to; an alpha or beta is published as a prerelease and never "latest".
3. Publishing as a person starts each app's `release: published` workflows
   (Orgtree: verify-release and publish-standalone-image; Hubchat: verify-release and
   publish-web-image; mail hub: release-image). Any that hasn't started within a minute
   is dispatched with the tag. (A release published with a workflow's own
   `GITHUB_TOKEN` would start none of them, which is why no workflow publishes.)
4. It waits for those runs and prints each one's result. Exit status 0 only when all
   are green; a red one means: roll back (below), or re-run it.

The **verify-release** workflow then checks the public release once more. It downloads every public asset as an installed app would and checks it against `SHA256SUMS.txt`, the updater feeds (`latest.yml` and, from the first release that has it, `latest-linux.yml` with its embedded blockmap) and the tag, and it checks that GitHub's "latest" release is the right one. A red run means: roll back (below). To check a release again: `gh workflow run verify-release.yml -f tag=<tag>`.

**Required after every stable publish** (4.6.0 was published without it, so
4.6.1-alpha.1 showed no 4.6.0 in its Changelog):

1. Add the release to `docs/releases.json` ([below](#add-it-to-the-changelog)),
   commit it on `main` and carry the commit into every open development line.
2. Run `node --test tests/release-list.test.mjs` on each of those lines.

### Add it to the Changelog

The in-app Changelog lists the releases in `docs/releases.json`, dated by
`published_at`, and shows each one's `docs/release-notes-X.md`, which is its
GitHub description. After publishing a
stable release, add it at the top of `docs/releases.json` in the next commit on
the development line, with both of its times in UTC:

```
{ "version": "X", "published_at": "<gh release view vX --json publishedAt>", "tagged_at": "<git log -1 --format=%cI vX, in UTC>" }
```

Until then the release's own build shows its row with its build commit's time,
and the desktop counts it as the newest release listed (the Changelog opens on it
after the update).
`tests/release-list.test.mjs` fails once a newer version is in development and a
released notes file is still missing from the list. If you edit a published
release's description on GitHub, make the same edit in its notes file: the
Changelog shows the file (2026-10-24: 4.2.0, 4.1.0 and 2.1.0 had been edited only
on GitHub, and were synced back).

## Standalone engine

Every release ships the standalone (headless) engine, starting with 4.5.11 (USER
2026-11-10, "an official headless engine build with this and all future
releases"). It is standing release scope: a release without it is incomplete.
It comes three ways, all one build (USER 2026-11-10 m5b62ba4911bb, "Both"):

- the Linux binary archive on the release;
- the Docker image as a `docker save` archive on the release;
- the public GHCR package `ghcr.io/maurdekye/orgtree-engine`, tagged `<v>`, and
  `latest` for stable releases only (an alpha or beta gets only its version tag).

Next to it, every release ships the **agents image** (USER 2026-11-11
ma411eb20ab4d, "Variant with agents"): `<v>-agents` (and `latest-agents` for a
stable release) on GHCR, and its `docker save` archive plus
`build-info-standalone-agents.json` on the release. It is the plain image plus
Codex and Claude Code (pinned per release, auto-update off), Node.js, the OpenSSH
client with a git-over-ssh default, python3, curl and the Docker CLI, and a
healthcheck without Node.js; see the user guide's "The agents image".

`build-standalone.yml` builds it from the release's commit, with the same
toolchain and release settings as the Linux desktop's engine:

1. **binary** (ubuntu-22.04, so it runs on glibc 2.35 and newer):
   `cargo build --release -p orgtree-engine` from the full checkout, which holds
   every embedded input (the glossary, charters, templates and the Changelog).
   The binary's `--version` must be the release's. It is packed reproducibly as
   `orgtree-engine-standalone-<v>-linux-x86_64.tar.gz`, one folder of the same
   name holding `orgtree-engine`, `README.md` (from `standalone/RELEASE-README.md`),
   `LICENSE` and `THIRD_PARTY_NOTICES.md`.
2. **package** (ubuntu-24.04): `.github/ci/standalone/smoke.sh` extracts the
   archive and starts `orgtree-engine standalone` on a fresh data root with the
   runner's PostgreSQL 16 and no token configured. It needs the ready line, the
   generated token file (0600, printed once), 403 without a token and with a wrong
   one, 200 with it, `orgtree-engine <v>` from `--version` and `/api/host`,
   and after SIGTERM exit status 0 with PostgreSQL gone. Then it builds
   `standalone/Dockerfile` with `ENGINE_STAGE=prebuilt`, so the image carries the
   archive's binary (checked by hash) instead of compiling its own, runs the same
   smoke on the image with a fresh volume (`docker stop` must end with status 0),
   saves it as `orgtree-engine-standalone-<v>-docker-amd64.tar.gz` and writes
   `build-info-standalone.json`: version, commit, both files' SHA-256, the engine
   binary's SHA-256 and the image's **config digest** (`sha256:...`), which stays
   the same through `docker load`, a push and a pull.

3. **agents** (`build-standalone-agents.yml`, ubuntu-24.04): builds
   `standalone/agents/Dockerfile` on the plain image just built (`BASE=<image>:<v>`),
   with Claude Code and Codex pinned to their newest npm versions at that moment
   (recorded in the image's labels and in `build-info-standalone-agents.json`).
   Antigravity is pinned by hand in the Dockerfile (`AGY_VERSION`, `AGY_SHA256`);
   `tests/standalone-agents-antigravity.test.mjs` fails when it is below the
   engine's `MIN_AGY_ACP_VERSION`. The engine must hash the same as the plain image's. `smoke.sh image` runs on it,
   then `smoke-agents.sh`: Claude Code's package is not in the image (only its
   integrity-pinned lockfile), a fresh volume's first start installs it and the
   container turns healthy through its own HEALTHCHECK, both CLIs report their
   pinned versions, auto-update is off, the tools are there, HOME is on the volume,
   and a second container on that volume reuses the install. The Antigravity CLI is
   checked the same way, and its `agy acp` must offer resume, close, pictures and
   sound. It saves
   `orgtree-engine-standalone-<v>-agents-docker-amd64.tar.gz` and writes
   `build-info-standalone-agents.json` (its config digest, the engine's SHA-256 and
   the plain image's config digest it was built on).

**Claude Code in a public image.** Claude Code's licence is "All rights reserved",
and https://code.claude.com/docs/en/legal-and-compliance allows preinstalling it
in a product only under Anthropic's Commercial Terms and that page's conditions.
So the published agents image does not carry Claude Code's package: its first
start installs the pinned version from npm, checked against the lockfile's
SHA-512s (`CLAUDE_CODE_INSTALL=first-start`, the Dockerfile's default). Codex is
Apache-2.0 and is in the image. Do not switch the release to
`CLAUDE_CODE_INSTALL=image` without the user's signed decision.

Nothing is pushed while the release is a draft. Publishing it starts
`publish-standalone-image.yml`: it downloads the image archive from the release,
checks it against SHA256SUMS.txt and `build-info-standalone.json`, `docker load`s
it, pushes `<v>` (and `latest` for a stable release), then the same for the agents
image (`<v>-agents`, `latest-agents`), with the run's own
`GITHUB_TOKEN` (`packages: write`; no other secret or account), reads the tags back
from the registry and checks their config digest. Its summary lists each tag's
config and manifest digests. verify-release, which runs at the same time, waits
for that push: a GHCR tag that is missing or still names the previous release's
image is read again every 20 s for up to 20 minutes (`GHCR_WAIT_S`) before it is
judged. Still missing then is a note (re-run it after the push); another image fails.

**The GHCR package's visibility.** GitHub creates a package private on its first
push, and a workflow token cannot change that. After the first push (4.5.11), the
owner sets it public once: the repository's Packages, `orgtree-engine`, Package
settings, Change visibility, Public. The image's `org.opencontainers.image.source`
label links the package to the repository, so later pushes with the run's token
keep working. Until then, `docker pull` needs a login.

The packaging scripts come from the workflow's own revision, the engine from the
release commit, so an older tag is packaged the current way. `stage` refuses a
release without the archive, and SHA256SUMS.txt covers it like every asset. From
4.5.12 on, verify-release requires all five files (and that the agents image holds
the plain image's engine and was built on it); for 4.5.11 and older it checks them
when present.

### Adding it to an existing release

`release-standalone.yml` adds the standalone engine to a release that lacks it,
draft or published, without rebuilding anything else: 4.5.11, which was tagged
before this, or a release whose standalone build has to be redone. For a published
release it then pushes the image to GHCR (`publish-standalone-image.yml`); a draft's
is pushed when it is published.

```
gh workflow run release-standalone.yml -R Maurdekye/orgtree -f tag=v4.5.11
```

It checks the tag the way `resolve` does, refuses a release that already has
standalone assets, builds the tag's commit with `build-standalone.yml`, uploads
the three files and appends their lines to SHA256SUMS.txt (re-uploaded in place; the
existing lines stay byte for byte). This is the one sanctioned change to a
published release's assets: nothing an installed app reads changes. To redo it,
delete the standalone assets and their SHA256SUMS.txt lines first. Then re-run
verify-release (`gh workflow run verify-release.yml -f tag=<tag>`).

`-f part=agents` adds only the agents image to a release that already has the plain
one (4.5.11, whose plain image was added before the agents image existed): it
builds on the release's own image asset (checked against SHA256SUMS.txt and
`build-info-standalone.json`), so the published plain image and its files stay as
they are, attaches the two agents files and, for a published release, pushes
`<v>-agents` and `latest-agents`:

```
gh workflow run release-standalone.yml -R Maurdekye/orgtree -f tag=v4.5.11 -f part=agents
```
 To push a
published release's images again: `gh workflow run publish-standalone-image.yml -f tag=<tag>`
(`-f parts=agents` for the agents image only).

## Rolling back

- **Before publishing** (a red draft, or a problem found in it): delete the draft and
  the tag, fix, and tag again. No update feed has seen it.
  ```
  gh release delete vX -R Maurdekye/orgtree --yes
  git push origin :refs/tags/vX
  ```
- **After publishing**: mark the previous release as latest. New update checks are
  then offered the previous version again:
  ```
  gh release edit v<previous> -R Maurdekye/orgtree --latest
  ```
  Installs that already updated stay on the new version (the updater doesn't
  downgrade); the fix for them is a new patch release.
- Never replace an asset of a published release: `latest.yml`, `packaged-hashes.json`
  and `SHA256SUMS.txt` would no longer match the installer.

## macOS and Linux (prototypes)

The macOS and Linux builds are "untested builds, but builds nonetheless". On GitHub's
runners the app builds, starts its engine and its bundled PostgreSQL, and answers; the
background engine starts under launchd or systemd; and hired agents on all three CLI
lanes use their Orgtree tools, with the rig's fake CLI standing in for each CLI.
Nobody has run them on a real Mac or Ubuntu PC yet.

**macOS** (`Orgtree-<v>-arm64.dmg` or `.zip`): Apple Silicon only. The app is ad-hoc
signed and not notarized, because notarization needs a paid Apple Developer account.
- On first open, macOS says it can't verify that Orgtree is free of malware.
  - macOS 15 and later: click Done, open System Settings → Privacy & Security, click
    "Open Anyway" (it asks for an administrator password), then open Orgtree again.
  - Older macOS: right-click the app → Open.
  - Or, after copying the app to Applications, run
    `xattr -dr com.apple.quarantine /Applications/Orgtree.app` once.
- Data folder: `~/Library/Application Support/Orgtree v2` (Electron's default,
  inferred).

**Linux** (x86_64): Ubuntu 22.04 or newer, or Debian 12 or newer. It is built against
Ubuntu 22.04's glibc 2.35 (inferred).
- `.deb`, the recommended install: `sudo apt install ./orgtree_<v>_amd64.deb`, then
  start Orgtree from the app menu. This is how the runner installs it: apt pulls in
  its dependencies, and the installed app ran with Chromium's sandbox on (measured on
  Ubuntu 22.04). `chrome-sandbox` is not setuid, so the sandbox uses unprivileged user
  namespaces. On Ubuntu 24.04 the package installs the AppArmor profile that allows
  them (inferred, not run).
- AppImage: `chmod +x Orgtree-<v>.AppImage`, then run it, from a folder you own such
  as `~/Applications` (it updates itself there, see below). It needs FUSE 2:
  `sudo apt install libfuse2` (Ubuntu 22.04) or `libfuse2t64` (24.04). Without it
  (SteamOS has none), run it with `APPIMAGE_EXTRACT_AND_RUN=1` in the environment,
  not with the `--appimage-extract-and-run` argument: the runtime consumes the
  argument, so the restart after an update would try FUSE and fail, while the
  variable carries over (USER 2026-11-19 m33b5b5e1347f: a compatibility requirement,
  documented in `docs/getting-started.md`; the relaunch code is unchanged). See
  "Without FUSE" below. The update test runs it with FUSE (measured on the runner).
  Where unprivileged user namespaces are restricted (a stock Ubuntu 24.04), the
  launcher electron-builder puts in the AppImage adds `--no-sandbox` by itself when
  `unshare -Ur true` fails (read from electron-builder 26.15.3; the runner allows user
  namespaces, so not exercised). Measured in a container, where `unshare` fails: with
  that argument added, the AppImage started as node (`ELECTRON_RUN_AS_NODE`, which is
  how the background engine's unit runs it with FUSE) exits 9, "bad option:
  --no-sandbox". On such a system the unit cannot start that way; not seen on a real
  desktop yet.
- **Without FUSE** (from 4.6.4; `apps/desktop/main/engine-runtime.ts`). Started with
  `--appimage-extract-and-run` or `APPIMAGE_EXTRACT_AND_RUN=1`, the AppImage runtime
  unpacks the whole app (805 MB) into `/tmp/appimage_extracted_<hash of the file>` and
  deletes that folder when the app exits. Every launch of the same file shares the
  folder. Measured with the x64 4.6.3 AppImage in a container without FUSE: a second
  launch that exits removes all of it under the first, which is still running. On a
  Steam Frame this left PostgreSQL without `plpgsql` ("could not access file"), and a
  unit that ran the AppImage file could not start at all (`libfuse.so.2`). So in this
  mode the engine does not run from the extraction. The desktop copies
  `resources/engine` and `resources/ui` once per build to
  `~/.config/Orgtree v2/engine-runtime/<version>-<commit>` (440 MB in 800 files, 3 s
  measured), starts its engine from the copy, and registers the background engine as
  `<copy>/engine/orgtree-engine host`, with a second `ConditionPathExists` on the
  AppImage file. The copy is built in a temporary folder, checked by file count and
  bytes against the app, and renamed into place; the current and the newest other copy
  are kept, and one that a process still runs from is never removed. If the copy
  cannot be made, the engine runs from the extraction as before and nothing is
  registered. The `no-fuse` mode of `.github/ci/linux/desktop-check.sh` runs this on
  the Linux runners: the unit, the host and PostgreSQL run from the copy and keep
  running, with their files, through a second launch and the desktop being killed (a
  Quit stops the background engine on purpose, so the check kills the desktop).
  Not fixed: a second launch still deletes the first launch's Electron files, which
  the runtime does after the app has exited. Files the first desktop has open keep
  working; one it opens later would be missing.
- A build whose version has a prerelease label (a test build such as `4.6.3-frame.1`),
  or a Linux/macOS run launched with a non-default `ORGTREE_V2_DATA` or
  `ORGTREE_V2_PROFILE` override (compared against the effective default folder,
  including a saved `data-location.json` move, and failing closed when path
  canonicalisation fails), never writes, enables, disables or removes
  `orgtree-engine.service`, the autostart entry, the macOS LaunchAgent, or login
  items: the registration belongs to the installed release's effective default
  profile (`unixboot.ts resolveUnixStartupOwnership`, `registersBootEngine`). It
  attaches to a background engine that already answers for its folder, or starts its
  own, and disables the **Run on sign-in** switch for that session. Setting the
  variable to the exact effective default folder (empty/whitespace treated as unset)
  keeps registering with the verified canonical path shared by host and engine.
- The engine the desktop starts itself gets the same `PATH` as the registered one (the
  login shell's, then `~/.local/bin` and the usual folders), not the desktop's own,
  which under Steam is `/usr/local/bin:/usr/bin`. Codex is also looked for in
  `~/.local/bin/codex` and `~/.codex/packages/standalone/current/bin/codex` when
  `PATH` has none.
- For a prerelease such as `X.Y.Z-beta.N`, Debian's version inside the package reads
  `X.Y.Z~beta.N`; the file name keeps the hyphen.
- Data folder: `~/.config/Orgtree v2`, or under `$XDG_CONFIG_HOME` if that is set
  (measured on the runner).
- No 3.x data import: the Linux build ships no Python runtime, which the import
  needs.

**Agents' Orgtree tools** (both platforms): Claude Code and Codex agents get them over
the CLI's own stdio, as on Windows. Antigravity agents reach them through the tool
bridge (`orgtree-engine mcp-bridge`), which here is a Unix socket in a private folder
(0700, the socket 0600): `<data>/bridge`, or a folder under `$XDG_RUNTIME_DIR` or
`$TMPDIR` when that path is too long for a socket address (decision 66). Antigravity
runs its hooks through a shell; a hook path a shell would split (the data folder is
`Orgtree v2`) runs from a 0700 copy in a space-free private folder. Each CLI runs in
its own process group: killing, interrupting or retiring an agent's CLI signals the
whole group (SIGTERM, then SIGKILL 3 s later), and so does letting go of a closed CLI,
as dropping its job does on Windows. `orgtree-engine serve` stops cleanly on SIGTERM,
SIGINT or SIGHUP, as the background host does: its agents settle, their CLIs end, and
its hosted mail hub stops.

**Background engine** (both platforms): the installed app registers it at every launch
(`apps/desktop/main/unixboot.ts`): a LaunchAgent
(`~/Library/LaunchAgents/com.maurdekye.orgtree.engine.plist`) on macOS; a systemd user
unit (`~/.config/systemd/user/orgtree-engine.service`) on Linux, or an XDG autostart
entry where `systemctl --user` doesn't answer. It runs `orgtree-engine host`, and the
desktop attaches to it. Its PATH is the user's login-shell PATH (`$SHELL -ilc` and
`$SHELL -ic`, read with a clean environment) ahead of `~/.local/bin`,
`/opt/homebrew/bin` (macOS), `/usr/local/bin` and the system folders, so CLIs installed
with nvm, volta, an npm prefix, bun or Linuxbrew are found. A changed PATH or app
location rewrites the registration at the next launch and restarts the engine onto it
(inferred from code). If registration fails, the app starts its own engine as before,
with the PATH it was opened with; a macOS app opened from Finder gets a minimal one
(inferred). In a session without a D-Bus session bus, Electron sets
`DBUS_SESSION_BUS_ADDRESS=disabled:` inside the app, which makes `systemctl --user`
fail (measured on the runner); the app then runs every `systemctl --user` call without
that variable.

### Linux arm64

`build-linux.yml` takes `arch`: `x64` (the default) or `arm64`. The arm64 build runs the
same steps on GitHub's `ubuntu-22.04-arm` runner. Nothing is cross-compiled: the engine,
the mail hub and PostgreSQL are built on the ARM runner, and Electron is its arm64
build. Its files carry the architecture, so they sit beside the x64 ones:

| arm64 file | what it is |
|---|---|
| `Orgtree-<v>-arm64.AppImage` | the portable app |
| `latest-linux-arm64.yml` (`beta-`/`alpha-linux-arm64.yml` for a prerelease) | its updater feed. An arm64 AppImage asks for this file by itself (electron-updater adds the architecture to the feed's name for anything but x64), so the two AppImages never read each other's feed |
| `orgtree_<v>_arm64.deb` | the Ubuntu/Debian package (no updater, as on x64) |
| `build-info-linux-arm64.json` | the build's `build-info.json` |

The x64 names, paths, cache keys and artifact name are what they were
(`.github/ci/linux/arch.sh` holds the difference).

**Part of the release.** `release.yml` has one switch, `LINUX_ARM64`, and it says
`release`: `stage` waits for the arm64 build (`linux-arm64` is in its `needs`), requires
the four files, lists them in `SHA256SUMS.txt` and attaches them to the draft, and
verify-release checks them as it checks x64. A red arm64 build stops a release, like any
other build. The four files and their own `SHA256SUMS-linux-arm64.txt` are still also the
run's artifact `candidate-linux-arm64-<tag>` (kept 14 days), which is how a build reaches
a tester before it is published.

To take arm64 out of a release again, set `LINUX_ARM64: candidate` and remove
`linux-arm64` from `stage`'s `needs`. The arm64 build then still runs on every tag and
every test run, but `stage` neither waits for it nor takes its files: the staged set,
`SHA256SUMS.txt` and the draft are exactly what they are without it, and a red arm64
build cannot stop a release. Both modes were run once in test mode on 2026-11-19: as a
candidate the staged names were those of published v4.6.3 (run 44482893173); as
`release` they were those plus the four arm64 files (run 44490672383).

**What the arm64 build proves**, on the runner (first run 44482854610, 2026-11-19, at
7aef30d, 29 minutes with cold caches, every step green):
- every step of the x64 build: the engine unit tests, the packaged engine, the AppImage
  under Xvfb, the `.deb` installed with apt, the background engine in both layouts, the
  four desktop-like starts, the agent tool calls, and the AppImage updating itself from N
  to N+1 over a loopback feed named `latest-linux-arm64.yml`;
- one step x64 doesn't have (`.github/ci/linux/glibc-floor.mjs`): every ELF file in the
  package is aarch64, and none needs a glibc newer than 2.35, Ubuntu 22.04's. Measured in
  that run, 78 files: the engine, the mail hub and PostgreSQL need glibc 2.34, Electron's
  own programs 2.25. The per-file report is the artifact `orgtree-linux-arm64-glibc`.
  A file whose symbols cannot be read (objdump missing or failing) has no verdict and
  fails the step; only a file objdump itself calls "not a dynamic object" counts as
  having none.

Not tried in CI: a real ARM desktop, SteamOS (a tester's Steam Frame runs it without FUSE), an update
from a public feed. The x64 build's "inferred" notes below hold for arm64 as well.

**Linux updates (the AppImage only).** An AppImage started from its file reads
`latest-linux.yml` from the latest GitHub release, as the Windows app reads
`latest.yml`. It downloads a newer version differentially: only the blocks that
changed, found by comparing the blockmaps embedded in the old and the new AppImage. It
applies the update on the same automatic path as Windows: when no agent is busy and
nobody has touched the keyboard or mouse for 60 s, or from "Update now". The
background engine stops first. Then the new file is copied next to the old one and
renamed over it, so the AppImage keeps its path, and launchers and the systemd unit
keep working. Last, the new version starts and brings the background engine back. A
folder the user can't write is refused before anything stops. The `.deb` has no
updater: install a new one with apt. On macOS the updater would need a Developer ID
signature, so updates there stay manual.

**What every macOS and Linux build proves** (after packaging, on the packaged engine):
- Engine unit tests: `cargo test --release -p orgtree-engine --bin orgtree-engine --
  bridge:: runtime::agy:: winproc::`; each of the three areas must run a test.
- Background engine (`.github/ci/boot-engine-smoke.mjs`): register, start, answer for
  its data folder, stop. A stand-in `codex` that only the login shell's PATH finds
  (`~/.npm-global/bin`, set in the shell's profile by `.github/ci/unix/login-shell-cli.sh`)
  must show as installed at that path. Linux runs it for the `.deb` layout and the
  AppImage. On the runner `systemctl --user` answers once lingering is on, so the
  autostart fallback is not exercised.
- Agents (`.github/ci/unix/agent-tools-smoke.sh`, data folder `<tmp>/Orgtree v2`): one
  hired agent per CLI lane (Claude on haiku, Codex on luna, Antigravity on flash; the
  rig's fake CLI found the way the engine finds the real ones) makes a real
  `orgtree_status` call. A lane passes only if the tool answered and the engine then
  reports that status. Without the Unix bridge the Antigravity lane fails (measured:
  "the tool bridge needs Windows named pipes").
- An Antigravity agent without shell rights has `run_command` denied by its
  PreToolUse hook.
- A child that a CLI starts is gone within 20 s when its agent is retired mid-turn, when
  its idle agent's process is stopped, and when the engine gets SIGTERM mid-turn.
- The hosted mail hub answers `/healthz` (a failure there is a warning). After SIGTERM
  the engine exits by itself, its hub is gone and its port free, and a second start on
  the same data folder hosts the hub again.
- Every app smoke (AppImage, `.deb`, the macOS app) ends with SIGTERM to the engine
  (macOS: `launchctl bootout` of the background engine first) and requires no hub left
  running and port 7370 free (`.github/ci/unix/hub-gone.sh`).
- Linux: the update feed (`.github/ci/linux/check-update-feed.mjs`): `latest-linux.yml`
  names the AppImage with its exact size and SHA-512, and its `blockMapSize` is the
  blockmap embedded at the end of the AppImage, which must cover every byte before it.
- Linux: the AppImage updates itself (`.github/ci/linux/update-test.sh`):
  - **Setup:** this commit is packaged twice, as N = X.Y.Z and N+1 = X.Y.(Z+1), with
    a loopback feed in place of GitHub's. Nothing else is changed in the app.
  - **Install:** N goes to `~/Applications/Orgtree-<N>.AppImage` and starts with FUSE,
    a virtual display, systemd --user and umask 0002 as on Ubuntu (N+1 inherits it).
    There is no agent CLI, so the "No agent harness" notice stays open throughout.
  - **The update itself:** nothing is clicked. The app's own automatic path does the
    rest.
  - **Passes when:**
    - the file at that path is N+1 and no staged copy is left;
    - one desktop, the background engine's host (a systemd unit) and the engine all
      run from N+1, and nothing of N runs;
    - the engine answers;
    - N's desktop exited cleanly;
    - `update-log.json` records the in-place handoff and the relaunch;
    - `~/.config/Orgtree v2` and its `data` folder are 0700 and the unit carries
      `UMask=0077`, at N's start and after N+1's relaunch.
  - **Also reported:** whether the download was differential, and every `systemctl`
    call the app made.
- Linux: the AppImage's start as on a stock Ubuntu desktop
  (`.github/ci/linux/desktop-check.sh`):
  - **Setup:** a D-Bus session bus, and umask 0002 for the session and for
    systemd --user's services. That is what Ubuntu's pam_umask gives a user with a
    private group, and the runner's user manager does the same (measured).
  - **Three starts:** fresh; over folders a 4.1.1 install left at 0775; and through
    the autostart fallback.
  - **Each must show:**
    - the desktop attaches to its background engine and finishes starting;
    - `~/.config/Orgtree v2` and its `data` folder are 0700;
    - the systemd unit carries `UMask=0077`.
  - **Then `~/.config` at 0775,** a folder Orgtree must not change. The desktop
    must refuse its engine at once and print that folder with the `chmod` that fixes
    it, and `~/.config` must stay as it was. After the printed command, a second
    start (same profile, engine still running) must attach as usual.
  - **Why:** 4.1.1's systemd-started engine created its data folder 0775, and the
    desktop refused it as "writable by others" and never finished starting (measured
    on the runner). 4.1.2 fixed Orgtree's own folders, but with `~/.config` at 0775
    its desktop still never asked the engine for its identity within 150 s and said
    nothing (measured). `.github/workflows/linux-desktop-check.yml` runs the first
    three starts on any published AppImage.

**Not there yet** (both platforms):
- No automatic updates on macOS or for the Linux `.deb`; download those by hand. The
  Linux AppImage updates itself from the first release that has `latest-linux.yml`
  (see [Linux updates](#macos-and-linux-prototypes)); getting to that release from
  4.1.x is still a manual download.
- No Git credential bridge: the exchange answers "unavailable" outside Windows. Agents
  run as the user and use the user's own Git credential helper (inferred).
- No Claude usage readings on macOS: `usage.rs` reads the token from
  `~/.claude/.credentials.json`, and Claude Code on macOS keeps it in the Keychain
  (inferred). Hiring is unaffected: the account email in `~/.claude.json` counts as
  signed in.
- No phone setup: it opens a Windows firewall rule, so macOS and Linux leave it out.
- Linux, from its port's list: also no "Run as administrator", tray left-click list,
  taskbar attention icons, `pid:N` process watchdogs, or memory floor for warming
  CLIs. These are gated off, not deleted.
- macOS only: if the engine is killed, its PostgreSQL keeps running until the next
  start. Linux stops it with the engine (measured).

## Test runs

Optional: the tag run needs no rehearsal, since it stops at a draft nobody else sees.
A push to the branch `ci-test/orgtree-release` runs the whole pipeline as a test.
No release is created; the staged assets are the run's artifact.
Each `build-<platform>.yml` also runs on its own from a push to
`ci-test/orgtree-windows`, `ci-test/orgtree-macos`, `ci-test/orgtree-linux`,
`ci-test/orgtree-linux-arm64` (the arm64 Linux build alone) or
`ci-test/orgtree-standalone`.
A manual run can test any tag or commit, and can rehearse the draft step too:

```
gh workflow run release.yml -R Maurdekye/orgtree -f ref=vX
gh workflow run release.yml -R Maurdekye/orgtree -f ref=<commit> -f draft=true   # + a hidden, tagless draft, checked, then deleted
```

A manual run is always a test, even one started from a tag: only a pushed tag
makes a release. A rehearsal draft is named `ci-test-draft-<run id>`, creates no tag,
and is deleted at the end (`-f keep_draft=true` leaves it for a look).

## If GitHub disappears

The release tool is unchanged and still builds everything locally.

1. On a Windows PC with the pinned toolchains below, run the one-time
   provisioning: `node tools/provision-postgres.mjs`. (Since 4.6.1 there is no
   Python runtime to provision; an older v1 PostgreSQL payload converts with
   `node tools/provision-postgres.mjs --rewrite-manifest`.)
2. Build the engine and the mail hub:
   ```
   cd engine/rs && ORGTREE_RELEASE_BUILD=1 ORGTREE_BUILD_COMMIT=<short sha> cargo build --release
   cd engine/mailhub && cargo build --release
   ```
3. Run `npm run release:windows -- X`. It writes the six assets to `release/upload`.
   Add `--publish` only when a GitHub repository exists to publish to.
4. macOS and Linux: on an Apple Silicon Mac, or an Ubuntu 22.04 PC, follow the steps
   of `build-macos.yml` or `build-linux.yml` in order. They use only the pinned
   toolchains below and the scripts in `.github/ci/macos` or `.github/ci/linux`.

## Toolchain pins

These are the versions the hand-built 4.0.x releases were built with. The CI uses
them exactly:

| Tool | Version | Where it's pinned |
|---|---|---|
| Rust | nightly-2025-12-12 (rustc 1.94.0-nightly f52090008) | `build-windows.yml`, `build-macos.yml`, `build-linux.yml`, `build-standalone.yml` |
| Node / npm | 24.12.0 / 11.6.2 | the same three |
| PostgreSQL (Windows) | 18.6-4, by SHA-256 | `tools/postgres-runtime-pin.json` |
| PostgreSQL (macOS) | EDB's 18.6-4 binaries zip, by SHA-256 | `.github/ci/macos/postgres-pin.json` |
| PostgreSQL (Linux) | 18.6, built from the upstream source tarball, by SHA-256 | `.github/ci/linux/build-postgres.sh` |
| Electron / electron-builder | from `package-lock.json` | `package-lock.json` |
| GitHub Actions | official `actions/*` only, pinned by commit SHA | every workflow |

The runner images are pinned by name (`windows-2025`, `macos-15`, `ubuntu-22.04`, and
`ubuntu-22.04-arm` for the arm64 Linux build).
GitHub updates their contents weekly; the toolchains above are installed explicitly.
The Linux build uses Ubuntu 22.04, the oldest supported runner, so the AppImage
should run on Ubuntu 22.04 and newer (it needs at least 22.04's glibc; inferred).

## How a CI build compares with the hand-built 4.0.1

> Historical (4.0.1): the Python runtime and `pg-custodian.exe` named below no
> longer ship (4.6.1, [Python removal](python-removal.md)).

Run 37926248008 rebuilt the tag `v4.0.1` in CI and compared every file with the
published release. Its report is that run's `orgtree-windows-compare` artifact.

- `engine-hashes.json` is byte-identical.
- 13 of the 15 files in the installer are byte-identical. The other two are the app
  payload and the uninstaller, which the installer generates on every build.
- 3683 of the 3705 files in the app payload are byte-identical. No file is extra, and
  none is missing except two empty `REQUESTED` markers.

The 22 payload files that differ, and why:

| Files | Why they differ |
|---|---|
| `orgtree-engine.exe`, `pg-custodian.exe` | Rust embeds the builder's source and registry paths (inferred, not disassembled) |
| `postgres-runtime-manifest.json` | it records `pg-custodian.exe`'s hash |
| `app.asar`, `build-info.json`, `Orgtree.exe` | the build time (`builtAt`) is packed into `app.asar`; `Orgtree.exe` embeds the archive's integrity hash (inferred) |
| 5 Python launchers (`site-packages/bin/*.exe`) and their `RECORD` files | each launcher names the provisioning machine's `python.exe`; the app never runs them |
| `RECORD` of psycopg-binary and tzdata, `runtime-manifest.json` (order only) | the published runtime was provisioned with those two packages named explicitly, which the committed provisioning script doesn't do. Same 23 packages at the same versions and hashes |
| `engine/mailhub/.git` | a git pointer file that 4.0.x packages by accident; from 4.1.0 the packaging leaves the folder out |

The published metadata files differ only where their inputs differ. In
`build-info.json` that is `builtAt` and three hashes. In `packaged-hashes.json` it is
the hashes above and the installer's own hash.

Re-provisioning the Python runtime locally today gives CI's runtime, not the published
one: the provisioning script no longer produces the two `REQUESTED` markers.

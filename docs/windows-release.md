# Windows release workflow

Orgtree 3.0.0 and later are released through this command, like 2.x was. The
private alpha version named by `PRIVATE_ALPHA_VERSION` in
`tools/private-alpha-policy.mjs` is still refused by this public release path,
including candidate-only mode, and is built only with the separately gated
[private alpha packaging command](private-alpha-packaging.md). Do not create a
tag, GitHub release, or updater manifest for an alpha version. Releases are
cut from `main`; 2.x maintenance lives on `release/2.x`.

Windows releases used to depend on scratch scripts and remembered filenames.
The repository-owned `release:windows` command now builds one exact candidate,
derives the two release manifests, stages the updater names, and records the
installation handoff. The default command is local-only. It never tags, pushes,
publishes, installs, launches, stops, restarts, or deploys Orgtree.

## Source verification baseline

The default verification range begins at the last successfully built candidate
whose full Node and renderer gates both passed. Its intact receipt is stored as
`orgtree-last-fully-gated.json` in Git's common directory, shared by this
repository's worktrees. Focused builds do not advance that record. A test-only
tip therefore still covers application changes since that fully gated build.
When no usable record exists, the default runs both full suites.

`--base <sha>` is an explicit operator declaration of a previously fully gated
build, useful when adopting this tooling after an older release. Use the SHA
from that release's full-gate receipt, never the candidate's immediate parent.
Once a usable record exists, an explicit base can widen the comparison range
but cannot narrow it past the recorded fully gated SHA.

For shell quoting, line endings, test provenance and P03 queue commands, see
[machine traps](machine-traps.md).

## Prerequisites

Run the command from a clean private Git worktree based on the intended `main`
commit. The worktree must have its own real `node_modules`; do not run `npm ci`
or `npm install` through a junction to another checkout. The following must be
available before the command starts:

- Node.js and npm, with the lockfile dependencies installed in that worktree.
- The release engine executables, built by `ORGTREE_RELEASE_BUILD=1 cargo build --release`
  in `engine/rs` (`orgtree-engine.exe`, `orgtree-credential-broker.exe` and the
  post-Setup relaunch helper `orgtree-installer-relaunch.exe`) and by
  `cargo build --release` in `engine/mailhub` (`orgtree-mailhub.exe`).
- The PostgreSQL payload, provisioned with `npm run postgres:provision`
  (`node tools/provision-postgres.mjs`): `engine/postgresql/` and its v2
  `engine/postgres-runtime-manifest.json`. Since 4.6.1 there is no embedded
  Python runtime to provision or stage ([Python removal](python-removal.md)).
- A checked-in `docs/release-notes-<version>.md` file with non-empty content.
- A package version and both `package-lock.json` version surfaces that already
  equal the explicit target version. This command does not edit `package.json`
  or `package-lock.json`; make and commit the version/release-notes change
  separately first. The target may be a final `MAJOR.MINOR.PATCH` version or a
  prerelease in the exact `MAJOR.MINOR.PATCH-beta.N` form (`alpha.N` is also
  accepted), with `N` an integer without leading zeroes. An `-RCn` label is
  refused — see below.
- A reachable `origin` remote and public GitHub API access. The command checks
  remote tag and release collisions and fails closed when it cannot establish
  that the target is unused.

The normal release remains unsigned. No signing credentials or signing step are
introduced by this workflow.

## Focused verification

Routine release checks use the bounded selector below:

```powershell
npm run verify:release
```

Release tooling, receipt, and release-fixture changes select the focused release
and receipt checks. Installer or upgrade changes select the installer checks plus
the release checks. Application, engine, package, build, or unknown changes
escalate to the full Node and renderer suites. The selector prints its profile,
changed paths, reason, safety escalation, and gate actions before any check runs.

Source, version, build, artifact, and publication are separate gates. A passing
source receipt may be reused only when its profile, exact commands, tested source
scope, and byte-level source fingerprint all match. The candidate must match too,
unless Git proves the new candidate is a version-only commit. A version-only
commit is identified by comparing the Git contents of each changed package
version surface, with the matching `docs/release-notes-<version>.md` file
permitted as release metadata; editing any other package content or mixing in
another path escalates. Explicit changed-path lists must exactly equal the Git
diff, so omitting an affected file cannot under-select tests. Version metadata,
packaging, and publication advancement do not by themselves rerun unchanged
source checks.
Receipts include each command, captured output, per-check duration, total
duration, and the immutable receipt fingerprint. A changed or malformed receipt
is ignored and the relevant check runs again.

The practical unchanged-code target is the focused profile's measured duration,
recorded in its receipt on the Windows machine. Do not substitute a guessed
threshold for that measurement; a profile regression is visible in the receipt.

## Produce a candidate

```powershell
npm run release:windows -- <version>
```

The command derives its changed-file set from Git and runs the selected source
profile before building. A prior receipt may be supplied with
`--verification-receipt <path>`; it is reused only when the Git diff, tested
source scope and bytes, exact commands, and receipt fingerprint agree. The
canonical manifest records the receipt, so an unrelated standalone green run
cannot satisfy the release gate.

The version is required and must be a final `x.y.z` semantic version or an
`x.y.z-beta.N` prerelease. Before building, the command refuses a dirty
tree, version drift, missing release notes, a local or remote tag collision, a
public release collision, and missing runtime or packaging prerequisites.

Prereleases use `MAJOR.MINOR.PATCH-beta.N` exactly, for example `2.1.9-beta.0`;
successive prereleases increment `N`. Final releases remove the
suffix and use `MAJOR.MINOR.PATCH`. The version is carried unchanged through
the application/build metadata, installer source name, hyphenated updater
asset name, manifests, and installation handoff. Do not use an ad-hoc filename
counter such as `-2` or `-3` as a candidate identity.

⚠ **An `-RCn` label is refused, and this document used to recommend it.** The
updater reads the first dot-separated component of a prerelease label as a
*channel name* and only accepts a release on a matching channel. `2.1.5-RC3`
therefore sits on a channel whose only member is itself: measured, such a build
is offered its own version, finds it is not newer, and never updates again. The
updater recognises exactly two labels as a prerelease line that also moves up to
stable — `alpha` and `beta` — so a `2.1.9-beta.0` build receives newer betas and
takes stable `2.1.9` when it appears. The code changed to refuse `RC` outright;
the paragraphs above did not, and on 2026-09-19 a release owner read them, told
their coordinator that `-beta.N` would be rejected and an RC was required, and
had it exactly backwards. The command's own refusal message carried the same
stale advice and has been corrected with it.

The build uses the existing `npm run package:win` path and always forwards
`--publish never` to electron-builder. Credentials in `GH_TOKEN`, a logged-in
`gh` CLI, or the package's GitHub configuration do not change this default.
The existing package preflight still checks the complete engine/UI
input set, release channel, build commit, clean tree, and build input hashes.

Successful output is under the ignored `release/` directory:

```text
release/
  Orgtree Setup <version>.exe
  Orgtree Setup <version>.exe.blockmap
  latest.yml
  win-unpacked/resources/
  engine-hashes.json
  packaged-hashes.json
  upload/
    build-info.json
    engine-hashes.json
    latest.yml
    Orgtree-Setup-<version>.exe
    Orgtree-Setup-<version>.exe.blockmap
    packaged-hashes.json
  release-manifest.json
  installation-handoff.json
```

`Orgtree Setup <version>.exe` and its blockmap are the untouched
electron-builder outputs. The files in `release/upload/` are byte-for-byte
copies. In particular, the spaced installer is not renamed in place: the
updater-facing copies use `Orgtree-Setup-<version>.exe`, exactly as `latest.yml`
references them.

The command verifies every staged file's size, SHA-256, and SHA-512. It also
checks `latest.yml`'s version, updater path, installer size, and base64 SHA-512
against the staged installer. It verifies the packaged resource hashes and the
build identity before writing the candidate manifest.

The command also verifies the packaged engine as an installed-shaped payload
(since 4.6.1 it ships no Python runtime; see [Python removal](python-removal.md)):

- `release/win-unpacked/resources/engine` must hold exactly the shipped entries:
  `orgtree-engine.exe`, `orgtree-credential-broker.exe`,
  `orgtree-installer-relaunch.exe`, `orgtree-mailhub.exe`,
  `postgres-runtime-manifest.json` and `postgresql/`. Anything else (an
  `engine/runtime` Python tree, `*.py` sources, `backend/`,
  `pg-custodian.exe`) is refused by name;
- each of those files must be byte-identical to the build output it was copied
  from, and the PostgreSQL tree must match its manifest, which must match the
  checkout's;
- the packaged `orgtree-engine.exe` must start and report the release version;
- the built installer's own payload is then extracted (with the dependency
  tree's 7-Zip; the installer is never executed) and must carry the identical
  engine payload.

## Manifest rules

`engine-hashes.json` is a flat object mapping each packaged engine file
(`engine/orgtree-engine.exe`, `engine/orgtree-credential-broker.exe`,
`engine/orgtree-installer-relaunch.exe`, `engine/orgtree-mailhub.exe`,
`engine/postgres-runtime-manifest.json`, sorted) to the SHA-256 of the build
output it is copied from. (Until 4.6.0 it hashed the tracked `engine/**/*.py`
sources, which shipped as-is.) It is serialized with sorted keys, two-space
indentation, CRLF line endings, and a final newline.

`packaged-hashes.json` has this exact top-level order and schema:

```json
{
  "commit": "<full 40-character SHA>",
  "version": "<version>",
  "files": {
    "app.asar": "<sha256>",
    "build-info.json": "<sha256>",
    "engine/orgtree-engine.exe": "<sha256>",
    "engine/orgtree-credential-broker.exe": "<sha256>",
    "engine/orgtree-installer-relaunch.exe": "<sha256>",
    "engine/orgtree-mailhub.exe": "<sha256>",
    "engine/postgres-runtime-manifest.json": "<sha256>"
  },
  "engine": {
    "files": "<count of shipped engine files>",
    "sha256": "<digest over every shipped engine file's path and sha256, sorted>",
    "version": "<the version the packaged orgtree-engine.exe reported>",
    "postgresManifestSha256": "<sha256 of the PostgreSQL manifest>",
    "payload": { "files": "<count>", "sha256": "<digest>", "version": "<version>" }
  },
  "installerSha256": "<sha256>"
}
```

The `engine` section records the verified engine payload (until 4.6.0 this
section was `runtime`, the embedded Python tree's digest).
`verifyLocalCandidate` recomputes the digest from the staged
`win-unpacked/resources` tree and refuses a mismatch.

It uses two-space indentation, CRLF line endings, and a final newline. The
resource values hash the actual files under `release/win-unpacked/resources`.
Both manifests are generated by `tools/release-windows.mjs`; no scratch-only
derivation script is needed.

`release/release-manifest.json` has schema
`orgtree.windows-release/v1`. It records the full commit, version, `v<version>`
tag, checked-in notes path, all six staged asset names and paths, byte sizes,
SHA-256/SHA-512 values, the spaced source installer name, and the hyphenated
updater name. `release/installation-handoff.json` has schema
`orgtree.windows-installation-handoff/v1` and carries the same identity plus
the installer hash and the read-only verifier command for the coordinator.

## Explicit publication

Only the explicit flag enters publication:

```powershell
npm run release:windows -- <version> --publish
```

The candidate is built and fully verified before any tag or GitHub mutation.
Publication then:

1. Rechecks that the local tag, remote tag, and public release are absent.
2. Creates the lightweight `v<version>` tag at the exact candidate commit and
   pushes only that tag.
3. Creates a GitHub draft release from the checked-in release notes and uploads
   the complete six-file canonical asset set.
4. Promotes the draft to a normal, non-prerelease Latest release.
5. Downloads every uploaded asset through its public release URL and verifies
   the names, metadata sizes, bytes, SHA values, build identity, updater
   `latest.yml`, tag target, release state, and `/releases/latest` result.

The public verifier does not treat `target_commitish: "main"` as the commit
proof. It resolves the public tag reference and requires its final commit SHA
to equal the candidate SHA. It also requires exactly the six canonical assets;
an installer uploaded with spaces or an omitted `latest.yml` fails verification.

The GitHub release configuration comes from `package.json` and must name the
`Maurdekye/orgtree` repository. A GitHub token or logged-in `gh` CLI is required
only for this explicit phase. The command never replaces an existing release
or silently accepts a partial asset set. It does not auto-delete a GitHub
release after a failed CLI call: a network or process error can be ambiguous
about whether a draft was created, so deleting by tag could remove a
pre-existing private draft. If a failure occurs after the tag push, inspect the
remote tag and any draft before retrying. If public verification fails after
promotion, treat the release as unverified and do not claim that installation
is safe until the coordinator resolves the reported mismatch.

## Upgrade an existing desktop installation

The assisted Windows installer recognizes an existing Orgtree V2 installation
only when the application registry record, the matching uninstall record, and
the recorded executable and uninstaller files agree. New installs write the
`OrgtreeUpgradeMetadata=1` marker in both registry records. An older V2 install
without that marker is not guessed or modified; the installer presents the
ordinary full setup flow instead. If both per-user and all-users records are
valid, the installer also avoids guessing and uses the full setup flow.

For one-click upgrades, the wizard shows `Upgrade` as the primary action and
`Advanced setup` as the opt-out. `Upgrade` restores the recorded install scope
and directory, skips the mode and directory choices, and keeps existing
shortcuts, boot registration, and user-data locations. It requests a graceful
close by starting the installed executable with the private
`--installer-upgrade` control argument. The running app handles that argument by
quitting through a dedicated bounded graceful-only engine shutdown path; the
helper waits for the exact recorded executable to exit before file replacement.

Waiting for `Orgtree.exe` is not on its own enough, and 2.1.3-RC4 is why. The
engine ran (3.x) from `<InstallDir>\resources\engine\runtime\python.exe` and started
its own agent and MCP subprocesses (the Rust engine does too), none of which is named `Orgtree.exe`, so
none of them was detected, asked to close, or verified as gone — while a
running image is exactly what Windows will not let the installer replace. The
helper therefore also waits for the whole installation tree: every process
whose image lives under the install directory, and every descendant of one. It
reports which processes are holding the upgrade rather than naming them
generically.

After a successful interactive Upgrade, the installer skips its final Finish
page and schedules one launch under the original user token. The detached
launcher is staged in the original user's temporary directory before any
all-users UAC elevation, waits for the installer process to exit, and then
starts the replaced desktop, so installer bookkeeping is complete first even
when an alternate administrator account performs the elevation. Fresh installs
and silent/unattended invocations do not use this upgrade-only launch path; a
failed or cancelled upgrade remains visible and does not relaunch.

Two things make that a real check rather than a hopeful one. First, the tree is
read by an enumeration that reports parentage — CIM, falling back to WMI — and
if neither can answer, the helper says so and refuses instead of reporting a
quiet tree it could not actually see. A reading that cannot see descendants can
never establish that there are none. Second, the tree is recorded once before
the application is asked to close, and that recording does two jobs afterwards.
Every process it named must be observed to exit, and every id it named also
stays an ancestry seed for each later scan, whether or not that process still
exists. An engine process that starts a helper whose own image lives elsewhere —
an agent CLI, `node`, `uv` — and then exits leaves a child that no later scan can
otherwise connect to the installation, because its parent id points at a process
that is gone. That holds whether the child was started before the recording or
after it. A seed is only a seed: it is never itself reported as holding the
installation unless a scan actually observed it.

A process id is not an identity, though, and both of those jobs used to assume it
was. Windows writes a process's parent id once, at creation, and never revises
it, so an orphan goes on naming a number that its parent released long ago — and
when the engine is later given that number, a closure over parent ids alone walks
straight from the installation into unrelated processes. 2.1.6-beta.1 refused an
upgrade that way, naming eight Windows processes that had nothing to do with
Orgtree. The same assumption ran the other way in the recorded-tree check: an id
that Windows had handed to something else still answered "alive". Both are
settled by creation time, which cannot be argued with — a process cannot be the
child of something that did not exist yet, and a process holding an id since
before the recording is not the process that was recorded. Neither test weakens
anything: a parent id is only rejected when the impossibility is established, a
recorded process is only cleared when this reading positively shows a different
process holding its id, and an unreadable creation time on either side leaves the
process exactly where it was — in the tree, holding the upgrade.

The background engine needs its own step, and a 4.2.0 alpha upgrade is why. On an
all-users installation the "Orgtree Background Engine" task starts
`resources\engine\orgtree-engine.exe host` at boot, whether or not anyone opens a
window. A running window stops that engine on its way out, but with no window
open nothing asked it to: the helper waited its whole budget on the engine and
the hundreds of processes it had started (PostgreSQL, agents), and Setup refused,
twice, on the user's machine (2026-10-10). The elevated boot step that does stop
it only ran after that check. So when the installation tree is not quiet, the
helper now asks the background engine to stop itself, the way the window does:
the boot host's `engine-attach.json` in the user's data folder names the
engine's port and token, it is trusted only under the window's own rule (owned
by the user, writable by nobody else, no folder above it replaceable by anybody
else), the engine it names must be this installation's, path-verified, and its
identity must answer for that process and data folder. Then the same
authenticated `POST /api/desktop/shutdown`, and the engine's own stop budget
(150 s: agents, mail hub, then PostgreSQL) for its tree to go. The engine ends
its agents' CLIs itself, and its host exits 0, so the task does not restart it.
On an all-users installation the helper leaves the engine's tree to the boot
preflight instead of refusing over it: Prepare (`tools/boot-engine-task.ps1`)
disables the task, asks the engine the same way, ends the task only when the
engine cannot be asked (ending the task ends only the host; the engine sees its
host exit and stops by itself), and confirms the whole tree has gone, within the
same 150 s, before a single file is copied. When the engine truly cannot be
stopped, the message names it and says what to do: open Orgtree, choose
`Quit Orgtree` from its tray menu, then `Retry`.

One process runs from that folder without being the background engine, and a
4.3.0 alpha upgrade is why it gets its own rule. The desktop starts a
core-recovery observer, `resources\engine\orgtree-engine.exe core-recovery
watch`, outside every job, so that a crashed desktop is relaunched (decision 72).
When Setup or the in-app updater closes the desktop, the desktop first enters a
180-second installing transition, and the observer of 4.3.0-alpha.0 and alpha.1
waits that allowance out after the desktop has gone, then relaunches the old
application. The boot step waited for it with its 150 s budget, so both real
upgrades to alpha.1 failed (2026-10-14). Later engines stand down as soon as
their desktop closes for an install. An older observer is ended by the helper
and by the boot step, and nothing else is: only this installation's engine
image, only the `core-recovery watch` command line, only once the desktop it
watches is verifiably gone (no process holds its id, or the one holding it is
younger than the observer or runs an image from outside the installation; an
unreadable answer leaves it running), after three seconds in which a newer
observer stands down by itself, and through a handle taken before its identity
is checked once more (coordinator ruling 2026-10-14). The log records each one.
When the boot step still times out, it names what is running: the dialog shows
five processes (pid, name, path, parent, and the engine binary's mode),
`%TEMP%\orgtree-installer-upgrade.log` lists every one.

An update keeps the user's "Run on boot" (it was "Run on startup"; decisions 70
and 83). Prepare records it as `RunOnStartup` in
`HKLM\SOFTWARE\Orgtree\BootEngine` when the desktop's switch has not already
done so, taking it from the user's own `desktop-settings.json`, else on, and
deletes the record's old `StartupMode`. Register then writes both tasks (the
boot engine and the credential helper) enabled or disabled to match, and
starts them only when it is on. An update from 4.3.x also deletes the
installer's own "Orgtree Sign-in Engine" task (decision 79's), after stopping
it.

Apart from that observer, the installer still does not force-kill a process. A
timeout, a path-verification failure, a tree that cannot be enumerated, or a
tree that does not go quiet leaves the installation untouched and offers
`Retry` or `Cancel`.

Elevation for an all-users upgrade happens when the install mode is selected,
which is where electron-builder elevates for every other all-users install, and
the window is hidden first. 2.1.3-RC4 instead called `UAC_RunElevated` from
inside an install section: that starts a second complete wizard and blocks the
first one waiting for it, and because the first window was still visible the
upgrade appeared to freeze on `Installing` at 3% with a second `Orgtree Setup`
window behind it. The elevated instance inherits the Upgrade selection from the
outer one, so the user is not asked the same questions twice. If elevation is
declined or fails, Setup stops and says so; it never continues without the
rights it needs to replace files.

The ordinary advanced and fresh-install paths retain electron-builder's normal
setup and running-app behavior. Finish-page launch behavior is unchanged: when
the user leaves the launch option selected, the upgraded installation starts
once with the normal update handoff.

### Switching a per-user installation to all users

When Orgtree is already installed for the current user (`HKCU`) and the user
chooses `Advanced setup` -> `Anyone who uses this computer (all users)`,
electron-builder elevates via `UAC_RunElevated` without passing `/allusers` on
the command line; it relies on `MultiUser.InstallModePre` in the elevated inner
instance (`UAC_IsInnerInstance && UAC_IsAdmin`) to call
`setInstallModePerAllUsers`. Because `orgtreeUpgradePageShow` runs before the
install-mode page, it skips on `${UAC_IsInnerInstance}` as well as
`$OrgUpgradeSelected == "1"`, so the elevated inner instance advances straight
to the all-users directory page instead of re-showing the per-user Upgrade page.
Choosing `Advanced setup` (or advancing with `Next`) also clears the stale
`$OrgUpgradeExe` target so the Finish page launches the newly installed
`$INSTDIR\Orgtree.exe`.

In outer `preInit`, Setup records any existing `HKCU` per-user installation
(location, executable, and uninstaller path) and inherits it into the elevated
inner instance. Before `Prepare` or `Section "install"` touches any files on an
all-users install, Setup:

1. Verifies the per-user uninstaller exists (under the original user's token
   when a separate administrator account approved UAC). If missing, Setup stops
   cleanly before changing any boot tasks or files.
2. Gracefully closes the running per-user desktop and engine tree through
   `tools/installer-upgrade.ps1` (without `-BootManaged`, under the original
   user's token for alternate-admin UAC), offering `Retry` or `Cancel`. `Cancel`
   stops before `Prepare` and before any uninstaller runs, so no path reaches
   the uninstaller's stock `Stop-Process -Force`.
3. Uninstalls the per-user copy (`/S /KEEP_APP_DATA /currentuser --updated`,
   preserving `%APPDATA%\Orgtree v2` user data) and removes any leftover
   per-user Desktop and Start Menu shortcuts. Under alternate-admin UAC, where
   the elevated process's `HKCU` and user shell folders belong to the approving
   administrator rather than the invoking user, Setup runs the original user's
   uninstaller and shortcut cleanup under their token via `UAC_AsUser_Call`
   before `Section "install"` copies files, and skips electron-builder's stock
   `uninstallOldVersion HKEY_CURRENT_USER` call and elevated current-user legacy
   shortcut cleanup so any separate per-user installation owned by the approving
   administrator is left completely untouched (even when the invoking user had
   no per-user installation). On any failure or surviving per-user executable or
   registry entry (on either alternate-admin or same-user UAC), Setup rolls back
   prepared boot tasks and stops before copying any all-users files rather than
   leaving two installs behind.
4. Updates `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` in the original
   user's hive via `tools/update-peruser-run-entry.ps1`: values whose executable
   points at the old per-user `Orgtree.exe` are rewritten to the new all-users
   executable when `startAtLogin` is on (default true), or removed when
   `startAtLogin` is off; unrelated `Run` entries are never modified. The
   all-users boot tasks inherit `$BootOperatorSid` and `startAtLogin` through
   `Prepare`/`Register`/`Commit` as usual.

### Where an upgrade shutdown is recorded

An installer-requested shutdown is written down on both sides. 2.1.3-RC1 failed
with three anonymous words — `Argument types do not match` — and neither side
had recorded anything that said which step produced them, so reading that dialog
correctly took two release candidates. The cause is fixed; this is so the next
unexpected failure costs one screenshot instead.

- **The installer's side** is `%TEMP%\orgtree-installer-upgrade.log`, passed to
  the helper as `-LogPath`. It lives outside `$PLUGINSDIR`, which the installer
  deletes on exit, so it survives the run. It records the arguments it was
  given, every step it entered, how many matching processes it found, the
  control process it started, and the outcome. When the helper fails, the
  message the user sees is prefixed with the step — `[detect-running-processes]`
  and so on — and names this file.
- **The application's side** is the existing `update-log.json` beside the other
  desktop state, using the `installer-upgrade-*` stages: the request arriving,
  being deferred until the engine is ready, the shutdown beginning, the engine
  stopping, completion, and refusal. A `startup` entry records how each run
  began — directly, by startup registration, or relaunched by the updater — so
  an upgrade that closed the application can be matched to whatever started it
  again. Only the instance holding the single-instance lock writes this file; a
  control invocation that finds a running application stays silent, because both
  processes rewriting it at once would lose entries.

### Verifying the close against a real running application

`tools/test-upgrade-close-boundary.mjs` is the only test that exercises the
place where a new installer meets an already-running installed application.
Every other upgrade test reads source text or re-implements the detection rules,
and none of them can see a helper that fails at run time. This one materialises
a disposable packaged copy of `tests/fixtures/legacy-desktop` — a process double
with its own application name, userData path and single-instance identity, so it
can never join or disturb an installed Orgtree — starts it, and runs the real
`tools/installer-upgrade.ps1` against it.

It needs an Electron runtime. It resolves one from the `electron` dependency, or
from `ORGTREE_ELECTRON_EXE` when that dependency has no downloaded binary, and
prints `SKIP` when neither is available. Two facts it pins down, both measured
rather than assumed:

- Two mechanisms an installer might reach for are not graceful closes for an
  application that does not understand the control argument. `WM_CLOSE`, which
  is what `taskkill` without `/F` sends, only hides the window to the tray and
  leaves the application and its engine running. An end-session message does end
  the process, but runs none of its shutdown handlers, so window layout is not
  persisted and the managed engine is stranded holding installed files.
- The helper runs under Windows PowerShell 5.1, which the installer invokes
  directly. `New-Object` on a quoted generic type name throws there, and the
  test's positive case fails the moment that construct returns.

Run it from a path without 8.3 short components: an Electron application started
from a short path does not receive second-instance notifications from a copy
started through the long path.

## Installation and live verification boundary

The command stops after candidate production or public verification. It does
not run the installer, answer UAC, start or stop the desktop, restart the
engine, or inspect live user data. The installation owner should use
`installation-handoff.json` to carry the exact version, commit, installer hash,
and staged/public installer name into those separate actions.

The handoff's verifier command is intentionally read-only:

```powershell
& "<install-dir>\resources\engine\orgtree-engine.exe" --version
Get-FileHash -Algorithm SHA256 "<install-dir>\resources\engine\orgtree-engine.exe", "<install-dir>\resources\engine\orgtree-installer-relaunch.exe"
```

It expects the release version and the hashes recorded in `packaged-hashes.json`,
and no `<install-dir>\resources\engine\runtime` folder (the Python runtime an
older install carried). It starts neither the engine nor the app. (Until 4.6.0
this was `tools/verify-installed-runtime.py`.)

For a desktop-owned engine, the endpoint and token must come from the desktop
launch handshake. A persisted port file is not an identity proof. A successful
package or public-release check is not live runtime evidence.

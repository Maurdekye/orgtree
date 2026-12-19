# Antigravity: registered accounts and isolated file-based profiles

Docket: `antigravity-multi-account-support-via-isolated-p` (4.4.0 guard; 4.13.0 isolated `>= 1.5.30` support).

## What was measured

### CLI 1.3.5–1.5.19 (shared keyring, not isolated)

Antigravity (AGY CLI 1.3.5, sha256 `4790560754…c4`) kept its sign-in in the
Windows Credential Manager under one fixed target, `gemini:antigravity`. Two
user-approved probes (2026-10-16) and a 1.5.0 two-account login probe (2026-11-05)
confirmed that moving `USERPROFILE`/`HOME` alone still read and overwrote the
shared keyring entry.

### CLI 1.5.30 (isolated file-based profiles, 2026-12-14)

A user-approved probe on Antigravity CLI 1.5.30 (`S:/orgtree/build/integ-sol-c/agy-multiaccount-probe/`,
verdict `refresh-1530-verdict.json`) proved that `AGY_CLI_FORCE_FILE_TOKEN_STORAGE=true`
combined with an isolated profile home (`USERPROFILE`, `HOME`, `HOMEDRIVE`/`HOMEPATH`,
isolated `APPDATA`/`LOCALAPPDATA`, scrubbed `AGY_*`/`ANTIGRAVITY_*`/`JETSKI_*`/
`GEMINI_*`/`GOOGLE_*`/`VSCODE_APPDATA`/`VSCODE_PORTABLE`/`BROWSER`) and
`agy acp --login --app-data-dir antigravity-cli --gemini-dir <home>\.gemini`
stores one isolated token at `<home>\.gemini\antigravity-cli\antigravity-oauth-token`,
authenticates as a distinct Google account, refreshes in place after 65+ minutes
without touching Windows Credential Manager or default profile metadata, and
validates cleanly via `agy login --status` and `agy models`. Caveat measured on
1.5.30: the legacy `AGY_CLI_CDE_AUTH_ACTION=check` path exits 1 without resolving
the isolated file token, so Orgtree validates registered profiles with
`agy login --status` instead.

Agents that run on Antigravity must never start the real `agy` themselves for
live sign-in, status, or models probes without explicit coordinator OK: they
share the default sign-in, and a token refresh or overwrite can end their own
session.

### CLI 1.6.1 on Windows (2026-12-19)

A signed-in default CLI reported its account through `agy login --status`.
Only the Windows Credential Manager target `gemini:antigravity-unified`
was present. The old `gemini:antigravity` target and the default token file
were absent. The probe checks unified metadata first, using a distinct stamp
even when both targets have the same last-write time. A guarded named status
check validates this sign-in and identifies the default for profile isolation.
Legacy-only installs keep their silent check. Successful checks also clear
the signed-out flag used for placement, including on a usage refresh.

## What Orgtree does

- **CLI version gate (`>= 1.5.30`)**: `providers::agy_auth::MIN_AGY_MULTI_ACCOUNT_VERSION`
  (`1.5.30`) gates secondary Antigravity profile creation, profile identity
  validation, isolated sign-in terminal launch, and the Add account dialog.
  Older or unknown CLIs keep the measured one-sign-in notice, issue #381 link,
  and API-key-only flow; `POST /api/accounts` and profile checks refuse with
  `409` (`unsupported_version`). This version gate only applies to secondary profiles.
- `providers::agy_auth::Login`: `Primary` (the user's own sign-in)
  or `Profile { id, home }` for a registered Antigravity subscription row that
  is not an API key and not the default sign-in (`login_of`).
- Conditional models come from each login's own guarded `agy models`.
  Discovery includes the offers of enabled registered profiles even if the
  default login is signed out. Explicit placement and automatic account
  selection check the login that will run the seat. A changed credential
  hides the list until rechecked. The same named login can keep its list
  across a rotation or a transient error. A successful omission removes
  the offer. Lists and checked account fingerprints stay in memory.
- Every AGY process for a registered profile (ACP agent in `runtime/agy_acp.rs`,
  stream-json agent in `runtime/agy.rs`, `agy login --status`, `agy models`,
  `/usage`, and interactive sign-in terminal in `apps/desktop/main/providerlogin.ts`)
  gets `AGY_CLI_FORCE_FILE_TOKEN_STORAGE=true`, `AGY_CLI_DISABLE_AUTO_UPDATE=true`,
  `USERPROFILE`/`HOME` (plus Windows `HOMEDRIVE`/`HOMEPATH`), isolated
  `APPDATA=<home>/appdata/roaming` and `LOCALAPPDATA=<home>/appdata/local`
  (or `XDG_*` off Windows), and case-insensitively scrubbed ambient auth vars.
  ACP launches (`agy acp` and `agy acp --login`) additionally pass
  `--app-data-dir antigravity-cli --gemini-dir <home>/.gemini`.
- A profile has its own latch (`diagnostics/agy-auth-latch-<id>.json`) and
  metadata stamp (`<home>/.gemini/antigravity-cli/antigravity-oauth-token` mtime
  and size, never contents; none = signed out, no CLI runs).
- Fail closed: on `>= 1.5.30`, a profile runs only when `agy login --status`
  names one distinct account AND the default sign-in, asked right then
  (side-effect free), does not name the same one. Otherwise it is latched
  `not_isolated` and refused with a plain reason: the agent's mail waits,
  identity reads answer `409`, and usage reads `not_isolated`. A passing
  identity refresh releases the latch and wakes waiting agents bound to that
  account.
- Adopting an existing isolated folder (`POST /api/accounts` `kind: "imported"`
  with optional `copy: true`, default-checked in the dialog): accepts a profile
  home, `.gemini`, or `.gemini/antigravity-cli` folder containing a regular
  non-symlink `antigravity-oauth-token`, refuses the default OS home / `.gemini`
  (`accounts::ambient_dir("google", ...)`), optionally copies only
  `antigravity-oauth-token` (plus `cache/acp-auth-state.json` if present) into a
  fresh Orgtree managed profile folder, and validates distinctness via
  `agy login --status` before saving (cleaning up on `409` or error).
- Desktop: on Antigravity CLI `>= 1.5.30`, Add secondary Antigravity account
  offers **Sign in with Google** (creates an isolated managed profile and opens
  the isolated `agy acp --login` terminal), **Import a profile folder** (with
  **Copy credentials into Orgtree's profiles folder** checked by default), and
  **Use an API key**; secondary subscription rows offer **Sign in** and
  **Refresh**. Below `1.5.30` (or unknown version), the dialog keeps the prior
  one-sign-in limit explanation, issue #381 link, and API key only.
- Usage admission (`at_limit`), balancing, fallback capacity (`has_room`), and
  tool-triggered `refresh_permitted` read and refresh a registered profile's
  `agy:<id>` cache independently of the default `agy` cache. A missing, stale
  or unavailable profile reading stays unknown instead of borrowing the default
  account's usage. Ambient aliases and rows without a nonblank profile folder
  keep the native `agy` cache; API keys have no subscription reading.
- Account placement validates the selected profile's quota and marks without
  consulting the native account's quota. Staffing offers the tier when an
  eligible profile can serve it, with the exhausted native choice unavailable.
  Org restrictions, account switches and the profile-isolation guard still apply.

## Proofs

- Rig: `tools/rig/proofs/agy-profile-accounts.mjs` (covers `>= 1.5.30` isolated
  `login --status`, `/usage`, ACP `--app-data-dir`/`--gemini-dir`, stream-json,
  `NotIsolated` 409 latch + auto-wake on distinct identity, `import` with
  `copy: true` adoption + same-account cleanup, and `< 1.5.30` 409 gate).
- Units: `providers::agy_auth` (`agy_profile_*`, `agy_multi_account_*`,
  `agy_login_status_*`), `runtime::agy::scrubbed_env_*`,
  `runtime::agy_acp::tests::acp_cli_args_*`, `accounts::tests::ambient_dir_google_*`,
  `http::accounts::google_import_tests::*`, `usage::agy_reading_tests`,
  `domain::ops::agy_placement_tests`.
- Desktop: `tests/providerlogin.test.mjs`,
  `apps/desktop/renderer/tests/accountsregistry-create.test.tsx`, and
  `apps/desktop/renderer/tests/windows-wording.test.tsx`.

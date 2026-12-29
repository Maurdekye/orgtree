# Windows boot credential warning

## Diagnosis

Verified from current Rust and `origin/dev` 3.x source on 2026-10-07:
`tools/boot-engine-task.ps1` uses BootTrigger and S4U under the operator account
in both versions. The Python service host and Rust host preserve that logon
context. This is an inherited gap, not a conversion from an interactive task.
The old `tools/boot-task-probe.ps1` explicitly expected prior-context DPAPI
decryption to fail under S4U. PLAN section 10 A2 retained boot behavior.

Read-only task inventory found the Background Engine task running with S4U.
A read-only Win32 probe in the engine-launched tool process measured session 0,
logon type 4 (batch), and a signed-in console session 1. A narrowly filtered
Credential Manager query returned NOT_FOUND, meaning the API was reachable.
That is **not proof that saved interactive credentials can decrypt**. No secret
names, usernames or blobs were read; no gh/git auth commands were run. The
outside organization's exact failure remains reported, not independently reproduced.

## Nothing reads the vault before the first sign-in (2026-12-28)

**What happened.** After some restarts the user's saved Windows sign-ins were
gone. Measured on their PC, from the DPAPI event log and the engine log
(Windows 10.0.26300, Microsoft account):

- The boot task's S4U logon came before the user's sign-in at all 12 boots
  from 2026-11-16 to 2026-12-28, by 1 to 230 s. That alone is not what differs.
- 2026-12-28: 10 failed DPAPI reads before the sign-in, all inside the 39 ms in
  which this file's probe asked Credential Manager. Every saved entry was gone.
- 2026-12-18: 6 failed reads at a first boot, none before the sign-in at a
  second one. The user's key opened normally, and the Google sign-in was gone.

**Reproduced in a test VM** (2026-12-28, Windows 11 Enterprise Evaluation
26300.9457, local account, five made-up entries; each row counts restarts):

| What the S4U logon does | Restarts | Entries after the next sign-in |
| --- | --- | --- |
| There is none | 4 | all kept |
| Reads nothing | 3 | all kept |
| Calls `CredEnumerate` once before the first sign-in | 4 | **all gone, 4 of 4** |
| Calls it once after the sign-in | 2 | all kept, also after one more restart |
| Calls it once after a sign-out, 15 s later or 11 min later | 2 and 2 | all kept |

The filter matched none of the entries, so one question about anything costs
all of them: each entry gives one failed DPAPI read, and the entries are gone
once the user has signed in. `CredRead` of one name does the same, whether that
name exists or not (one restart each). It made no difference whether the
sign-in came seconds or a minute and a half after the question. Only the first
question of a boot shows failed reads, so test one program per boot.

**With the complete app** in the same VM (2026-12-29, silent all-users
installation, Run on boot on, the engine ready before the sign-in): 4.18.4 lost
all five entries at 2 of 2 restarts, 4.18.5 kept them at 4 of 4, with no failed
read, and its gate opened within 15 s of the sign-in.

**What other programs do before the sign-in** (same VM, no network, made-up
tokens):

| Program | Reads Credential Manager |
| --- | --- |
| `agy` 1.6.4 on an added account (`AGY_CLI_FORCE_FILE_TOKEN_STORAGE=true`, own folders), `agy models` | **yes, all entries gone** |
| the same, a turn (`--print`) | **yes, all entries gone** |
| the same, `--version` and `login --status` | no |
| `codex` 0.177.3 with a remote MCP server: `exec`, `mcp list`, `app-server` with a thread | no |

The made-up token may have sent `agy` looking for another sign-in; whether it
also looks with a valid one is not measured. Codex was not tested with a remote
server the user had signed in to before, or with a network.

**Not settled.** On 2026-12-28 Windows also sealed a new master key with
another key at the sign-in, so browsers lost their logins too. New master keys
appeared at the sign-ins of 2026-11-16 and 2026-11-27 as well, once with S4U
only a second ahead. It never happened in the VM, where data encrypted before
the restart stayed readable each time. The user's PC has a Microsoft account;
whether that matters is unknown. This gate may not prevent it.

**For all code that can run before the first sign-in:** one question to Credential
Manager is enough to lose every saved sign-in, whatever name is asked for, even
one that does not exist. Ask nothing there, and start no program that might,
before `vault_gate` says so.

**The rule** (`vault_gate.rs`, the one place that decides). It applies to an
engine in Session 0; a per-user engine, a standalone engine and other systems
are always open.

| State | Engine's own reads | `agy` on any account, `gh`, `git` |
| --- | --- | --- |
| Not signed in since the engine started | no | wait or refuse |
| Signed in: Windows says so and a helper or the app is connected, or Windows has said so for 60 s | yes | yes |
| Windows cannot say, and a helper or the app is connected | yes | yes |
| Signed out again | no | yes (the user, 2026-12-28: "Keep them running"; `HOLD_AFTER_SIGN_OUT`) |

- `credential_context::probe` never asks the vault in Session 0, not even after
  the sign-in: the warning there does not depend on the answer (`vault` is
  `not_checked`).
- `agy_auth::metadata` reads the default sign-in's metadata only while signed
  in. After a sign-out the last reading stands in. Before the first sign-in it
  is `Failure::BeforeSignIn` (`SignInUnknown` while Windows cannot say): an
  admission hold. The mail stays, nothing is called signed out, and the agent
  shows **Waiting for sign-in**. `vault_gate::tick` wakes these agents when
  the vault opens.
- `agy_auth::held` keeps every start of `agy` back until then: a turn, the
  sign-in check, `--version`, the model list and the usage reading, on
  registered accounts too, because those also read Credential Manager (above).
- An agent's `gh` refuses with `[before-sign-in]` instead of falling back to its
  own sign-in. An explicit `GH_TOKEN` still works.
- A CLI started before the sign-in gets an empty `credential.helper` after the
  user's own, which drops them for that process. Git then asks the askpass
  adapter, which answers from the bridge once the user has signed in.

**Limits.** An engine restart while the user is signed out counts as "not
signed in yet". A command that reads Credential Manager by itself (another
tool, or `gh.exe` by its full path) is not stopped. Codex is not held; the table
above says what was tested.

## The warning stage (2026-10-07)

`credential_context.rs` records only session IDs, presence of a signed-in user,
logon type, vault reachability/error code and warning text. Sensitive Win32
helpers use `#[nolog]`; no credential structures leave them. Non-Windows hosts
have no warning. Session 0, missing interactive user or network/batch/service
logons produce a warning; unavailable session/vault facts also warn.

The engine probed at startup and in `ensure_proc` (before reuse or launch).
Every 30 seconds a cheap WTS check refreshes the probe if session facts change.
Signing in cannot upgrade an existing process token, so isolation keeps the
warning active. Changes are logged, not repeatedly emitted on unchanged ticks.
Identity and desktop status expose safe warning metadata. The app displays a
persistent alert and the existing tray poll maintains a warning menu entry and
tooltip. Failed polls retain a known warning; only a successful explicit clear
removes it. This does not hold turns, restart processes, alter credentials or
change the boot task.

User 12:33Z chose warn-only. At 12:40Z the user separately requested access
through a signed-in credential bridge without an engine restart. That stage
requires its own agreed design; it is not implemented by this warning patch.
The current restart advice describes the available recovery until then.

## Verification

Measured: cargo check --offline -j 2 using the agent's E: target directory;
TypeScript typecheck; isolated Chromium rendering the actual React alert;
actual Engine.stats with synthetic responses. Both UI and desktop controls
show, retain on failure, and clear on explicit success. Read-only Win32 probe
as above. Tray menu wiring was source-inspected, not exercised in live Electron.
No live data writes, task changes, engine build/install/restart or reboot.

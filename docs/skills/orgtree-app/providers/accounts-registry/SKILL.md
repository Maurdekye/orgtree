---
name: orgtree-accounts-registry
description: Explain account activation, supported add paths, removal and the clear-capacity-mark dialog.
---
Up: [orgtree-providers](../SKILL.md)

# Account registry and dialogs

The Providers account list identifies each login/key with its account label/identity and tint, sign-in standing, Active state, bound-agent count and management controls. Native/default rows and registered rows are distinct; a native profile cannot be removed.

A provider group's header shows a **preview** tag when the provider's harness is installed and enabled but no account in it can hire yet (none signed in). A signed-in registered account counts, as it does for hiring, and so it does for Quick chat's model tokens; both read it the same way with an engine older than 4.6.0 (4.6.1).

## Active and account identity

Registered Active is app-wide `accounts/{id}/enabled`, default active for a new account. Inactive rows remain stored and inspectable but do not serve inference/fallback; an affected agent can wait at its next admission. Native Active is the subscription-inference control, whose home is [API-key fallback and subscription inference](../api-key-fallback/SKILL.md). Org allowlists are another layer.

Account refresh checks the selected row's identity. Sign-in, where supported, addresses its own managed/imported profile. An API-key account (a metered key) has no sign-in and no email: its row shows only its id, bound-agent count, Refresh and Remove, with no Sign in button, sign-in status or "email unavailable", and account pickers list it without a sign-in-required note. A bound-agent count identifies impact, not extra permission to remove the login. No OS elevation or whole-app restart is inherent in Active.

The default Codex login row offers the same native Sign in/Sign in again browser flow as a registered Codex row, using the default profile. Once it completes, provider status is refreshed. The default Google/Antigravity row offers a **Refresh** button in the same place as registered rows to run a scoped Google sign-in recheck (including one read-only `agy login --status` check if an unexpected non-prompt reply previously held the account). When both the default Google account and a secondary Google account are held, **Refresh** the default Google account first so Orgtree can verify the secondary account is separate; repeating Refresh within 30 seconds waits without marking the account signed out. See [Providers refresh](../providers-tab/SKILL.md#sign-in-and-refresh).

## Add account

The dialog supplies independent paths rather than converting a subscription into a key:

| Path | Fields and effect |
| --- | --- |
| Create managed account | Creates a separate profile, then the user signs in. No existing login is assumed. |
| Import folder | Profile-folder path typed or chosen with Browse; uses that existing provider profile. Available for supported Claude/Codex paths, not Muse. |
| Use API key | Required secret key; bills that provider's API credits. Offered independently of a working subscription. |

On **Antigravity CLI `>= 1.5.30`**, Google's Add secondary account dialog offers
**Sign in with Google** (creates an isolated file-based profile and launches an
isolated `agy acp --login` terminal without touching the default sign-in),
**Import a profile folder** (adopts an existing isolated folder containing
`.gemini/antigravity-cli/antigravity-oauth-token`; its **Copy credentials into
Orgtree's profiles folder** checkbox, a settings row that is on by default,
copies the credentials there instead of using the folder in place), and **Use an API key**. Below
`1.5.30` (or when the CLI version is unknown), Google's dialog keeps the
measured one-sign-in limit notice, upstream issue #381 link, and API key only.
In all cases, registered Google subscription rows run only when their isolated
identity check (`agy login --status`) proves a distinct login from the default
account; otherwise they fail closed (`409` `not_isolated`) rather than using
default credentials, and their usage and admission checks use their own quota
reading. See
[Antigravity accounts](../../harnesses/harness-antigravity/SKILL.md#registered-accounts-and-the-windows-sign-in-limit).
Muse manages separate config/data roots and refuses an imported-folder shortcut.
Busy submissions prevent another create/close operation; errors stay in the dialog.
Verified 2026-10-21 at `2ec8c0e`: `canvas/accountsregistry.tsx`,
`providers/agy_auth.rs`, `usage/agy_reading_tests.rs`.

Keys belong in the password control, never in an agent prompt. Adding a key is not enabling automatic paid fallback. See the separate fallback control before advising on billing behavior.

## Remove

Remove is available for registered rows even with bound agents; it is disabled for a native/default row. It is consequential: the engine reassigns bindings/queued intents/defaults or leaves an agent frozen when no eligible destination can run its model. Muse tries eligible model-entitled subscription replacements and can refuse to invent entitlement. The toast reports moved/frozen outcomes. Suggest removal only if the user intends those consequences, not to refresh a stale status.

## Clear capacity mark dialog

The account row lists active pool marks, reset, inferred/observed provenance and age. “clear…” opens an exact account/pool confirmation with a reason, companion effect and consequence text. If the stored mark changed, nothing is cleared and the dialog displays the updated state for reconsideration.

Clear adds no capacity and resumes no agent. For the exact fingerprint, companion and audit behavior see `orgtree-tool-account-mark` (orgtree-working › accounts). Use the dialog to explain the user's control; do not repeat its mechanics as a different recovery rule.

## See also

- See `orgtree-account-lanes` (orgtree-working › accounts).
- See `orgtree-tool-account-mark` (orgtree-working › accounts).

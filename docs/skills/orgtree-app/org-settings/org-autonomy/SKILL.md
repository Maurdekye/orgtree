---
name: orgtree-org-autonomy
description: Explain headless mode, usage-limit account fallback, automatic reset resume and resume now.
---

Up: [orgtree-org-settings](../SKILL.md)

# Autonomy

**Org settings > Autonomy** contains **Headless mode** and **Usage-limit
freezes** (two settings and a manual action). Every control here applies
**immediately**, independently of any footer Save. Agents explain and suggest;
the user changes them.

| Control | Storage key | Engine default | Effect |
| --- | --- | --- | --- |
| Headless — this org runs with no user present | `org:headless` | Off on desktop; On on standalone engines | Behavioral "no user present" mode (per-org only; rejected in app defaults; no API-key requirement). Auto-denies user-bound requests and updates live agent instructions. |
| Automatically switch accounts after a usage limit | `org:account_fallback_default` | Off | Org default for automatic fallback. Each agent can override on/off or inherit. Another eligible account in the same provider lane may be selected and retained. |
| Auto-resume frozen agents when the usage limit resets | `org:auto_resume` | On | Allows scheduled usage-limit resumes one minute after the reported reset. |

## Headless mode

`org:headless` is a per-org boolean switch (never inherited from app defaults
and refused by default-settings saves). On desktop engines it defaults to
**off**; on standalone engines (`orgtree-engine standalone`) it defaults to
**on** for newly created organizations (stored explicitly as `true`) and for
existing organizations whose settings omit `headless` or store `null`. An
explicit `false` override persists across restarts.

Headless mode carries **no API-key requirement**: subscription accounts,
account fallback and all eligible provider tiers work normally.

Effects while headless is on:

- **Desktop visual indicators:** the header and status bar show the `headless`
  badge and the canvas overseer eye renders grey and empty.
- **Agent instructions:** live agents are reconfigured (`reconfigure_org`) so
  their next turn receives the `rules.headless` notice (no desktop user; use
  `@net:` hub contacts/threads and the reporting chain instead of user cards or
  user mail) and omits contradictory desktop user-mail/ask/notify guidance.
- **Auto-denied user-bound calls:** top-level/user-audience `orgtree_ask`,
  `orgtree_request_credits`, `orgtree_request_scope`, `orgtree_audience`
  `action=request` `target=user`, and user-level `orgtree_present` (without
  `project`) refuse (`Forbidden`). User-bound native questions and MCP
  elicitations decline immediately instead of waiting for a timeout.
- **Still allowed:** subordinate superior-routing (`orgtree_ask`,
  `orgtree_request_scope` and native questions when the caller holds no user
  audience), `orgtree_withdraw_ask`, `orgtree_present project=<name>`,
  `orgtree_send_file`, `orgtree_work` (the docket) and agent mail to `user`
  (stored as an audit record with a warning that no user is present and no
  reply is coming).
- **Couplings and warnings:** switching headless **off -> on** forces
  `org:auto_resume` to **on** with a warning if it was off, so a usage-limit
  freeze does not park an unattended org. Switching headless **on -> off**
  warns to review accumulated user inbox mail.

## Usage-limit freezes

These defaults apply in the absence of app/org overrides. In particular,
the UI uses false when an auto-resume field is missing, but the engine default
and timer fallback are **true**. Read the loaded effective value.

Fallback still respects org account eligibility, active/provider switches,
the seat's model entitlement and capacity rules. It is not permission to
switch provider or to use a metered API key contrary to its separate fallback
setting. See `orgtree-usage-freezes` (orgtree-working › accounts) for the
selection and continuation contract.

Automatic resume requires a usable deadline. Unknown reset times are not
invented. A due usage freeze waits while auto-resume is off; the timer rechecks
that gate every 30 seconds, so turning it on does not require an app restart.
Pure connection-retry and rate-limit-retry freezes bypass this usage-limit switch. A stale timer
does not clear a newer freeze. Both settings accept booleans only.

## Resume now

When live agents are frozen, **resume N frozen agents now** lists their names
in its tooltip. It manually clears their freezes without waiting for the
reported reset and reports the resumed count. Retired agents are excluded.
When none qualifies the tab says **no agents are frozen right now**. The
action does not turn auto-resume on, guarantee provider capacity, or remove
other stop conditions such as halt; a provider may limit the next attempt again.

Suggest fallback only when the user wants eligible account changes after a
limit. Suggest auto-resume when the user wants unattended continuation at a
reported reset; off when resumption should remain a manual choice. Suggest
resume now when the user knows a freeze can be retried earlier, explaining
that a clear is not proof of recovered quota.

## See also

- `orgtree-usage-freezes` (orgtree-working › accounts).
- [orgtree-org-accounts](../org-accounts/SKILL.md).

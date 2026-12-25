---
name: orgtree-account-lanes
description: Explain which permitted account serves an agent and how placement and fallback differ.
---
Up: [orgtree-accounts](../SKILL.md)

# Account lanes and bindings

Use account lanes to identify the credentials and allowance a task spends. Account activation, org permission, the saved binding and provider usage are separate checks; a low bar does not bypass any of them.

## Identify the serving account

The current turn's usage board stars its serving lane. A native sign-in is named `<provider>/primary`; additional logins have registry IDs. Each OpenRouter key is `openrouter-N` and a local language model server is displayed as `LM server: <name>` with canonical ID `langserver:<id>`. Email/labels identify a login to a person; use canonical IDs for binding. The display rename does not change saved account IDs, provider keys or API routes.

A running turn keeps the account captured at admission. A pending account change is for the next turn. Omitted account on a hire uses compatible hiring defaults (including a compatible metered non-OpenRouter key configured as the org default) and applicable placement; it does not inherit the manager's live login. Omitted account on a retool preserves the stored binding; on a rehire it keeps a valid compatible saved binding (including a saved metered key or an account at its limit), or falls back to a compatible signed-in subscription/native login (or OpenRouter key) when the saved or native login is unavailable—returning a substitution warning when replacing a saved binding or a non-entitled signed-in native login, while an unbound signed-out/inactive/disallowed native fallback selects a replacement without a substitution warning, and never auto-picking a metered non-OpenRouter key. `primary` restores the target native provider's sign-in, not guaranteed capacity. OpenRouter keys are peers, with no privileged primary; an unbound existing seat uses the first key in list order, while automatic new placement binds a key.

For the user's account control, see `orgtree-agent-account-tab` (orgtree-app › agent-settings).

## Gate first, then balance new work

Discard disallowed org lanes, inactive providers/accounts, unusable authentication and missing model entitlement. Muse entitlement is per login and exact model/version, and conditional Antigravity and Claude tiers also depend on each login's own model list. For model/account switches (`orgtree_switch_model`, `continue_on`) and automatic fallback, applicable marks and full windows are also discarded — except that a fresh, signed-in OpenAI/Codex account at 100% on its unnamed plan window with positive or unlimited extra credits is usable (showing a `credits` row and `ok (extra credits)` on `[PROVIDER USAGE]` and in `orgtree_usage`, and counting as room unless a capacity mark applies; stale or signed-out readings keep historical credits visible without clearing `limited`). Claude extra usage is display-only on the board and in `orgtree_usage` and does not clear a 100% Claude plan window for placement, switches, or fallback. For hiring (`orgtree_hire`, `orgtree_rehire`, `orgtree_staff` and desktop hire surfaces), usage limits warn rather than block: accounts with room (including OpenAI/Codex extra credits when unlimited or balance > 0) are ranked first, and if every eligible account is at its limit, placement falls back to the soonest-resetting signed-in subscription (or a compatible limited org-default account on a new hire) with a limit warning rather than refusing. Omitted hires and rehires never auto-pick an unconfigured metered non-OpenRouter API key (only a configured org default on new hires, an existing valid saved binding on rehire, or an explicit account choice can use one). A model exhausted on one account may still be available on another.

For compatible candidates, placement reads cached windows: use each account's highest applicable usage and latest applicable reset. Accounts resetting within 24 hours come first, earliest first. The rest with observations sort by lower usage, reset time and existing order. Unread accounts follow in their existing order; if all readings are missing the original order remains. Deterministic order does not prove room on an unread account.

Balance when placing authorized new work. A standing binding or team staffing rule is not permission to move an existing seat merely because another bar is lower. Changing credentials can sacrifice cache/session continuity; use [cache continuity](../cache-continuity/SKILL.md).

## Fallback is separate

Per-agent account fallback is opt-in. A qualifying limit can try another permitted account of the same provider. Registered subscriptions come first, then native Claude/Codex sign-ins even without account-registry rows, then metered keys. The native stage only moves off a different physical login; it does not switch an agent already using that native login back to an alias. A provider's API-key fallback switch must permit paid keys. Muse additionally checks the destination's own model/version catalog; its native login can follow registered subscriptions.

Automatic subscription fallback needs fresh affirmative room and the destination's ordinary activation, org allowance, sign-in, reauthentication and applicable quota/mark checks. A native usage read has a five-second bound; unknown, stale, unavailable or timed-out observations are insufficient. Claude needs session and ordinary weekly, plus Fable's scoped weekly for Fable. Codex uses its nonempty reported ordinary unnamed plan windows; a weekly-only report can qualify without an additional five-hour row. Every applicable reported window must be below 100%, inactive and reset in the future, unless OpenAI extra credits (`unlimited` or positive `balance`) provide room. These window requirements are unchanged by adding native candidates.

Changing an org's allowed accounts is a separate next-turn eligibility gate: a disallowed binding must move to an allowed destination or wait frozen. Account removal likewise reassigns or freezes affected bindings; it is consequential, not a display-only cleanup.

## Act through the specific tool

Use [usage](../tool-usage/SKILL.md) for authorized cached evidence or a bounded refresh, [continue-on](../tool-continue-on/SKILL.md) (or an authorized frozen-seat account switch through Agent settings or `orgtree_retool`, which uses the same continuation path) for an authorized explicit move, and [account-mark](../tool-account-mark/SKILL.md) for the recorded restriction. Read their parameters and consequences before mutating anything. All of them act on agents below you; a top-level agent that may move itself to another account uses [change your own settings](../../team/change-your-own-settings/SKILL.md).

## See also

- See `orgtree-agent-account-tab` (orgtree-app › agent-settings).
- [orgtree-usage-windows](../usage-windows/SKILL.md)

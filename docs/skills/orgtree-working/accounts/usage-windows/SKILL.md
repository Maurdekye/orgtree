---
name: orgtree-usage-windows
description: Interpret the account and model windows a turn spends and preserve uncertainty in usage readings.
---
Up: [orgtree-accounts](../SKILL.md)

# Usage windows

Usage changes can wake an agent through `orgtree_watchdog kind=usage` without
polling mail or credential scripts. Exact account/window filters select the
same visible cache lanes; window kind, provider group or display label can
match. Above/below thresholds, reset, 100% crossing, stale/unreadable/recovered,
account lifecycle and detected turn usage refusals/freezes are available.
Unknown/stale never means 0%, and a 100% event is a reading rather than a
claim of exhaustion. OpenRouter spend-cap percent is supported; unreported
percent or uncapped balance cannot form a percentage threshold. See
[watchdog tool](../../watchdogs/tool-watchdog/SKILL.md).

A provider has multiple allowances; “usage” is not one interchangeable number. Read the account, window/model scope, percentage or amount, reset and observation time together. The usage board is cache-only and may point to an earlier numbered snapshot when materially unchanged. Its starred lane is the current turn's account. Some unobserved lanes are omitted; absence is not room.

## Applicable windows

| Lane | What the turn spends |
| --- | --- |
| Claude | Session and standard weekly; a matching scoped weekly applies too. Fable needs its own scoped weekly as well as standard weekly. Lower Claude tiers do not spend Fable's scoped allowance. When a Claude reading reports extra usage enabled, `[PROVIDER USAGE]` adds an `extra usage` row showing used of monthly limit (for example `$12.40 of $50.00`) and percent (any prepaid balance also shows as a `credits` row); this is display only—placement, limit/thaw rules, and a spent Claude plan window's `limited` state stay unchanged, and a reading with no extra-usage block shows nothing (unknown is never zero). |
| OpenAI/Codex | The ordinary unnamed plan windows reported for that login, usually short/session and weekly; model-named windows are not automatically the standard pool. Extra credits (`unlimited` or positive `balance`) count as room even while the 7-day bar reads 100% (100% with credits = usable). When a reading carries extra credits, `[PROVIDER USAGE]` adds a `credits` row with the balance or `unlimited` in the `amount` column, and while a fresh, signed-in OpenAI reading's extra credits cover a spent unnamed plan window, that window's state reads `ok (extra credits)` instead of `limited` (unless a stored capacity mark applies). Stale, undated/unknown, or signed-out readings keep historical credits visible with their measurement provenance (`stale` / `unknown` / `signed out`) without turning a spent window `ok (extra credits)`. With zero balance or no credits, behaviour is unchanged. |
| Antigravity | Gemini tiers spend `gemini-5h` and `gemini-weekly`; its Claude-family tiers spend `3p-5h` and `3p-weekly`. |
| Muse | Its dated session/five-hour and weekly observations. A reading made under another model is not proof for this model; model-less account-wide readings can establish room. Never assume Wonder and Wonder Full share a pool. |
| OpenRouter | The key's credit row, including cap spending and shared account balance where reported. A zero balance can exhaust a key whose cap bar is under 100%. No rolling reset time is invented. |
| Other API keys | Local metered spending; provider quota is unsupported. |
| Language model servers | No published provider quota; the configured agents-at-once cap governs local admission. |

Default placement prefers accounts with room and excludes full applicable windows for model/account switches and automatic fallback. Hires still go through with a warning whenever at least one compatible account is signed in (picking the soonest reset when all signed-in accounts are at their limit), and refuse for lack of an account only when none is signed in. A full unrelated account/model pool does not constrain this pair. Current explicit account-specific user rulings remain authoritative; do not turn a team exception into a general product rule.

## Fable pip and the unreachable end

On a Claude account with a Fable weekly limit, the weekly (all models) bar carries a pip at 50 + f/2 percent, f being the Fable weekly percent used (one full Fable allowance is taken as half the weekly limit). Past it, the rest of Fable's allowance cannot be used up before the weekly limit; its hover text names the pip's percentage. Once weekly usage is past the pip, the Fable bar's unreachable end is red, from the most Fable can still reach (f + 2 x the weekly room left, as a percentage of the Fable bar) to 100%, with a tooltip "Fable can reach at most N% this week: the weekly limit comes first". Neither shows for an unknown or stale reading, a used-up Fable, or non-Claude accounts. A usage watchdog can fire on the pip: see `fable_pip_offset` in the [watchdog tool](../../watchdogs/tool-watchdog/SKILL.md).

The weekly (all models) bar also shades the estimated Fable share of its fill, f/2 percent of the bar (no more than the fill), in a lighter tint, as the Claude console does; the rest of the fill is other models. Hovering either part gives its approximate percentage. The split shows only when both readings are known.

## Observation, freshness and capacity

A successful dated reading becomes stale at 900 seconds in the structured query. An unavailable reading, invalid observation, stale bar, missing window and unsupported quota are distinct. None is zero. A countdown reaching reset is not a fresh provider observation, and a stale restriction does not establish new capacity.

Automatic fallback needs positive room in all required windows, not just absence of a full-window refusal. Standard Claude room requires session and standard weekly, plus Fable's scoped weekly for Fable. Muse needs its required pair and applicable model evidence. OpenRouter's credit state must permit spending.

An account mark is another recorded restriction, independent of the displayed percent. Use [account-mark](../tool-account-mark/SKILL.md) for its provenance and exact pool; clearing it does not create quota.

## Muse retained readings

At landed source `4447424`, Muse last-good normalized readings survive engine restarts per account. Restoration keeps the original observation time and age, supplying no new authentication evidence. A passed-reset Muse window projects percent, active state and severity as unknown while retaining observation/reset times; the board says `reset; awaiting reading`. A reset therefore establishes neither zero usage nor new capacity. Removing the account clears its durable entry. Claude, Codex, Antigravity and OpenRouter retain their last-good readings in memory for the running engine process across failed refreshes (`Usage::retain_last_good`), while Muse persists across engine restarts in `ot.kv`. Source: `engine/rs/orgtree-engine/src/usage/muse_cache.rs:36`/`:77`, `usage.rs:627`/`:638`/`:2052`, `domain/account_removal.rs:405`.

This retention does not add an independent fresh Muse query. Cached metadata can remain dated; repeated Refresh cannot manufacture a new measurement. The card presentation belongs in `orgtree-usage-screens` (orgtree-app › providers).

## Refresh without making work

Use [usage](../tool-usage/SKILL.md) for the complete query schema, bounded pages, auth/scope gates and manual refresh statuses. Cached reads cause no provider probe. Its optional single-account refresh is rate-limited and does not run inference or switch accounts.

Automatic native-lane cadence increases with pressure: normally five minutes below 80%, two minutes from 80%, 45 seconds from 95%; existing provider idle caps and an open-window cap can shorten that. Reset catch-up may recheck every ten seconds up to four times. These schedules explain observation age, not a guarantee of fresh data or an instruction for agents to poll.

## Claude usage-service waits

Claude desktop, automatic and permitted tool readers share an ordinary 60-second attempt floor per usage key; failed attempts count, and desktop `force=true` does not bypass it. A floor hit returns the preceding result. A provider cooldown instead projects its remaining wait against the last-good reading's age. If that reading is younger than 900 seconds and the remaining wait is at most 60 seconds, the original reading returns quietly without a refresh error. At exactly 900 seconds it is stale. Longer waits, stale readings or no last-good reading return `available: false` with `usage updates paused; next retry in N s`, while still carrying any retained last-good `limits` and `observed_at` so the UI keeps the last-good bars and original age visible until the next successful read.

Retained bars keep their original observation time and cache age. A retained cooldown result supplies neither a successful authentication observation nor a new quota measurement. Completed failed probes can record unavailable status in Usage history; replaying a cooldown does not create fresh bars. Real authentication failures and other errors retain their existing handling. A normal HTTP response therefore does not establish a new provider measurement.

Claude HTTP 429 retries wait for both the provider deadline and a per-key backoff: 60 seconds, then 120 seconds at most for repeated throttles (4.5.10; 4.4.5 to 4.5.9 backed off up to 15 minutes). A longer provider Retry-After is still honored (normalized to 1 second through 6 hours). Only a genuine successful usage read resets the backoff; retained bars and refresh clicks do not. An expired provider deadline never bypasses the 60-second attempt floor. Native and registered deadlines are checked on the next existing scheduler pass after both waits expire; its nominal ten-second tick follows sequential provider work, so it is not a retry-time guarantee. A registered deadline retry updates that account without refreshing siblings or moving their periodic cadence.

Repeated Refresh cannot shorten these waits. Let automatic retries recover a throttled usage service; a 429 alone does not call for another sign-in. Engine diagnostics record the account ID, closed result status, consecutive 429 count, normalized provider wait, retry interval and next eligible attempt time, without provider bodies, sign-in paths or credentials. A probe that fails for another reason also logs one line in the engine diagnostics saying why, as a closed kind (`http` with its status, `timeout`, `connect`, `tls`, `decode` or `other`), never a body, header, token or email (`usage/claude_failure.rs`).

Same-key Claude desktop callers await one shared result, including authentication failures and other errors; unrelated keys stay independent. Tool refresh still returns explicit `in_progress` or `rate_limited` statuses instead of queuing behind the read. For the complete tool response contract use [usage](../tool-usage/SKILL.md).

## See also

- [orgtree-tool-usage](../tool-usage/SKILL.md)
- [orgtree-turn-envelope](../../runtime/turn-envelope/SKILL.md)
- See `orgtree-usage-screens` (orgtree-app › providers).

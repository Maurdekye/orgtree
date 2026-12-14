---
name: orgtree-agent-usage-tab
description: Explain the per-agent and project Usage tab charts, cost provenance, account share estimates and exports.
---
Up: [orgtree-agent-settings](../SKILL.md)

# Agent and project Usage tab

The **Usage** tab in **Agent settings** (placed directly before **Activity**: General, Model, Scope, Tools, Usage, Activity and conditional History) shows how much usage that agent drove over time. **Project settings** includes the same **Usage** tab directly after **General** (General, Usage and conditional History), summing the current descendant agents under that project (live and archived, capped at 512 members; moved agents keep their historical turns with the agent). Both live and archived agents and projects offer **Usage**; pre-hire draft settings hide it. Opening or reading **Usage** is read-only, loads lazily when selected, preserves unsaved edits in other tabs, and never starts a turn or rehires an archived seat.

## Period, display mode and filters

The sticky header mirrors [orgtree-usage-screens](../../providers/usage-screens/SKILL.md):

- **Period:** `24h`, `7d` (default), `30d` or `90d`. Changing the period keeps the previous charts dimmed until the new data arrives. The engine keeps completed turn records unpruned and displays the oldest and latest retained timestamps in the subtitle.
- **Per bucket | Cumulative:** starts on **Per bucket** activity bars so spikes and idle stretches read clearly. Switching to **Cumulative** plots running totals over the selected period and enables the **Projected ahead** slider (0 %–100 %, default 20 %, shared with Usage history) with a shaded future pane and linear burn-rate projection. A projection is a straight-line extrapolation of the selected window, not a promised quota limit.
- **Model** and **Account** filters narrow every chart to one recorded model or account lane (changing a filter re-queries the engine). In remote-organization or viewer windows, account email addresses are omitted from account labels.

## Metric cards and provenance

Four small-multiple cards reuse the Usage history layout and theme tokens:

1. **Tokens (measured):** sums recorded input, output, cache-read and cache-write tokens from completed turns. A compact selector switches the plotted series between **Total**, **Output**, **Uncached input**, **Cache read** and **Cache write** (default **Total**).
2. **Cost (USD):** shows reported or locally priced spend with a provenance badge (`CLI`, `priced`, `est.`, `local` or `mixed`). Turns with unknown cost (`cost_source = 'unknown'`, such as Muse, Antigravity Claude or unpriced ACP models) are never plotted as `$0`: when every turn in the period has unknown cost, the card renders an explicit unpriced message with no chart line; when only some turns are unpriced, a footnote reports how many turns were excluded. OpenRouter seats on OpenCode ACP are priced from OpenRouter's published model rates when available. From 4.13.0, completed prompt-cache keepalives are recorded as lightweight `keepalive` turn rows (excluded from idle-clock checks); if lifetime agent cost exceeds recorded turn history (for example from pre-4.13.0 keepalives), a footnote notes the unattributed lifetime difference.
3. **Turn time (measured):** sums active wall-clock milliseconds of ordinary turns, with summary stats for total time, turn count, average per timed turn (excluding killed or interrupted turns whose duration is null), errors, killed turns and, when present, keepalives.
4. **Account share (est.):** estimates this agent's or project's percentage of **Orgtree's own recorded usage** on each account lane and model pool, backed by an incremental 90-day hourly rollup (`ot.account_usage_hourly`). Bins align to whole hours (`1h` for 24h/7d, `3h` for 30d, `9h` for 90d). Share is cost-weighted when every turn in the pool has a known cost, and falls back to cache-discounted token weights (`1.0×input + 0.1×cache read + 1.25×cache write + 5.0×output`) when cost is unknown or mixed. When `ot.usage_history` also holds provider window readings on that lane, the card can show a rough upper-bound share of the provider window's delta, clearly caveated as assuming Orgtree-only traffic (external IDE or CLI traffic outside Orgtree cannot be separated).

## Exports and remote compatibility

The header's **CSV** and **JSONL** buttons download the displayed bucketed series and metadata for the active filter and period (leaving unknown-cost fields empty/`null` rather than `0`). While open, the tab refreshes when the agent's recorded turn totals change. Viewing a remote organization hosted by an engine older than 4.13.0 displays a clear update notice rather than failing with a raw HTTP error.

## See also

- [orgtree-agent-config](../agent-config/SKILL.md)
- [orgtree-usage-screens](../../providers/usage-screens/SKILL.md)
- `orgtree-usage-windows` (orgtree-working › accounts)

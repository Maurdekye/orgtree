---
name: orgtree-tool-list-tiers
description: Read model-tier identifiers, offered effort levels and staffing seat prices without assuming catalog listing proves launch eligibility.
---
Up: [orgtree-team](../SKILL.md)

# orgtree_list_tiers

Requires `inspection`, although this page is in the team section. All callers, including top-level agents, use the same checks. Use it before choosing the `tier` for [hire](../tool-hire/SKILL.md) or [switch model](../tool-switch-model/SKILL.md).

```json
{}
```

Optional `refresh: true` additionally requires `runtime` and requests the same provider discovery/sign-in check as App settings → Providers → Refresh, then checks the model lists of the default Antigravity login and enabled registered profiles (recent results are reused for 30 seconds). A conditional tier such as Neon can appear even if only a secondary profile offers it. A hire requires that the selected login itself lists the model. It bypasses the five-minute periodic snapshot, serializes with periodic/explicit checks, and reuses overlapping checks or results completed within two seconds. It runs no model inference, sign-in flow, account switch or usage refresh. The response shape stays `tiers` and `seat_floor`; provider/account identities are not added. Omit `refresh` (default false) for the ordinary cached read. Browser authorization remains a user action through the existing provider login flow.

The result has `tiers` and `seat_floor`. Built-in entries expose `tier`, provider label, `seat`, model, context capacity and effort levels: `efforts` (lowest first, the same list the staffing options give: the tier's latest model's levels, or for a Codex tier whose latest model is not listed by the installed CLI, the newest listed older version's levels without `persistent`) and `version_efforts` (a multi-version Codex tier's levels by version key, such as Astra's `6.3` with `persistent` and `6.2` without; an unlisted version falls back to `efforts` without `persistent` when another version of the tier is listed, while unavailable version rows with no Codex effort data are omitted rather than returned as `[]`; `null` elsewhere). Where listed (Astra 6.3, `gpt-6.3-astra`), `persistent` is the long-running effort for long, uninterrupted deep work: it runs with no silence limit and a 24-hour turn ceiling (weigh its long-turn cost against bounded turns). A Codex tier whose levels aren't known yet (no discovery data) has `efforts: null`, meaning unknown, not "no effort setting", and omits unavailable version rows from `version_efforts`. OpenRouter favorite entries expose tier/provider/seat/model and `efforts`; language model server entries additionally identify `server` and available context, with `efforts: []` (a local model has no effort setting). Seat price is concurrent credit capacity, not token pricing or cost per turn. Use returned values rather than an old hard-coded price table.

The handler reads the effective catalog (shipped defaults plus any valid startup `<data_root>/model-catalog.json` overlay), excludes built-in or overlay tiers that are effectively legacy (unconditional or conditional) and disabled built-in providers, and conditionally filters Antigravity offers; it appends OpenRouter favorite tiers and enabled language model server tiers. This is **not the full staffing-admission preview**: a listed tier is not proof the selected account offers it, is signed in/active, has usage room, belongs to the org allowlist, or has an installed runnable harness. The effort lists come from provider discovery (for Codex, the primary login when signed in, falling back to the first enabled, signed-in registered OpenAI account when primary is signed out or its probe fails); the tool returns no per-login model-version entitlement.

If a tier is absent, do not invent its identifier or change user settings yourself. If it is present, the hiring/model-change path still validates availability, org/account restrictions and credit room and can refuse. No special top-level bypass exists. Use current account/provider information and the chosen model's offered effort levels (its `efforts`, or `version_efforts` for a pinned version) when assembling a staffing call.

## See also

- [orgtree-hiring](../hiring/SKILL.md)
- [orgtree-delegating](../delegating/SKILL.md)
- [orgtree-team-shape](../team-shape/SKILL.md)
- [orgtree-credits](../credits/SKILL.md)
- [orgtree-charters](../charters/SKILL.md)
- [orgtree-scope-and-permissions](../scope-and-permissions/SKILL.md)

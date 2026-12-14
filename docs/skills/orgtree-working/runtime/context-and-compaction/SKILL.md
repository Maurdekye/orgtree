---
name: orgtree-context-and-compaction
description: Choose between provider compaction and a fresh-session handoff while respecting context and cache evidence.
---

Up: [orgtree-runtime](../SKILL.md)

# Context and compaction

Context occupancy describes the conversation carried into model requests. It can be measured, estimated, unknown, or empty after a reset; those states are not interchangeable. A stored context-window size and a large transcript file do not establish the next prompt's actual occupancy.

## Two different operations

Provider compaction summarizes within the provider session. The org's `compact_at` setting is handed to supported Claude Code/Codex launches; a running CLI retains the value it launched with. The current desk `/compact` path supports Claude-compatible sessions, Muse's session compaction, and Antigravity seats running ACP (default for Gemini seats on `agy >= 1.5.30`); unsupported lanes (including Antigravity `stream-json`) can refuse it. Setting values and defaults live in `orgtree-org-basic` (orgtree-app › org-settings).

A [cheap compact](../tool-cheap-compact/SKILL.md) replaces the conversation context with a fresh session and a runtime-built handoff on the same agent record. Its tool page owns the idle/session/authority gates, export bounds and summary contents. It is useful when recent decisions and durable files are enough to resume, but the entire old conversational context is no longer worth carrying. Prepare [breadcrumbs](../../workspace/breadcrumbs/SKILL.md) and docket progress first.

The agent menu Compact… and the desk context wheel open the same Normal compact / Cheap compact / Cancel choice. Normal support comes from the actual harness route: Claude Code, Muse, and Antigravity seats running ACP (`agy >= 1.5.30`) are supported; Codex, Antigravity `stream-json`, OpenCode and unknown routes show it disabled with a reason. Loading or failed capability reads keep normal disabled while cheap remains available if eligible. A compact request starts only when its response says started:true; started:false carries a refusal reason and must not be presented as a started compaction. Bulk subtree, **all subordinates** (descendants excluding the selected root), project and org-root Compact entries open the same separate confirmation with two counted actions, compact N agents and cheap-compact N agents, plus Cancel. There are no radios; both mode previews show count-only summaries with hover tooltips listing every covered name. Mid-turn and no-measured-context skipped lines appear beneath both Cheap and Normal, each with its hover name list. Other shared skipped reasons appear once; Normal-only reasons stay under Normal. Names, chips and expanders are absent from the body. Each zero-target action is disabled. Normal checks actual capability when the dialog opens: unsupported, no-session and unreadable seats are skipped; while checking, Normal confirmation is disabled. There is no automatic fallback to Cheap. Both types retain existing bulk eligibility and run sequentially under one overlap guard. Cheap rechecks if_idle; Normal rechecks actor admission and reports started, refused and failed requests separately, never claiming a refusal or mere admission completed compaction. Cancel performs no compaction.

## Automatic fresh starts

After a completed turn, measured context at or above the org's `compact_at`
threshold can trigger a cheap fresh-session handoff. Reported working status
or a native CLI compaction during that turn suppresses this after-turn reset.
Before the next turn, the threshold is checked again as a backstop, independently
of cache temperature and reported status. Unknown/estimated context or an
already-cleared session cannot trigger a second reset. Engine diagnostics name
each skipped size-compaction gate.

Antigravity seats also start a fresh session between turns once their measured context reaches 230k tokens, below Antigravity's own 256k summary point.

When Claude Code compacts inside a turn and reports the size after compaction
(`post_tokens`), Orgtree stores that size as a measured context size, replacing
the pre-compaction figure; a model call later in the same turn replaces it with
that call's own size (the last one wins). A cold wake then applies the usual
threshold to the real size: it cheap-compacts only if the size is still at or
above it. If no post-compaction size is reported (an older CLI, a missing or
invalid field) and no later call measures it, the pre-compaction figure stays
an estimate and a cold wake does not reset on it. Other harnesses are
unchanged.

If Claude or Codex fails because the conversation window is full, Orgtree
creates one durable recovery wake and retries in a fresh session. Previously
delivered messages are recalled with their original IDs; their inbox rows and
delivery receipts are not duplicated. Unconsumed messages remain ordinary
waiting mail. Input-length refusals are not automatically retried; a second
context-full failure is terminal. A completed turn resets this failure count.
Read the recovery wake and original mail before acting; a reset does not prove
that a command in the failed attempt completed. Language model server seats
retain their separate fresh-session recovery policy.

Antigravity errors naming `context summarization` together with `stream idle timeout` or `context deadline exceeded` also get this one fresh-session retry; plain step timeouts do not. The context window and the cold-cache policy below remain unchanged.

The known-cold policy defaults On at 25% for new orgs and fresh installations;
explicit app defaults and template choices still win. Existing orgs keep their
previous effective policy, pinned by migration 0045. It can choose a cheap
compact before a normal turn. It requires an existing eligible session,
measured nonzero context at or above the configured occupancy, and a forecast
that calls for compaction. Estimated/unknown context, an already reset context
or an unknown cache forecast does not justify a reset just because enough time
passed.

The policy merges an agent override key by key over effective org policy. Its user-facing controls and numerical defaults belong to `orgtree-org-policies-compaction` (orgtree-app › org-settings) and `orgtree-agent-fresh-start` (orgtree-app › agent-settings).

A reset clears the old session's cache receipt/occupancy evidence before a new forecast is published. Local process replacement by itself is not proof of a provider miss. A new session or changed namespace/prefix has a cache-continuity cost to consider; see [cache continuity](../../accounts/cache-continuity/SKILL.md).

## After any compaction or fresh session

Read the handoff and breadcrumbs, then recover conversations with correspondents before replying; use [inbox conversation recall](../../mail/tool-inbox/SKILL.md). Inspect the docket and actual artifacts rather than reconstructing settled decisions from memory. Earlier history can still be read, but a summary cannot establish whether an interrupted external command finished. Do not close a surviving user question merely because the fresh session does not remember asking it.

## See also

- [orgtree-tool-compact](../tool-compact/SKILL.md): Native normal compaction, capability and admission reporting.

- [orgtree-tool-cheap-compact](../tool-cheap-compact/SKILL.md)
- [orgtree-cache-continuity](../../accounts/cache-continuity/SKILL.md)
- [orgtree-breadcrumbs](../../workspace/breadcrumbs/SKILL.md)
- `orgtree-org-policies-compaction` (orgtree-app › org-settings)

---
name: orgtree-agent-model-tab
description: Explain model tiers, version pins, harness choice, effort and pending model changes.
---

Up: [orgtree-agent-settings](../SKILL.md)

# Model, version, harness and thinking effort

These are per-agent settings. Agents explain and recommend choices; they do not change settings themselves. The tab starts from the agent's current tier and configured scope, not a universal default model.

| Control | Storage | Choices and effect |
|---|---|---|
| Model | `node:tier` through a model-switch operation | Provider-grouped tiers; changing the tier changes the agent's model and seat cost. |
| Model version | `node:model_version` in scope | Shown when a tier has more than one listed version. **latest (x)** follows the tier's newest version, also after later releases; a listed version pins it and never changes. There is no other default. |
| Harness | the seat's own harness (`extra.harness_pin`, `extra.harness_pin_to`) through the `harness` operation | OpenRouter and language model server seats only: **Follow key (…)** or **Follow server (…)**, or an installed harness it can run. A change applies at its next turn, on a fresh session that starts with a summary. |
| Antigravity transport | per-seat override (`extra.antigravity_transport`) through the `antigravity_transport` operation | Antigravity seats only: **Follow app setting (…)**, **Stream JSON**, or **ACP (agy acp, CLI 1.5.30+)**. Applies at the next turn boundary while keeping the conversation (one cold prompt-cache turn); Claude-through-Antigravity tiers stay pinned to Stream JSON. |
| Thinking effort | `node:effort` in scope | Organization default or a level offered for the chosen harness/model. Empty clears the agent override. |

## Upgrade history: versions and seat prices

These past one-time changes explain why two agents on the same model can differ:

- **4.11.0 Astra 6.3.** Astra agents without a pinned version moved once to Astra 6.3 at their next turn; that first turn started a fresh prompt cache. Astra 6.3 needs Codex CLI 0.177.1 or later; with an older Codex, pin the agent to Astra 6.2 in this tab's **Model version**. Astra 6.3 adds **Persistent** after max on the effort bar (a turn of up to 24 hours).
- **4.6.3 latest-or-pinned switch.** Sol, Astra and Fable agents without a pinned version moved once to the newest version (Sol and Astra 6.2, Fable 5.2) at their next turn or rehire; that first turn started a fresh prompt cache (see `orgtree-cache-continuity`). Agents hired on 4.5.10 to 4.6.2 without choosing a version had been saved as pinned to Fable 5.2 or Sol/Astra 6.2: those automatic pins became **latest**. Pins to an older version that someone chose are kept.
- **Seat prices are kept until rehire.** A seat keeps the credit price it was hired at when the catalog price changes; it takes the new price only when it is rehired or switched to another model. Examples: Terra seats hired before 4.4.6 keep 2 credits (new ones cost 1); Fable seats hired before 4.5.13 keep 10 credits (new ones cost 8); Neon seats hired at 2 keep it (new ones cost 3).
- **Terra 5.6 pin.** Unpinned Terra agents follow GPT-6.1 Terra. Where an account does not offer it, or the Codex CLI is older than 0.159.0, pin the agent to Terra 5.6 in this tab's **Model version**.

## Model and version

Click a live agent desk's model letter to open the same provider-grouped hire
tokens without opening settings. Clicking a tier immediately switches with the
eligible default/native account when available, otherwise the first eligible
compatible managed account returned by staffing, and the latest version. The
tooltip and cross-provider confirmation name a secondary account; change an
explicit account or version in agent settings afterward. Only a cross-provider
conversation reset asks for confirmation.
Same-provider changes during a busy turn queue directly, and the toast says they
apply next turn. History-enabled changes keep their Undo toast. Escape or clicking
away before choosing a tier saves nothing. Refusals remain visible, and queued
changes appear on the next-turn model badge. A spent or unavailable default
does not hide a model with another eligible compatible account. Choosing the running tier to cancel
its pending model change does not rebind its account or clear its version pin.
Pinned and popped-out desks share this control; retired identities stay passive.
The same actions are available to authorized agents through `orgtree_switch_model`
and `orgtree_retool` (account and model-version fields); the picker adds no new
engine operation or permission.

Model groups are Claude, Codex, Antigravity, Muse, OpenRouter and Language model servers. Native tiers are ordered by seat cost; the last two groups retain registry order. Provider presence, enabled/sign-in state, legacy visibility and current offered models govern choices. An unavailable installed provider can leave a disabled choice with its reason; an absent provider's tiers can be hidden. The current tier remains visible as a truthful unchanged selection even when it is no longer offered for a new switch.

Saving an actual change goes through engine admission checks, including provider/account compatibility, model entitlement where required and capacity for a dearer seat. Muse model and version choices are checked against the seat's own login catalog; an unknown catalog cannot authorize a version pin. Antigravity Claude tiers have a fixed version and reject a nonempty version pin.

A selected version not in the chosen tier's version list is submitted as latest. Version availability is tier-specific; changing models does not make an old pin valid for the new tier.

A busy agent's model change is queued for the turn boundary; a later request can replace it. **Pending model change** shows the queued tier. **Cancel change** submits the current tier to cancel that queue, independently of the form's Save. Saving unrelated settings with the current tier does not cancel a queued switch. To apply a switch immediately, the UI advises interrupting the current turn first, then saving.

While a model change is queued, the settings model selector shows its target.
Choose the currently running model again and Save to cancel the queue. The
desk model picker does the same immediately when you click the current model.
The next-turn model badge clears when the cancellation arrives from the engine.
An untouched Save leaves pending changes alone, and cancelling does not ask to
reset the current conversation. Model and account queues can be cancelled
together in settings by explicitly choosing both current values.

Cross-provider switches start a fresh session with a handoff summary; the earlier conversation remains available through saved history in the agent's folder. Scratch files and mail remain with the agent. A language model server switch between different harnesses also requires a fresh session. Same-provider changes do not use that cross-provider session reset. Model/provider changes create a new cache namespace; do not promise a provider cache hit or uninterrupted context reuse. See `orgtree-tool-switch-model` (orgtree-working › team) for admission, costs and the underlying operation. A harness change is a separate setting; see Harness below.

## Harness

An OpenRouter seat runs on its key's harness and a language model server
seat on its server's, unless it has a harness of its own. **Harness** shows
which: **Follow key (Codex)** or **Follow server (Claude Code)** names the
harness it follows now, and a harness name means its own choice, which the
key's or server's later changes skip. The list is the key dialog's: installed
harnesses first, the others greyed out and disabled. On a server seat, a
harness the server cannot carry is disabled with its reason; a custom
server's one base path serves only its own API family (Claude Code, or Codex
and OpenCode). A saved choice no longer installed stays shown and says the
agent refuses to start until it is installed or another is chosen.

Saving a change never touches a running turn: at its next turn boundary the
agent moves to the new harness on a fresh session that starts with a summary
of its conversation (the whole conversation stays saved in its folder), as a
key's harness change does. The row says so before you save. A model change in
the same form that moves it to another lane or server holds the row: choose
its harness after saving the model change. A harness chosen at hire (the
hire dialog's Harness row, or `orgtree_hire`'s and `orgtree_staff`'s
`harness`) is the same setting. An agent's superior changes it with
`orgtree_retool`'s `harness` (`"follow"` clears it), at the same boundary; an
agent cannot change its own. Undo restores the previous choice.

## Antigravity transport

Antigravity seats follow the machine-wide App settings > Runtime **Antigravity transport** choice (`acp` default for Gemini seats on CLI 1.5.30+ passing handshake, with automatic fallback or explicit `stream-json`) unless given a per-seat override here (**Follow app setting (…)**, **ACP (agy acp, CLI 1.5.30+)**, or **Stream JSON**). Claude models served through Antigravity (`agy-sonnet`, `agy-opus`) stay pinned to Stream JSON and disable the ACP choice. Live seats switch at their next process start (never mid-turn) without resetting the conversation (expect one cold prompt-cache turn), and toggling the setting also clears a 3-failure ACP fallback latch. Undo restores the previous override; no agent tool changes this setting in v1.

## Thinking effort

The control uses the model's offered effort levels rather than offering every level for every model. Muse levels also depend on the selected or next-turn login and version. Resolution is the agent's own nonempty level, otherwise the organization's level, otherwise `high`. For a saved level the new model does not offer, launch maps to the highest offered level at or below it, otherwise the lowest offered level; the saved value itself is retained. New invalid choices are refused by validation.

Effort can affect reasoning time and usage. Suggest a lower offered level for routine work or a higher level when the task's difficulty warrants it, while respecting existing staffing choices. On Astra 6.3 (`gpt-6.3-astra`), **Persistent** (`persistent`) sits above max for long, uninterrupted deep work: it runs with no silence limit and a 24-hour turn ceiling, so weigh that long-turn cost against routine bounded turns. It is offered only where the seat's model lists it (not on Astra 6.2 or other models, and not as an organization default), and from 4.11.1 agents can set it with `orgtree_hire`, `orgtree_rehire`, `orgtree_retool` and `orgtree_staff` as well as in this tab. Do not infer a model switch is needed solely to change effort.

Hovering over the effort bar previews a level's label without changing the
setting. Clicking or dragging commits on release; the hover preview clears then
so the label returns to the chosen or inherited level.

After a saved effective effort change, a supported Claude CLI receives the new level through the control channel, whether a turn is running or the CLI is idle (an idle CLI must acknowledge it), and is kept: an effort-only change does not restart a Claude CLI. A Claude CLI that has exited or does not answer is replaced and the next turn starts with the new level. An idle Antigravity seat on **ACP** likewise applies effort (and Gemini model) changes in place via `session/set_config_option` on the same PID (`sent`), while a mid-turn Antigravity ACP effort change is sent and held by the CLI for the next turn (`next_turn`). Other harnesses report next-turn delivery; Muse takes the new level on its next turn. A `sent` result means the request reached the CLI, not proof the model applied it. An unchanged effective level sends nothing.

The full form is a structural save and can replace processes, so it does not promise the narrower behavior of an effort-only action; see [the form's save behavior](../agent-config/SKILL.md). An effort-only control change by itself does not invalidate an unchanged prompt prefix.

The desk effort control shows the inherited effective org level when no local
override is set, and the queued target when a next-turn change is pending.
Models with no offered effort levels omit the control; projects have none.

### Models on your own server, and OpenRouter, with OpenCode

These agents take only the level picked on the agent. The organization's default never applies to them, and until a level is picked the control says **Nothing sent**: the request then carries no thinking setting at all, and the server or model decides.

| Agent | Levels | What is sent |
|---|---|---|
| Model on your own server, harness OpenCode | off, minimal, low, medium, high, xhigh, max | `reasoning_effort` with that name. **Off** sends `none`; vLLM, llama.cpp and custom servers also get `chat_template_kwargs` with `enable_thinking: false` and `thinking: false`. |
| Model on your own server, harness Claude Code or Codex | none, the control is hidden | nothing |
| OpenRouter model, harness OpenCode | off, low, medium, high, xhigh, max | `reasoning: {"effort": …}`, with `none` for off; nothing for a model OpenRouter lists without reasoning |

- **Pressing the chosen level again** goes back to **Nothing sent**. Off is a choice of its own, not the same as Nothing sent.
- **Each model knows only some of these levels**, and Orgtree can't tell which: one model may know low, medium and xhigh but not high or max. The server may refuse or ignore the others. Check the model's own documentation.
- **The server refuses the level:** the turn ends with "The server refused the thinking level …" in the agent's chat. Choose another level or Nothing sent; the next message works again.
- **The server ignores the level:** Orgtree can't detect that for minimal to max. With Off, the agent's chat says once that the model still thinks. Some models can't turn thinking off, and some servers expect another field.
- **Changing to another model on your own server** clears the level, because it was picked for the earlier model. The update that brought this setting cleared levels such agents still carried once.
- **OpenRouter and Off:** some models always think, and OpenRouter may refuse Off for them. When the agent moves to another harness, Off is cleared, because it exists only with OpenCode.
- **OpenRouter:** a level picked before this update was not sent by OpenCode and now is, which can change what the agent costs.
Read a queued level as a future request, not evidence that the current model
call already changed. Verified at `2ec8c0e`: `canvas/effort.tsx`,
`canvas/effortlevels.ts`, `canvas/desk.tsx`.

## See also

- `orgtree-tool-switch-model` (orgtree-working › team).
- [orgtree-agent-account-tab](../agent-account-tab/SKILL.md).
- [orgtree-agent-fast-mode](../agent-fast-mode/SKILL.md).
- [orgtree-agent-fresh-start](../agent-fresh-start/SKILL.md).
- [orgtree-agent-config](../agent-config/SKILL.md).

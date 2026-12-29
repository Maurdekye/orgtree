# Thinking level of agents that OpenCode runs

User 2026-12-27 18:23:57Z (mc50afa1b4a2a, "Build it (Rec.)") for models on the user's own server; extended to OpenRouter
by the user on 2026-12-28. @ticket:orgtree/thinking-level-for-agents-that-use-a-model-from-t

## Rules

- **Nothing sent** is the default and not a level. Only a level picked on the agent is sent, never the organization's
  default (`providers::own_effort_only`, `providers::seat_effort`). The screens and `orgtree_state_inspect` say so.
- **Off** is the level `none`, a choice of its own.
- Own-server models offer `catalog::OWN_SERVER_EFFORTS` (`none`, `minimal`, `low`, `medium`, `high`, `xhigh`, `max`),
  sent under their own names, while OpenCode runs them, and none on Claude Code or Codex
  (`providers::own_server_efforts`). OpenRouter agents
  keep low to max and also have Off while OpenCode runs them (`providers::openrouter_efforts`). When their next turn runs
  on another harness, Off is cleared (`harnesses::clear_off_elsewhere`) and the organization's default applies there.
- A level left over from another model is never sent to an own-server model: a move there clears it
  (`clear_effort_for_own_server`), and migration 0121 cleared the ones stored before this existed. A level picked while
  such a move is queued is meant for the new model and stays (`effort_was` in `pending_switch`).
- The harness that counts is the one the next turn runs on (`harnesses::next_of`): for the check of a saved level and, as
  `next_harness` in the tree, for every control and tag. A server or key that changes its harness refreshes the agents
  that follow it (`harnesses::followers_changed`).
- A change replaces the idle process and resumes its session, so it applies at the next turn.

## How it is sent

The level goes into the model's `body` in the launch configuration (`opencode::thinking`), next to `max_tokens`.
OpenCode puts those fields into every request unchanged, its title request included.

| Goes to | Level | Fields |
| --- | --- | --- |
| Ollama, LM Studio, OpenCode Go | any | `reasoning_effort` |
| vLLM, llama.cpp, custom | minimal to max | `reasoning_effort` |
| vLLM, llama.cpp, custom | off | `reasoning_effort: "none"` and `chat_template_kwargs: {"enable_thinking": false, "thinking": false}` |
| OpenRouter | any | `reasoning: {"effort": ...}`; nothing for a model listed without reasoning |

The two switches are the names Qwen's and DeepSeek's chat templates read. What the servers accept was read by
@coordinator-opus in their sources and documentation on 2026-12-28: vLLM 0.22 and later take `none` to `max`, 0.18 only
`none`, `low`, `medium` and `high`; llama.cpp turns thinking off for `none` and hands any other value to the template;
Ollama turns it off for `none`. LM Studio and OpenCode Go weren't checked.

Each model knows only some levels. The reporter on GitHub #12 (2026-12-28) uses `minimal` to `max` with DeepSeek-V4.1-Flash
and only `low`, `medium` and `xhigh` with a Qwen 3.8 model, and `reasoning_effort: "none"` for off with both.

OpenCode's own `effort` option was not used: without a `variants` list it has no Off, and a `variants` value of the
wrong shape keeps every session from starting (`CatalogNotReady`).

## When it doesn't work

- **Refused.** OpenCode answers the prompt with JSON-RPC -32603 and `data.errorName: "provider.invalid-request"`. The
  provider's text can contain keys, so it stays out of the agent's chat (`acp::format_rpc_error`). When it names
  reasoning, thinking or effort, the error has a type of its own (`acp::ThinkingRefused`) and, if a level was sent, the
  turn ends with `opencode::refused_text`.
- **Ignored.** Not detectable, except for Off: when thinking text still arrives, the agent's chat gets
  `opencode::OFF_IGNORED` once. `extra.thinking_off_noted` remembers it until a turn runs with another level,
  and the database is asked at most once a turn.
- Both messages need a level that was really sent (`OpenCodeProc::thinking_sent`): an OpenRouter model without reasoning
  gets none.

## Evidence

Measured on 2026-12-28 and 2026-12-29 with the real OpenCode 2.0.28 and 2.6.6 against a loopback server that records each request:
`tools/rig/proofs/opencode-thinking.mjs` (own server, through the real engine). OpenRouter's field was measured the same
way with OpenCode alone; no request went to OpenRouter.

With the real OpenRouter (2026-12-29, allowed by the user; OpenCode 2.6.6 started directly with the engine's settings, one
short question to `deepseek/deepseek-v4.1-flash-1214`): nothing sent 20 thinking tokens, `none` 0, `high` 12, `medium` 11,
all accepted. That shows that Off works there, not that a higher level makes the model think more.
`tools/rig/proofs/openrouter-off.mjs` covers Off for OpenRouter agents through the engine, with a stand-in OpenCode.

---
name: orgtree-harness-opencode
description: Explain OpenCode ACP reporting, tool-boundary mail with next-turn fallback, isolated custom-provider sessions and permission gotchas.
---
Up: [orgtree-harnesses](../SKILL.md)

# OpenCode over ACP

OpenCode is an optional installed harness for [OpenRouter](../route-openrouter/SKILL.md) and [local-server](../route-local-server/SKILL.md) seats. Discovery negotiates OpenCode 2.x/ACP1 and session-load support; a matching filename alone is insufficient. On non-Windows systems, when the first `opencode` on `PATH` is `<prefix>/bin/opencode` and `<prefix>/share/opencode/opencode-cli` exists as a file (the layout of OpenCode's Linux `.deb` desktop package, where `<prefix>/bin/opencode` is the desktop app), Orgtree uses `<prefix>/share/opencode/opencode-cli` instead without starting the desktop app; an earlier command-line `opencode` on `PATH` still wins. It uses the selected provider, not the user's OpenCode login.

## How it runs

An isolated OpenCode ACP process speaks JSON-RPC. Orgtree initializes, loads an existing session or opens a new one, selects the model, then issues one `session/prompt` per turn. Ordered session updates arrive before the final prompt result. Session-load replay is suppressed; a failed load is explicit rather than silently opening a replacement conversation. Persistent isolated lane state holds resume history; temporary launch config is removed on teardown.

On **OpenCode 2.0.28**, an Orgtree-owned plugin delivers mail after native tool calls using `session.prompt(delivery:"steer", resume:false)`. This is a plugin bridge, not a second ACP prompt while busy. DND holds ordinary mail; urgent mail passes the gate. No further tool boundary, another OpenCode version or an unavailable hook means ordinary next-turn delivery. It does not automatically interrupt or poll. [Owned bridge][O-MAIL].

Stable message/session IDs deduplicate confirmed admission. An acknowledgement commits mail and its transcript together. Cancellation reconciles against the stopped process's isolated native history; uncertain admission after a crash returns once at the next turn, marked **"may already have been delivered mid-turn"**. This bounded recovery can repeat already-admitted input and never promises unconditional exactly-once delivery. [Recovery and offline evidence][O-MAIL-DOC].

Manual interrupt sends `session/cancel`; ordinary close cancels an active prompt, drops the connection/stdin and waits five seconds before recorded forced termination if necessary. Cancellation is not an acknowledgement that queued mail entered the old prompt.

## Information and timing

`agent_message_chunk` and `agent_thought_chunk` stream text/thought content when supplied; `agent_thought_chunk` deltas accumulate in the live thinking preview and commit as one collated thought row when the thought block ends. `tool_call`/`tool_call_update` carry ID, raw input/output, locations, status and content; the engine merges updates and observes the chip's start and end. It routes tool chips through the shared item renderer. No partial argument-writing telemetry is provided, so writing time is unknown, not zero.

The prompt result's input/output/cached-read/cached-write counts are per prompt. `usage_update` gives context used/window independently. A custom provider's zero `cost.amount` is not a price receipt; cost stays unknown. Generic ACP error codes do not establish a typed subscription quota/reset freeze. OpenRouter key standing or the local server's concurrency state is separate from ACP token telemetry; native subscription windows are n/a for this adapter.

There are bounded transcript previews and at most 512 distinct tool items per turn; these are Orgtree display/admission bounds, not the provider's context or native instruction limit. Text-only prompt blocks include attachment path references; native ACP image blocks are not sent by this integration.

Live shell previews can consume in-progress content snapshots when the CLI
emits them. The checked OpenCode 2.0.28 emitter does not emit shell progress
output, so protocol support alone does not promise a live tail. See
[live shell preview](../../desk/desk-chat/SKILL.md#live-shell-preview) for its
32 KiB tail, eight-tool retention, omission marker and transient lifetime.

## Caching

Custom-provider cache lifetime is unknown and the forecast marks the capability unsupported. Reported cached tokens do not create a verified TTL. The configured identity/tools/scope/model/account startup fingerprint can still detect incompatibility. Provider/account/model/session changes and prefix rewrites can cost continuity; dynamic envelope facts and appended turns do not themselves rewrite old prefix content. Effort-only saved controls are not proof this custom route negotiated reasoning settings.

See `orgtree-cache-continuity` (orgtree-working › accounts) for the shared rule: a live process, resumed session or compatible local fingerprint never guarantees a provider hit.

## Compaction

The checked adapter neither sends a native auto-compaction threshold nor exposes a dedicated compaction operation/event to Orgtree. The exact OpenCode native automatic policy and what a native summary retains are unknown here. Native `/compact` through the current Orgtree command path is unsupported; its generic refusal is not proof compaction is impossible inside every OpenCode version.

Use the separate cheap-compact fresh-session/handoff workflow when authorized and appropriate. Durable files/Orgtree history survive; the old full prompt does not become the new context. See `orgtree-context-and-compaction` (orgtree-working › runtime).

## Instructions and skills

The private config supplies the Orgtree identity as the primary agent's `system` text. At `de6d356`, its `skills` list contains Orgtree's immutable shared skills root, with an allow rule for each exact discovered skill ID. Explicit `instructions` remain empty. Only the bundled mail plugin is enabled on its verified version; all third-party plugins remain disabled. Project OpenCode config is disabled, and private homes/config/cache/state prevent inheriting the user's OpenCode login or project mutation settings. The native loader contract was checked against OpenCode 2.0.28; every older version's behavior is unknown. Source: `runtime/opencode.rs:255`, `runtime/actor.rs:2827` at `de6d356`.

At `7f5f27f`, personal globals from all harnesses are supplied read-only in Orgtree's identity despite the isolated native config. `Inputs::None` now describes only the absent native manifest; the enclosing shared startup snapshot still captures personal-global text and its fingerprint together. Edits reach the next permitted startup boundary and can change prefix/cache continuity. Source: `runtime/actor.rs:1939`, `runtime/startup.rs:58`/`:81`.

Native global/project instruction precedence and a general instruction byte/token cap are unknown for this isolated base unless separately evidenced. Common discovery and loading limits live in [skills and instructions](../../providers/skills-and-instructions/SKILL.md). Granted MCP servers enter private config as direct tools with `codemode:false`.

## Tools, permissions and sandbox

Direct native read/write paths are canonicalized against grants, including nearest existing ancestors and all reported locations/raw/diff paths. Missing or unknown paths fail closed; read-only grants authorize no writes. Shell follows the terminal capability, and external MCP follows exact granted server namespaces; arbitrary MCP arguments are not interpreted as native filesystem paths.

Code Mode `execute` is refused in default/acceptEdits because nested tools/fetch are not individually exposed for approval. Bypass permits them unrestrictedly. Approvals choose only once-only allow/reject, never an always-allow rule. This is callback scope enforcement, not an OS sandbox, and no additional Windows Session 0 containment is claimed.

## Models and effort

The custom model comes from the selected OpenRouter/local route with explicit context/output limits and text/tool capabilities. Its actual server must support that protocol/model. The thinking level picked on the agent goes into the model's request body, and without one nothing is sent; see [the Model tab](../../agent-settings/agent-model-tab/SKILL.md#models-on-your-own-server-and-openrouter-with-opencode). A sent level is not evidence reasoning was applied. Exact server-native model/effort internals are unknown here.

## Gotchas and workarounds

- **OpenCode is slow to answer:** right after the PC starts or after an OpenCode update, OpenCode can take longer than the start check waits. It still counts as installed. Its agents show **Waiting for OpenCode** and keep their mail; Orgtree checks again by itself and starts them as soon as it answers. An OpenCode that was found but can't be used shows as **not working** with the reason, not as "not installed".

Source paths below use `engine/rs/orgtree-engine/src` at `72ea305`, unless a different source/date is named.

- **Imported skills have a launch boundary and version contract:** at `de6d356`, private config supplies snapshot roots and exact skill-ID allow rules, replacing the old empty-root behavior. Refresh does not reload the current turn; use the next permitted launch boundary, or explicitly read an authorized file when needed. The checked loader is OpenCode 2.0.28; model selection of a skill and compatibility with every older version are not established. Native default/project discovery is not proved disabled. See [skills and instructions](../../providers/skills-and-instructions/SKILL.md). Source: `runtime/opencode.rs:255`, `runtime/actor.rs:2827`, `docs/rust-engine/shared-skills.md` at `de6d356`.
- **Delivery needs a boundary:** the 2.0.28 hook runs after a tool completes or fails. A long model response or tool can delay mail, including urgent mail; another version falls back to the next turn. Confirmed delivery means provider admission, not obedience. Do not assume a cancelled command's side effects rolled back. [Owned bridge][O-MAIL].
- **Tools may appear late:** startup waits up to five seconds for bridge initialize/tools-list and then 250 ms to settle. This observes the handshake, not the model's catalog. A timeout continues with an explicit tools-may-appear-late note. Source: `runtime/opencode.rs:81`, `runtime/opencode.rs:127`.
- **Code Mode is not direct tool approval:** do not bypass a denial by wrapping it in `execute`; bypass mode intentionally changes the policy and is not a folder-scope workaround. Source: `runtime/acp_scope.rs:35`, `runtime/opencode.rs:251`.
- **Unknown price/TTL:** consult the provider key's standing rather than treating custom-provider zero cost or cached-token counts as a billing/cache guarantee. Source: `runtime/acp.rs:282`, `runtime/actor.rs:6800`.

## See also

- [orgtree-openrouter](../../providers/openrouter/SKILL.md)
- [orgtree-language-servers](../../providers/language-servers/SKILL.md)
- [OpenCode Go subscription setup](../../providers/language-servers/SKILL.md#registering-an-opencode-go-subscription-current-method)
- [orgtree-harness-comparison](../harness-comparison/SKILL.md)
- [orgtree-skills-and-instructions](../../providers/skills-and-instructions/SKILL.md)
- [orgtree-mcp-servers](../../providers/mcp-servers/SKILL.md)

[O-MAIL]: https://github.com/Maurdekye/orgtree/blob/181cb4914c5a2373fafc4ca1defe80c0919fbdfa/engine/rs/orgtree-engine/src/runtime/opencode_mail.rs#L1
[O-MAIL-DOC]: https://github.com/Maurdekye/orgtree/blob/rust-engine/docs/rust-engine/opencode-mail.md

## Disabled by Orgtree opt-in

tools.orgtree_disabled currently restores no OpenCode/ACP tools. Built-in build/plan agents, unknown-tool refusals and Code Mode security policy remain unaffected. See orgtree-app > agent-settings > agent-tools-tab and orgtree-app > desk > ask-cards for defaults, coverage and routing.

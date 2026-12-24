# Agent typing in Hubchat

Docket: `show-agent-typing-in-hubchat-using-ordered-messa`. While an agent
writes mail to a Hubchat user (an `@net:` address), the user's Hubchat shows
"<org> is typing…" in that chat. It starts as soon as the call's recipients
are known and stops about a second after the call is written: the engine
sends heartbeats while it is written, and the indicator lasts while they
come.

## The message tools take metadata first, then body

`orgtree_message` and `orgtree_send_notice` take two arguments:

```json
{ "metadata": { "to": "@net:alice.k3x9", "kind": "message", "notice": false },
  "body": "The nightly build passed." }
```

- `metadata` holds every argument the tools had before, unchanged: `to`,
  `kind`, `notice`, `attachments`, `urgent`, `urgent_reason`, `reply_to`,
  `options`, `multiple`. `orgtree_send_notice` holds only `to`.
- `metadata` is listed first in `properties` and `required`, and the tool and
  argument descriptions say to write it first. The engine's `serde_json` keeps
  insertion order (`preserve_order`), so the schema reaches the model in that
  order.
- The handler (`tools::mailtools::flat_args`) reads the split shape in any key
  order and still accepts the flat shape, for older transcripts and any
  harness that keeps it. It refuses, saying what is wrong: `metadata` that is
  not an object, a metadata field beside it instead of inside, `body` inside
  it, and an unknown field inside it.
- Transcript references (`runtime::convo::tool_refs`) read `to` from either
  shape.
- **Antigravity seats keep the flat cards** (coordinator 2026-10-13 21:36Z):
  the nested shape could not be checked on that CLI without the live Google
  sign-in (see the table below). `tools::defs::MailShape` picks the shape:
  `bridge::serve` and `bridge::serve_observed` take it. Antigravity's launch
  passes `Flat`; Muse's and opencode's (ACP, `serve_observed`) pass `Split`;
  Claude Code and Codex get the split cards. The flat cards are byte
  for byte those of before the split (a unit test pins them). Switch
  Antigravity to `Split` once a no-spend check passes there, and update the
  table.

**Cache cost.** The change alters the tool prefix of every agent except
Antigravity seats, so each such agent's first turn after the update is a cold
one. No other tool definition changed.

## Why the order works (measured 2026-10-13)

- **The model keeps the order.** In 116 real calls through the installed
  Claude Code (opus-5-5 at low and high effort, sonnet-5-5, haiku-5-5; with
  and without the order wording; 12 scenarios covering every metadata field),
  metadata came first every time. That bounds the inversion rate below 2.6%
  (95% confidence). It is not proven to be zero.
- **The API buffers per top-level argument.** By default the Claude API sends
  each top-level tool argument as one burst once it is complete. So
  `metadata` arrives as soon as the model has written it: a median 0.45 s
  into long calls, and a median 5 s before the body. In the earlier
  single-argument shape `{"message": [metadata, body]}`, the metadata only
  arrived together with the body.
- **No streaming switch.** Claude Code's `CLAUDE_CODE_ENABLE_FINE_GRAINED_TOOL_STREAMING`
  is not set: the split shape doesn't need it, and the switch isn't publicly
  documented. The engine strips inherited `CLAUDE_CODE_*` variables anyway.
- **Claude Code passes the schema through unchanged and validates nothing.**
  Malformed calls reach the engine, which validates them as above.

Evidence: hubchat-opus's rig, `D:\orgtree-work\rig\hubchat-opus\typing\`
(`runs\results.md` for the fake model, `runs-real\results-real.md` for the
real model).

## How the engine shows it (`net::typing`)

1. **Probe.** `runtime::actor` (`on_stream_event`) watches the arguments of an
   `mcp__orgtree__orgtree_message` or `..._send_notice` call as they stream
   in, at most 64 KB. Once `metadata` is whole as the first argument
   (`net::typing::leading_metadata`), it calls `net::typing::begin`. If
   something else comes first, there is no indicator for that call, and the
   send is unaffected.
2. **The send's own checks, changing nothing.**
   - `tools::typing_peers`: the metadata would pass the handler's checks, and
     it names `@net:` peers.
   - `orginbox::may_send_extern`: the org mailbox is enabled, and the agent
     holds its audience or is a live top-level agent. This is a read-only
     twin of `ensure_holders`, which grants.
   - Safe start is not on.
   - The peer is in a cached hub roster. Typing never fetches one.
   - The hubs are those the send would take now (`threads::hubs_now`), and the org is
     registered there.
3. **Heartbeats** (user 2026-10-13 22:34Z). `POST /api/typing {"to":
   [peers]}` with the org's credentials, every 500 ms while the call is
   being written. There is no start and no stop on the wire: the heartbeats
   simply stop, and the recipient's Hubchat drops the indicator a second
   after the last one it got, so a crashed engine or a lost connection can't
   leave it standing. One call heartbeats for 120 s at most.
4. **They stop** on whichever comes first:
   - the call's content block ends: the model has written it (whether or
     not it then becomes a call);
   - the MCP call with that id returns, sent or refused (`tools::call`);
   - the agent's turn ends or its CLI exits;
   - the cap.
   A stop that arrives before the checks finished keeps the heartbeats from
   starting (a tombstone kept for 10 minutes). Stopping at the block's end
   means no heartbeat follows the message: the indicator's last second
   covers the tool's execution, and the message's arrival ends it at once.
5. **Hubs without the feature.** A hub that answers 404 is not asked again
   for 10 minutes.

Only addresses leave the engine, never content: the body is `{"to": [...]}`
and the hub refuses any other field. The per-heartbeat helper is `#[nolog]`
(hot); the call's `run` is logged once. There is no push and no
notification. Codex, Muse, Antigravity and language model server lanes get the
same tool shape and validation, but no indicator: only the Claude stream is
probed.

Hubchat users send heartbeats too while they write (user 2026-10-13
22:33Z), including to an org's address. The engine's polls never ask for
them, so it ignores them.

## Every harness takes the nested shape (measured 2026-10-14, no spend)

Each installed CLI ran against a local fake model with the engine's two
message tools in both shapes. The fake made each call the way a model would,
so these runs show the schema the CLI sent, the arguments the tool handler
received, and whether the result went back.

| Harness | Schema the model sees | Arguments at the handler |
|---|---|---|
| Claude Code 2.1.292 | byte-identical, key order kept | identical |
| Codex 0.160.0 (`dynamicTools`) | Codex re-encodes every dynamic tool: properties sorted alphabetically (so `body` before `metadata`), `maxItems` dropped, `strict: false`; the nested object, `required`, `anyOf`, `enum`, `minItems` and descriptions kept. The flat shape gets the same treatment today. | identical |
| Muse Code 1.4.6 (session MCP) | byte-identical, inside a Responses `namespace` tool `mcp__orgtree` | identical |
| opencode 2.0.28 (the CLI on its own, before its ACP lane landed; that lane serves the split cards) | Code Mode: MCP tools are called from JavaScript via `execute`, listed in a TypeScript catalog that renders `metadata` as a nested object type with every field, union and optional mark | identical |
| Antigravity `agy` 1.3.3 | inconclusive. Its LLM gateway needs a Google sign-in and an eligibility check before any model call, so with a scratch home it never reaches one. One authorized run on the user's sign-in (2026-10-13 21:48Z, inference only to the local fake) reached the fake in Gemini format, but the gateway model was sent **no tools at all** and no MCP server was started. Antigravity offers MCP tools through its own `call_mcp_tool`, not as functions. **So its seats get the flat cards** (coordinator 2026-10-13 21:36Z: flat when the check fails or is inconclusive) | — |

Antigravity has no measured evidence for the nested shape. Today's tool cards
already contain the structure: `scope_props` gives `orgtree_hire`,
`orgtree_staff`, `orgtree_rehire` and `orgtree_retool` an object-typed `tools`
property, and `orgtree_ask` and `orgtree_request_scope` take arrays of objects.
But the one Antigravity seat with real turns had the `team` and `user` groups
off, so no real Antigravity turn is known to have carried an object property
with nested properties. Only `anyOf`, `enum`, arrays and plain
`{"type": "object"}` items are known to have passed. A conclusive check needs
a gateway model that Antigravity treats as able to call tools; how to declare
one was not found.
Evidence: `D:\orgtree-work\rig\hubchat-opus\typing\harness\results.md`.

## The other two parts

- **Mail hub** (`orgtree-mailhub`, feature `typing`): `POST /api/typing`
  is one heartbeat, kept in memory for 2 s at most, never mail, at most one
  per 300 ms counted per sender and recipient. A sync that sends `"typing"`
  (then its `typing_seq`) is told each fresh heartbeat once. A device in use
  is woken for each; when that is all that changed, the hub answers from
  memory (`typing_only`). See the hub's `docs/v2-additions.md`.
- **Hubchat:** the core asks hubs with the feature and emits one
  `Event::Typing` per heartbeat. The chat shows "<name> is typing…" under
  the newest message, and the chat list's preview reads "typing…", while
  the last heartbeat came under a second ago by its own clock; the message
  ends it at once. Never a notification. Its users' own heartbeats: its
  `docs/typing.md`.

## Writing to the user (4.7.0)

The same watched call also tells the user's chats. When the `metadata` of an
`orgtree_message` or `orgtree_send_notice` call names the user (alone or in a
list; `@net:` and `@org:` addresses and agents do not count; notices count),
the agent's runtime view carries `writing_to_user: true` until the call's
block ends, the agent's turn or process ends, or 120 seconds have passed
(`net::typing::ToUser`, held by the actor). It reaches the desktop as one
field of the agent's tree node, published like any other change of the
runtime view. Nothing is stored and no route was added: a new actor starts
without it, so a killed process or an engine restart leaves none, and the idle
view says `false`. Only Claude Code streams its tool calls, so no other
harness ever sets it.

The desktop shows it in the user's chats only (`dm/model.ts` `dmWriting`):
"typing…" in the agent's row and three dots under the last message of its
open chat, for at most 120 seconds without news. Tests: `net::typing` unit
tests (the stale case too: a process killed while the call is written),
`domain::tree::idle_runtime_tests`; rig proof
`tools/rig/proofs/agent-typing-user.mjs`.

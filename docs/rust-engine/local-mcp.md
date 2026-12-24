# Other programs on this computer (local MCP)

Order: USER 2026-12-24 m492d68e6aef6, "yes, put that in the next release": a switch in the desktop app that lets
a program on the same PC, such as Claude Code, control Orgtree with a key, reachable only from that PC. Before,
only a standalone engine served the user MCP endpoint and a desktop answered 404.
[decided: user 2026-12-24; verified: `local_mcp.rs`, `tools/usermcp.rs`]

## What it is

- `http://127.0.0.1:7432/orgtree/mcp`: stateless Streamable HTTP MCP, one POST per JSON-RPC message (or batch),
  answered by `http::usermcp::exchange`, which a standalone engine's `/api/mcp` uses too. GET answers 405.
- A listener of its own, bound to 127.0.0.1 only and only while the switch is on. It serves that one route and no
  other part of the API. 7430 is the standalone engine's port, 7431 the remote door's, 7370 the mail hub's.
- The tools are the engine-wide set of `tools::usermcp`: a tool that works in an organization takes its slug as
  `org`. `orgtree_client_tokens` is left out and refused, so the key makes no key, and no tool reaches this switch
  or remote access.
- What a program does is recorded as the user's, `via` "Another program on this computer" (`caller::Origin`,
  id `local-mcp`).

## The switch, the port and the key

`<data>/local-mcp.json` (version 1): `on`, `port` and the key's SHA-256 hash with its date. A file that cannot be
read is moved aside and the switch is off. The user's routes, for this desktop's own app alone (never relayed,
refused at the remote door, 404 on a standalone engine):

| Route | |
| --- | --- |
| `GET /api/local-mcp` | `on`, `port`, `default_port`, `url`, `state` (`off`, `starting`, `on`, `blocked`), `reason`, `key` (`created_at`, `last_used_at` since the engine started). Also the app value `local_mcp`. |
| `PUT /api/local-mcp {on?, port?}` | The first time it goes on it makes the key: `made` has `key` and `command`, in this answer and nowhere else. |
| `POST /api/local-mcp/key` | A new key. The old one's connections end at once. |

Turning it off, changing the port and a new key close every connection that used the key, under the lock that
admits a key. A port that is taken leaves the switch on and the state `blocked`; it is tried again every 15 seconds.

## What a request must be

In order, before a body is read (`local_mcp::guard`); each refusal is a 403:

1. no `Origin` header at all, and a `Host` of `127.0.0.1` or `localhost`: a web page always fails one of the two,
   also when its own name was pointed at 127.0.0.1;
2. the key as `Authorization: Bearer`;
3. on Windows, not from a process that this engine or its sign-in helper started (`caller_process.rs`: the owner of
   the connection, then its parents). A parent counts only when it is not younger than its child, because Windows
   gives the pid of an ended process out again; a time that cannot be read ends the chain.

Bodies and the key never reach a log; the wire lines say `[body omitted]`.

## Never an agent's

The `claude mcp add` line writes to the user's `~/.claude.json`, which agents on the default Claude account share.
An agent with this server would be the user. Three things keep it out:

- **The import** (`providers::mcp::for_agents`). Orgtree offers agents the user's MCP servers by name or `*`. A
  definition is left out when `leads_here`: it holds an address with the path `/orgtree/mcp`, or this engine's own loopback address
  and port with a user endpoint path, or any key of this engine (client tokens and the startup token of a
  standalone engine, too), whatever its name, port or tunnel. Another Orgtree engine's endpoint stays offered: an
  agent may be meant to manage it. A server named `orgtree` was never imported.
- **Claude Code itself.** Every agent's CLI starts with `--strict-mcp-config`, so it reads none of the user's own
  servers. OpenCode runs in a home of its own. Codex, Antigravity and Muse can read the user's own configuration;
  the third thing covers them.
- **The caller's process** (Windows), above.

This is against accidents. When a process between an agent's CLI and the caller has ended, the chain breaks and the
caller passes; the check is made that way round because refusing the user's own program would be worse. An agent that may run commands has the user's rights and can read the key where Claude
Code keeps it.

## Tests

`cargo test local_mcp`, `usermcp`, `mcp_import`, `every_agents_claude`; `node apps/desktop/renderer/tests/run.mjs localmcp`;
`node tools/rig/rig.mjs run tools/rig/proofs/local-mcp.mjs --claude <claude.exe>` (the real Claude Code against a fake
model: the shown line, list, create, hire, message, and a start as an agent without the connection).

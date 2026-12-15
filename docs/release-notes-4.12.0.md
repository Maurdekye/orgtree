# Orgtree 4.12.0

## Hub connections and question cards

- **Host or join a secure hub.** Manage access tokens and invites for a hosted hub, or enter a token when connecting to another hub. Pending mail waits for valid access and resumes after you update the token. **Connect your phone** can use a short-lived invite when the hub requires access.
- **Answer Hubchat question cards.** Agents can pick one or more options using the new `answers` field in `orgtree_message`. Hubchat counts those picks on the card and displays the note text separately. Orgtree preserves incoming questions as questions.

## Compatibility

- **`kind=request` is retired.** Use `kind=message` or, when an answer is expected, `kind=question`. This also applies to `kickoff_kind`. A request-kind send from Orgtree 4.11 or earlier returns a delivery error when it reaches an upgraded hub. Tool definitions and instructions changed, so the first turn after upgrading may need to rebuild its prompt cache.

## Other fixes

- Switching a live agent from a usage-limited account to an eligible account uses the same continuation flow as **Continue on**. The settings describe the freeze release and prompt-cache cost.
- Agent guidance explains Astra 6.3's **Persistent** effort, and state inspection resolves the effort against the seat's pinned model version.
- Antigravity uses the updated rights hooks for CLI 1.5.30, including default-deny handling when editing is off.
- Linux standalone containers reap orphaned processes without taking another component's child processes.
- Verbose diagnostics no longer copy agents' thinking, assistant text or tool output through the conversation clipping helper. Verbose logging still records method arguments by design, so it can contain agent text; keep it off unless you are debugging.

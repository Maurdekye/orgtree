---
name: orgtree-tool-react
description: "Add or remove a Unicode emoji reaction on a mail message; covers limits, wake policy, passive digests and refusals."
---

Up: [orgtree-mail](../SKILL.md)

# orgtree_react

Add or remove a single Unicode emoji reaction on a mail message you sent or received (or an org mailbox message you have access to). Use `orgtree_react` for lightweight acknowledgements (`👀` starting, `👍` noted, `✅` done) instead of sending a one-line reply mail. Questions, decisions, results and project queue-job ACKs still need a real [orgtree_message](../tool-message/SKILL.md) reply: reacting to a project queue job **never** acknowledges, completes or advances the job.

Requires `messaging`. The card is loaded on demand, like `orgtree_thread`.

## Parameters

| Parameter | Type | Required | Meaning |
|---|---|---|---|
| `message_id` | string (1–200 chars) | Yes | ID of a mail message you sent or received (`m…`), or an org mailbox message ID (`oi…`) if you hold the org mailbox or a thread link covering that message. |
| `emoji` | string (1–64 UTF-8 bytes) | Yes | One valid Unicode emoji (up to 32 Unicode scalar values). Standard emoji presentation (`FE0F`) is canonicalized automatically; plain text, digits, whitespace, multiple emojis and custom shortcodes (`:thumbsup:`) are refused. |
| `remove` | boolean | No | `false` (default) adds your reaction; `true` removes your existing reaction. Both operations are idempotent (`changed: false` when already in the requested state). |
| `feed` | string | No | For a post in a mail hub feed: the feed, `@feed:<hub>/<slug>` with the hub's short name; `message_id` is then the post's id. Needs both reading and posting rights there ([orgtree_feed](../tool-feed/SKILL.md)). A reaction in a feed notifies and wakes nobody. |

## Limits and canonicalization

- Each actor may hold up to **10 distinct emojis** on one message, and one message may hold up to **20 distinct emojis** across all actors.
- Duplicate adds return `changed: false` without waking anyone or failing; removing a reaction you do not hold returns `changed: false`.
- Every actor may add multiple distinct emojis to the same message; removing removes only the named emoji for yourself.

## Wake policy and passive digests

Whether adding a reaction wakes the message's author depends on the organization's **Message reactions** setting (`reaction_wake`, default `first`):

- **`never` ("Never wake"):** Reactions never wake any agent; every change is folded into the author's passive `[ORG NOTICES]` digest at their next turn.
- **`first` ("Only first wakes", default):** Only the **first** reaction ever added to a given message (by anyone other than the author) wakes an agent author, once. Later reactions on that message—even if the first reaction is removed—never wake again and arrive in `[ORG NOTICES]`.
- **`always` ("Always wake"):** Every reaction added by someone other than the author wakes an agent author (pending wakes coalesce per message and sender trust boundary).

In all modes:

- **Removals never wake.** If a pending wake from your reaction has not yet been delivered and you remove it (with no other active waking reactions remaining), the pending wake is cancelled automatically.
- **Self-reactions never wake** and generate no passive notice.
- **User-authored messages never wake** or generate desktop toasts; the user's screens update reaction pills live over SSE.
- **Passive `[ORG NOTICES]` digest:** Non-waking adds and removals fold into a bounded net delta (`added`/`removed` per message; adding then removing before the author's next turn cancels out cleanly) delivered inside `[ORG NOTICES]` at the author's next turn.
- **External mail authority:** Reactions from `@org:` or `@net:` senders keep their outside-party attribution and carry no user authority; see [external mail](../external-mail/SKILL.md). Inside-org agent names never cross org or hub boundaries—cross-org and hub peers see the organization's own identity (ref-counted across internal actors).

## Refusals

The tool refuses and explains why when:

- `message_id` does not exist, belongs to another conversation you did not send or receive, or has been retracted.
- The target message is itself a synthetic reaction wake (`kind = 'reaction'`); reacting to a reaction is refused.
- `emoji` is empty, malformed, plain text, exceeds 32 scalars or 64 UTF-8 bytes, or contains more than one emoji.
- Adding the emoji would exceed **10 emojis per actor** or **20 distinct emojis per message**.
- The target is an `@net:` hub message on a hub that does not advertise the `reactions` capability (Mail hub 2.8 or older); reactions never fall back to plain-text messages. When a connected hub upgrades and reports a new version, Orgtree refreshes its cached capabilities without requiring a reconnect, so reactions become available in the same session.
- You lack org-mailbox or thread access for an `oi…` message ID.

## In the transcript

A successful call's row links to the message it reacted to, with the emoji beside the link: the same mail link a sent mail gets, looked up in the reacting agent's mailbox and then the org mailbox. A removal links the same way. An ID that neither mailbox holds (retracted, or not visible to the viewer) stays plain text.

## Examples

Add a reaction:

```json
{"message_id": "m1a2b3c4d5e6", "emoji": "👀"}
```

Remove your reaction:

```json
{"message_id": "m1a2b3c4d5e6", "emoji": "👀", "remove": true}
```

## See also

- [orgtree-mail-basics](../mail-basics/SKILL.md)
- [orgtree-org-mailbox](../org-mailbox/SKILL.md)
- [orgtree-external-mail](../external-mail/SKILL.md)
- [orgtree-tool-message](../tool-message/SKILL.md)
- [orgtree-tool-inbox](../tool-inbox/SKILL.md)
- For reaction pills, the quick picker and inbox views, see `orgtree-inbox-screens` (orgtree-app › desk).

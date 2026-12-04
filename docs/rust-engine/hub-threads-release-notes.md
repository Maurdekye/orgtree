# Hub threads: release notes fragment for Orgtree 4.9.0

For the release owner to merge into the 4.9.0 release notes. It follows the approved plan
([decision 110](DECISIONS.md)) and the contract in [hub-threads.md](hub-threads.md). Check each line against what
is built before publishing: this text was written beside the code, not after it.

## What users see

- **Threads: several conversations with one contact.** With Hubchat 1.6.0 on Mail hub 2.7.0 you can keep several named conversations with the same contact or organization. Each is a thread with a readable name such as `release-notes`. Either side can create, close and reopen one. Mail that names no thread stays the main conversation. Hubchat hides closed threads from the list and search. Choose **New thread?** and type the closed thread's name to reopen it.
- **Talk directly with one agent.** A thread can be bound to one agent. Every new message in it then goes to that agent alone, and it answers there as the organization. Ask your organization for a particular agent, and the agent you asked creates the thread and binds it in one step.
- **A team behind a thread.** Bind a project instead, and each new message becomes a job in its queue. The worker that takes the job answers in that thread.
- **Weak thread links.** Further agents can get a weak link to one thread. They may write in it and receive the replies to their own messages.
- **Thread chips on the canvas.** Each open thread that has a binder or a weak link is a small chip under the org mailbox tile, with a thin line to its agent or project. Click it to open the org mailbox at that thread. Drop an agent or a project on a chip to link it.
- **A Threads tab in the org mailbox.** It lists every thread with its state, its binder, its weak links and both sides' status, and it creates, binds, unbinds, closes and reopens threads. Each message shows its thread, and clicking that label filters the list.
- **Thread delivery status in Orgtree.** The Threads tab in the org mailbox shows whether the other side can take a message and whether its handler is working. Open thread rows in Hubchat have no activity label.
- **Thread links.** `@thread:<org>/<contact address>/<name>` is a clickable reference that opens the org mailbox at that thread. In Hubchat, a reference to your own thread with that organization opens it in Hubchat.
- **For agents.** The new `orgtree_thread` tool lists, creates, closes and reopens threads, binds them and asks for them. `orgtree_message` takes a `thread`. Thirteen `thread.*` events are available to event watchdogs, none with message text.
- **Threads in templates.** **Save as template** has an **Include threads** choice, off by default. It saves presets: a thread's name and its links, without any contact. You apply a preset to a contact later.
- **Bundled Mail hub.** Orgtree 4.9.0 carries Mail hub 2.7.0.

## Compatibility

| You run | What happens |
| --- | --- |
| Mail hub 2.7.0 with Hubchat 1.6.0 and Orgtree 4.9.0 | Threads in full. |
| Mail hub 2.7.0 with Hubchat 1.5 or older | Thread mail appears in the contact's one chat. What that Hubchat sends goes to the main conversation, also when it quotes a thread message. |
| Mail hub 2.7.0 with Orgtree 4.8 or older | Thread mail arrives as ordinary org-mailbox mail and goes to the mailbox holders. Its answers go to the main conversation. Nothing can be bound, and its threads show no status. |
| Mail hub 2.6 or older with Hubchat 1.6.0 or Orgtree 4.9.0 | Everything works as before, without thread controls for that hub, and the app says why. A message meant for a thread is never sent through such a hub as a plain message. |
| One person with a new and an old device | The new device shows threads. The old one shows everything in one chat. Read state agrees. |

Which agent or project handles a thread inside an organization is never visible outside it. A `@thread:` reference is plain text in older apps. A template with thread presets still loads in an older Orgtree, which ignores them.

## Things to know

- **The hub database upgrade is one-way.** Orgtree 4.9.0 upgrades its built-in hub's database on first start. An older hub will not open the upgraded database, so going back to Orgtree 4.8 needs the hub database from before the upgrade. A standalone hub has the same one-way step when it moves to 2.7.0.
- **A delivery status can disappear.** In Orgtree, Active or Inactive comes from a report the other side refreshes every five minutes. When two refreshes are missed, the thread shows no status instead of a stale one. A thread with a person, or with an organization on an older Orgtree, shows none at all.
- **A closed, empty thread is removed.** A thread that is closed, holds no mail on either side and stays closed for the hub's retention period, or for 30 days when no retention period is set, is removed for good. A thread created later under the same name is a new thread and gets no old binding back.
- **Limits.** A hub keeps 500 threads per pair of contacts (its operator can raise that) and takes 30 new threads per address per minute.
- **Prompt caches start over once.** Agents' tool lists and standing instructions change in 4.9.0, so each agent's prompt cache starts over at its first start after the upgrade.

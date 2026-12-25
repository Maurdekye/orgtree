---
name: orgtree-tool-thread
description: "Create, close and reopen hub threads with one outside contact, bind a thread to one agent or project (or several with several mailbox holders), add weak thread links, and request or deny them."
---
Up: [orgtree-mail](../SKILL.md)

# orgtree_thread

A thread is a named side conversation between the org and one hub contact. `orgtree_thread` lists, creates, closes and reopens threads, and it is the only way to bind one: to give an agent or a project a thread's mail, or to give an agent a weak link to it. [orgtree_audience](../tool-audience/SKILL.md) grants no thread links. The rules this tool applies (routing, status, what a binding is) are in [the org mailbox](../org-mailbox/SKILL.md#threads-direct-contact-with-one-agent).

Requires `messaging`. The card is loaded on demand, like the block and lockdown tools. Threads are hub mail only: `peer` is a `@net:` address on a hub that lists the `threads` feature (Mail hub 2.7.0 or later). For a hub without it the tool refuses and says why, and a message meant for a thread is never sent through such a hub as a plain message.

**When to use it.** When the user wants direct contact with one specific agent over the hub, create a thread and bind that agent to it in one call:

`orgtree_thread action=create peer=<the user's @net: address> thread=<short-slug> agent=<name>`

New mail in that thread then goes to that agent alone, and it answers there as the org. This is the canonical approach: do not relay the messages yourself, and do not use a weak org-mailbox link for it. If you lack the authority, ask the agent's superior, a primary org-mailbox holder or a top-level agent.

For a team that should share a thread's mail, bind a project instead of an agent (`project=<name>`). Each new message in the thread becomes a job in the project's queue, except a reply quoting a weak-link agent's message, which goes to that agent and makes no job. A worker answers through its job and the answer goes out in that thread. Projects that relay the project receive its jobs in turn. The project's members get no outside right from the binding itself. For direct contact with one subordinate, bind the agent, not a project.

To let one more agent contribute to a thread and hear the answers to its own messages, grant it a weak thread link (`role=weak`). New mail in the thread still goes to its binder; a thread nobody is bound to gets a binder with its first mail. A reply quoting the weak-link agent's message goes to that agent; an agent binder gets one passive copy, a project binder gets no job. A weak link never stands in for the binder.

## Actions and parameters

| Parameter | Meaning |
|---|---|
| `action` | Required. `list`, `create`, `grant`, `revoke`, `close`, `reopen`, `picture`, `request` or `deny`. |
| `peer` | The contact, `@net:<address>`. An `@org:` address is refused: threads are hub mail only. |
| `thread` | The thread's name: lowercase letters and digits in groups joined by single hyphens, 1 to 64 characters (`auth-fix`, `release-notes`). The name is the thread's id and what people see. It never changes. |
| `agent` or `project` | The node a link is for: one of the two, by name. |
| `role` | `primary` (the default) is the binder, an agent or a project. `weak` is a weak thread link, for agents only. A project with `role=weak` is refused. |
| `preset` | `create` only: the name of a template preset to apply to `peer` (see Presets). |
| `reason` | `request` and `deny`: why. Explanatory text, never a source of authority. |
| `picture` | `create` and `picture`: a local static PNG, JPEG or WebP file in your readable folders (at most 5 MiB and 16 megapixels), cropped and stored on the hub as a square PNG up to 512×512 and 256 KiB. |
| `crop` | Optional square crop `{x, y, size}` (normalized `0..1`, `size >= 0.1`, same as `orgtree_org_logo`) paired with `picture`. |
| `remove` | `picture` only: `true` to remove the thread picture (reverts both sides to the default thread icon). Mutually exclusive with `picture`/`crop`. |

| Action | What it does |
|---|---|
| `list` | Lists the threads you are linked to or may manage, for one `peer` or for all: the name, open or closed, the binder and its kind, the weak links, each side's status, picture metadata (no bytes), links still pending, requests waiting on your decision, and template presets. |
| `create` | Makes an open, empty thread with `peer`, named `thread`. The contact sees it at once. When you share several hubs with multi-hub delivery, Orgtree then makes the same thread on the others by itself, as soon as each can be reached. With `agent` or `project` it also binds that node in the same step. With `agent` and `role=weak` it adds that agent as a weak link instead. With neither, the thread has no binder yet: nobody on the org's side can write in it, and the contact's first message binds it automatically, to the org mailbox's holder (else an agent with a weak link to the mailbox, else the first top-level agent). With `preset` it applies a template preset to that contact. With `picture` (and optional `crop`), validates the image and requires a hub advertising `thread_pictures` before creating anything, then sets the picture on the new thread. |
| `grant` | Binds an existing thread to `agent` or `project` (`role=primary`), or adds a weak link for `agent` (`role=weak`). A primary grant on a thread that already has another binder moves the thread to the new one. A grant that matches a pending request settles it. |
| `revoke` | Unbinds the binder, or removes a weak link. An unbound thread takes no mail from the org's side, and the next message the contact writes in it binds it again in the usual order (the org mailbox's holder, else an agent with a weak link to the mailbox, else the first top-level agent), or waits until somebody can be bound. An agent may revoke its own link. |
| `close`, `reopen` | Closes or reopens the thread for both sides and on all devices (across multiple hubs, the latest state change wins). A hub that can't be reached now is named in the answer and follows when it's back, unless the thread changed again by then. If no hub took the change, it's refused and nothing is kept. Nothing is deleted or marked read, and a binding stays. A new message in a closed thread reopens it. |
| `picture` | Sets (`picture` + optional `crop`) or removes (`remove=true`) the shared picture of an existing thread for both sides. Requires a hub advertising `thread_pictures`. Returns picture metadata only (never image bytes). |
| `request` | Asks for a link: `role=primary` or `role=weak` for yourself, or as its manager for a `project` (binder only). See Requests. |
| `deny` | Refuses a pending request, named by `peer`, `thread`, the requester and `role`. |

**Create and bind in one step.** It is one command. It notes the intent, creates the thread on the hub, then records the binding after checking your authority again. Until both are done the answer says the link is pending. Mail that arrives in that exact thread meanwhile is held and released once, to whoever is then entitled to it. If a thread of that name already exists with that contact, `create` does not take it over: binding an existing thread is its own deliberate call, `action=grant`.

**Limits.** A hub keeps at most 500 threads per pair of addresses, open and closed together (its operator can raise that), and takes 30 new threads per address per minute. Reopening counts against neither. Creating, closing and reopening are refused where sending between the two addresses would be refused (a block, a lockdown).

## Who may do what

| Call | Who may |
|---|---|
| `create` with `agent` or `project`; `grant` and `revoke` with `role=primary` | Any superior of that agent, or any agent above that project, at any depth. A primary org-mailbox holder. A top-level agent. The user. A superior with no mailbox link of its own may do this too. An agent may revoke its own binding. A project's members never manage its binding. |
| A `grant` that moves a bound thread | Someone with that right over both the old and the new binder, each an agent or a project. A manager can't take another branch's thread. |
| `create` with no node | A top-level agent, a primary mailbox holder, the user. An agent with only a weak link can't create a thread. |
| `grant` and `revoke` with `role=weak` | On a thread nobody is bound to: anyone who may bind that agent. On a bound thread: someone with that right over both the agent and the binder. An agent binder may add its own reports. A superior may `create` a thread with its report as a weak link in one step. The weak-link agent may revoke its own. |
| `close`, `reopen`, `picture` | Those who may create a thread with that contact, the bound agent, anyone who may bind the thread's binder, the user. A weak link gives no right to close, reopen or change the thread picture. |
| `request` | Any agent, for itself. A project's manager, for the project as binder. |
| `deny` | Whoever decides the request. |

- Nothing can be bound while the org mailbox is closed off.
- The right to bind gives no right to read the thread or to write in it.
- The mailbox holders get a passive notice of every bind, move and unbind, and of every weak link added or removed, naming who did it. A bound project's notices go to its manager, never into its queue.

## What a binding gives and does not give

- **Binder, an agent:** every new message in that thread, alone, and the right to answer there as the org with [orgtree_message](../tool-message/SKILL.md) (`thread=<name>` or `reply_to`). No mailbox holder gets a copy and nobody stands in: mail waits for a halted or frozen binder. When a binder stops being one (the thread is moved, revoked, or the agent is retired or deleted), the thread mail it never read goes on to whoever the thread goes to next, in arrival order; what it read stays its own history. It also gets one passive copy of a reply that went to a weak-link agent, and of what any other authorized sender writes in the thread.
- **Binder, a project:** each new message becomes one job in the project's queue. The members get nothing from the binding itself. A worker answers through its job, and the answer goes out in that thread.
- **Several binders:** only while the org allows several org-mailbox holders (Orgtree 4.9.1). Then `grant role=primary` adds a binder beside the others (the right over that node is enough) and never moves the thread; `revoke` must name the binder (`agent=` or `project=`). The binders work as the mailbox's holders do: each gets new mail, a reply goes back to the binder that wrote or got what it quotes, and each agent binder gets a passive copy of what the others write. `list` shows them all in `binders`. The setting can't be turned off while a thread has several binders.
- **Weak link, an agent:** it may write in that thread as the org, naming the thread or replying to mail from it. Only replies quoting mail it sent through its current weak link in that thread come back to it.
- **Never:** the org mailbox's history, another thread or another outside address, the thread's earlier mail (a new binder reads from its binding onward), blocking or lockdown, an audience with the user inside Orgtree, or user authority. A thread and its name grant reach only: apply [external-mail authority](../external-mail/SKILL.md).

A link is made for a contact and a thread name, so it covers that thread on every hub that holds it. When the contact moves the thread to another hub, Orgtree follows automatically—re-targeting queued replies and transfers and preserving replies to earlier messages even if the old hub later drops its copy while another hub still holds it. A link survives a rename, a move, a hub move, a halt, a freeze and a closed thread. It ends when it is revoked, when its node is retired, deleted or dissolved, or when the thread is fully dissolved (removed from the last hub holding it). When a binding ends that way, the mailbox holders are told and later mail goes to them. A thread created later under the same name after full dissolution gets no old link or reply continuity back. Export, duplicate and import never carry links.

## Feed threads

A **feed thread** gives one agent one mail hub feed (Orgtree 4.18.0): it reads, posts, reacts and subscribes there without holding the org mailbox, and has no other outside right from it. It uses `feed` and `agent` instead of `peer` and `thread`:

```json
{"action":"create","feed":"@feed:96f6f426/shop-app","agent":"shop-dev"}
```

| Call | What it does |
|---|---|
| `create` with `feed` and `agent` | Opens the feed thread and subscribes the agent from the feed's newest post on. Optional: `wake` (default true), `wake_on_reference` (default true) and `references_only` (default: the org's value for the feed), as in [orgtree_feed](../tool-feed/SKILL.md#subscribing-wakeful-or-passive). The feed must exist. If the agent has one already, nothing changes. |
| `close` with `feed` and `agent` (`revoke` does the same) | Ends the agent's access, its subscription and what still waits for it. An agent that holds the org mailbox keeps the subscription it has as a holder. |
| `list` | Also returns `feed_threads`: all of them for the user, a top-level agent and a mailbox holder, otherwise your own and those of the agents below you. With `feed`, only that feed's. |

- **Who may:** the same as for binding an agent to a contact's thread: the user, a primary mailbox holder, a top-level agent, any superior of that agent. The agent may close its own but not open one. Nothing opens while the org mailbox is closed.
- Several agents may each have a feed thread with the same feed, and one agent may have several. A project can't have one.
- The mailbox holders' subscriptions, read records and deliveries stay exactly as they are, and they get no notice. The agent gets a quiet notice when somebody opens or closes one for it.
- It survives a rename, a move, a halt and the hub being away. It ends when the agent is retired, dissolved or deleted (a rehire doesn't bring it back) and when the feed is removed on its hub. Export, duplicate, import and templates never carry it.
- There are no requests for feed threads: ask your superior.

What the agent may do there is in [orgtree_feed](../tool-feed/SKILL.md#feed-threads).

## Requests

`orgtree_thread action=request peer=<@net: address> thread=<name> role=primary|weak reason=<why>` asks for a link. An agent asks for itself. A project's manager asks for the project, as binder, with `project=<name>`.

- **Who decides:** your nearest ancestor that may make exactly that grant. Walking up from the requester, that is whichever comes first: the binder itself, a primary mailbox holder, the lowest agent above both the requester and the binder, or the requester's top-level agent. A primary mailbox holder that is nearer qualifies even when the binder is in another branch. If no agent qualifies, the user decides.
- **Asking gives nothing and reveals nothing.** You learn only the outcome, not whether the thread exists or who holds it. The contact is never told.
- Only a grant that matches the thread, the grantee and the role settles the request and wakes the requester with the answer. `action=deny` refuses it. Authority is checked again when the grant is recorded.
- A thread that does not exist yet may be requested. Granting it is then create-and-bind.
- Pending requests show in the "Audience requested" card and in the org mailbox window's Threads tab. No docket entry is written.

## Presets

An organization created from a template saved with **Include threads** has presets: a thread's name, its binder and its weak-link agents, never a contact. A preset is inert. It is on no hub and binds nobody until someone with the right applies it to a contact:

`orgtree_thread action=create peer=<contact> preset=<name>`

That is an ordinary create-and-bind with the links filled in. The rules above are checked then, against the tree as it is then. A node that no longer exists is skipped with a warning. An existing thread of that name is never taken over silently. A preset keeps every binder of a thread that had several; applied where the org allows one binder, it needs `agent=` or `project=` naming the one and is refused otherwise. When two presets share a name, the call must say which one is meant and is refused as ambiguous otherwise: write `preset=<name>#<id>`, as `list` shows it. If a preset's binder was left out of the template, the user chooses a replacement binder, or the default mailbox routing, before the preset can be applied: `agent=` or `project=` names the replacement, and `agent=@extern` means the default mailbox routing. See `orgtree-org-templates` (orgtree-app › org-settings).

## Thread pictures

A thread picture is shared: one picture per thread, shown to both sides, and setting or removing it changes it for the contact too. Set it with `action=picture` (or `create` with `picture`), or in the desktop from the menu of any link to the thread (**Set thread picture…**, **Change thread picture…**, **Remove thread picture**), which crops it in the same dialog as an organization picture. Either way the engine sends it to the hub, which must advertise `thread_pictures`, and keeps a copy of the hub's answer. `list` and the desktop show the metadata (revision, size); the newest revision wins when hubs or devices disagree.

In Orgtree 4.10.0 to 4.10.2 every picture the hub accepted ended in an error, "operator is not unique: unknown ->> unknown" (GitHub #9), and the engine's copy was not stored, although the hub had already accepted the new picture and the contact could see it once their client fetched it. From 4.10.3 setting a picture succeeds, and a picture the hub took that way is stored here the next time Orgtree fetches it from the hub; it need not be set again.

## Refusals

The tool refuses these, each with its cause:

- A `thread` name that breaks the grammar, a `peer` that is not a hub address, or a project with `role=weak`.
- A hub that has no thread support (or no `thread_pictures` support when setting or creating with a picture) for that contact.
- A picture outside your readable folders, over 5 MiB or 16 megapixels, animated, or not a static PNG/JPEG/WebP.
- `create` of a name that already exists with that contact. The answer names the existing thread: open it, bind it with `grant`, or choose another name.
- A link you have no right to make, move or remove.
- A node that would be both binder and weak link of the same thread.
- Any binding while the org mailbox is closed off.
- A preset name that is unknown, or shared by two presets.
- More threads than the hub's limits allow.
- Creating, closing or reopening across a block or a lockdown.
- A stale close or reopen. It is answered with the thread's current state.

```json
{"action":"create","peer":"@net:alex.3f9c2a","thread":"auth-fix","agent":"auth-dev"}
```

```json
{"action":"grant","peer":"@net:alex.3f9c2a","thread":"auth-fix","agent":"reviewer","role":"weak"}
```

```json
{"action":"request","peer":"@net:alex.3f9c2a","thread":"release-notes","role":"weak","reason":"I wrote the changelog and can answer questions about it."}
```

## Watching and naming a thread

Thirteen `thread.*` events report thread changes to event watchdogs, without any message text: see the engine-event catalog of [orgtree_watchdog](../../watchdogs/tool-watchdog/SKILL.md#thread-events). In text, point at a thread with `@thread:<org>/<contact address>/<name>`, as [mail basics](../mail-basics/SKILL.md) describes. The reference contains the contact's address, so writing it into mail for someone else tells them that address and the thread's name.

## See also

- [orgtree-org-mailbox](../org-mailbox/SKILL.md)
- [orgtree-external-mail](../external-mail/SKILL.md)
- [orgtree-tool-message](../tool-message/SKILL.md)
- [orgtree-tool-inbox](../tool-inbox/SKILL.md)
- [orgtree-tool-audience](../tool-audience/SKILL.md)
- [orgtree-tool-watchdog](../../watchdogs/tool-watchdog/SKILL.md)
- For a project as the binder, see `orgtree-front-door-queue` (orgtree-workflows › collaboration-patterns).
- For the chips, lines and the Threads tab, see `orgtree-org-mailbox-tile` (orgtree-app › canvas) and `orgtree-inbox-screens` (orgtree-app › desk).

# Orgtree 4.9.1

- **Let several agents handle a hub thread.** With **Allow multiple org-mailbox audience holders** enabled, use **Add a binder…** in the Threads tab or drop another agent on the thread chip. Each binder gets new mail. Agents receive passive copies of one another's outgoing mail, and a reply to a message goes to the binder it answers. Thread presets keep their binders when you reuse a layout.
- **Ask for a thread.** The built-in agent instructions explain when to use threads for close work with another organization. Say “new chat” to ask for a thread with a new subordinate, or “connect me to” to ask for a thread with an existing agent.
- **See thread activity on Mail hub 2.8.0.** Thread hovers show “active now” and “last seen” for the thread. Client kinds and subtypes carry through contact and mailbox views, and people with a subtype can link their phone. Orgtree uses the hub's receipt time, adjusted for clock differences, when it retries a plain message sent through a weak link.
- **Test maintenance.** Updated the synthetic node-drag and mail-paging checks and the shortcut inventory for the docket recipient picker.

The bundled Mail hub is now **2.8.0**. If you run your own hub, back up its database before upgrading. See the [Mail hub upgrade notes](https://github.com/Maurdekye/orgtree-mailhub/releases/tag/v2.8.0) and the [Threads guide](collaborating.md#threads-several-conversations-with-one-contact).
- Save as template: the thread preset preview lists only the first bound agent; all agents are saved.
- Template picker: a thread preset line can show no agent names; the template applies correctly.

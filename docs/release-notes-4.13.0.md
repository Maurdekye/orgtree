# Orgtree 4.13.0

## Antigravity

- **Antigravity uses ACP by default.** Gemini seats on Antigravity CLI 1.5.30 or later talk to the CLI over its ACP protocol. ACP isn't used below 1.5.30, where seats keep the stream JSON transport. Choose the transport for the whole app in **App settings > Runtime**, or per seat in the agent's **Model** tab. If ACP can't start, the seat falls back to stream JSON. Signing in to a different Antigravity account replaces the running ACP process, so the next turn uses the new account.
- **Use a second Antigravity account.** On CLI 1.5.30 or later you can add and import a second, isolated Antigravity account without disturbing the first.
- **Gemini Titanium.** Titanium is offered only while your Antigravity account's model list includes it, with the effort levels that list shows. Its seat cost (4) and its price are estimates until Google publishes them.

## Usage and notices

- **Usage tab for agents and projects.** **Agent settings** and **Project settings** have a **Usage** tab that charts tokens, cost, turn time and your share of each account's usage, with CSV and JSON Lines export. Cost shown as estimated or unpriced is labeled that way. Viewing a remote organization hosted by an older engine shows an update notice.
- **Notices reach agents mid-turn.** Org notices are delivered during a turn on every harness, unless the agent is on Do not disturb.
- **Switching models keeps effort valid.** When a model switch or rehire leaves a seat's explicit effort unsupported, Orgtree uses the closest supported level and reports the change instead of failing. This closes GitHub issue #11.

## Mail hub invite files

- **Join a hub from a `.mailhub-invite` file.** Download an invite file from **Create invite…**, or open one with Orgtree (right-click > **Open with**, or double-click it if Orgtree is your default app for `.mailhub-invite` files) or drop it onto the window, then confirm. The installer registers the file type.
- **Contacts see you go offline sooner.** When Orgtree shuts down gracefully it tells your connected hubs, so contacts see you offline right away instead of after the timeout. This needs Mail hub 2.10.1 or later.

This release bundles Mail hub 2.10.1.

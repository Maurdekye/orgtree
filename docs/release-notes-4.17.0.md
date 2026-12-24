# Orgtree 4.17.0

## Let Claude Code control Orgtree

- **Another program on your computer can now work in Orgtree as you.** Claude Code, for example, can create
  organizations, hire agents and write to them. Turn it on in App settings > **Other programs**. Orgtree's window
  doesn't have to be open, as long as Orgtree is running.
- **It's off until you turn it on.** Orgtree then shows a key once, with a line to paste into a terminal for Claude
  Code. You can replace the key at any time, and the old one stops working at once.
- **Only programs on the same computer can connect.** Web pages are refused.
- **Keep the key to yourself.** Whoever has it can do nearly everything you can, including hiring agents that run
  commands on your computer. The key can't make new keys or turn remote access on.
- **Your agents don't get this connection.** Orgtree doesn't offer it to them, and on Windows it refuses programs that
  an agent started. Claude Code keeps the key in its own settings file, though, so an agent that may run commands
  could read it there.
- **Standalone engine:** the address for the whole engine (`/api/mcp`) now also has the tools for working inside an
  organization. They take its short name as `org`, so one connection is enough. The existing addresses keep working.

## Mail through several hubs

- **An agent's answer now reaches all the devices of the person who wrote.** Before, some devices could miss it if the
  person had written through a hub that doesn't deliver through several hubs, such as an older one. The answer now goes
  back through that hub, as long as the person is online there.
- **A late message no longer reopens a closed thread.** If a message was written before you closed the thread but
  reached a hub only afterwards, it still arrives and the thread stays closed. In rare cases a message written right
  after the close can also leave the thread closed on a hub.
- **"Is typing" shows on the right devices.** It now goes through the same hubs as the message itself. Before, it could
  miss a device that got the message.

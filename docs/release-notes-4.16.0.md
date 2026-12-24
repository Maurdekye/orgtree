# Orgtree 4.16.0

## Unsend through several mail hubs

- **One hub's unsend now removes the message everywhere.** When a message to an agent came through more than one hub
  and the sender unsends it, one hub saying so is enough. The unread message goes with all its copies, and copies that
  arrive later are dropped. A message an agent has already read stays, and the sender's app can show "Already read".
  Earlier versions held the message back for 60 seconds and then delivered it if another hub still had it.
- **Known limits.** If Orgtree can only reach a hub that hasn't heard of the unsend, the agent can still read the
  message. An unsend isn't signed by the sender, so whoever runs one of your hubs could remove unread messages that
  other hubs carry too.

## Files between agents

- **Changed: mail is refused when the recipient can't open an attached file.** Before, the agent got a path it couldn't
  use. The refusal names the file and a folder that works for both of you. Among other things, a superior can no longer
  attach a file from its own folder for a report: put it in a shared folder first. Recipients who can open the file
  still get their mail.

## Windows

- **A slow start no longer leaves only the tray icon.** If the check of the previous session takes too long, Orgtree
  asks again, and if it still fails it offers Retry and Quit, also when you open Orgtree. A Quit chosen while Orgtree is
  starting is kept.

## Mail hub 2.12.2

- The mail hub inside Orgtree is now 2.12.2. It no longer stands still when many messages arrive at once. There's
  nothing to set, and the database doesn't change.

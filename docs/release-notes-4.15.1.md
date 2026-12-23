# Orgtree 4.15.1

## Fixed

- A message with a file, or one in a thread, no longer gets stuck on a mail hub its contact isn't on. It goes through a
  hub that reaches the contact, or waits until one is connected, and the messages behind it follow. Messages that were
  already stuck are sent too, once that hub answers again. 4.15.0 did this for plain texts only.

## Mail hub 2.12.1

- The mail hub inside Orgtree is now 2.12.1. It lets Hubchat Web open, post to and download from feeds on your hub; in
  2.12.0 a feed opened in the browser stayed empty. Nothing to set, and the database doesn't change.

## Docker image with the agent programs

- **Gemini agents in the `-agents` image can hear voice notes and see pictures.** The image installed Antigravity
  1.5.9, which is too old for that, so recordings and pictures came only as files, and compacting a conversation was
  refused. It now installs 1.6.1. The first start of the new image downloads it once (about 130 MB) and leaves your
  Antigravity sign-in as it is.

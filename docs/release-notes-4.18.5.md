# Orgtree 4.18.5

## Saved Windows sign-ins after a restart

- **Orgtree no longer reads saved Windows sign-ins before you sign in to Windows.** When **Run on boot** started
  Orgtree before anyone had signed in, reading Credential Manager that early could cause Windows to lose saved
  sign-ins (Google, GitHub, Hubchat and others). Orgtree now waits until you sign in before touching them.
- **Google agents wait until you sign in, then start on their own.** Before your first Windows sign-in after a
  restart, Google agents (on both the default account and added accounts) show a **Waiting for sign-in** badge with
  a tooltip explaining why. Their mail is kept, and they start automatically once you sign in. Agents on Claude,
  Codex, Muse and OpenCode continue as before.
- **`gh` and `git` over HTTPS wait for sign-in too.** Until you sign in, they skip saved Windows credentials instead
  of reading them early; once you sign in, they work normally. Signing out later stops nothing.
- **If your sign-ins are already gone,** sign in again once after updating. They should then survive the next restart.
- **What this doesn't cover:** programs that an agent starts itself before you sign in, and Codex with remote MCP
  servers, which we haven't checked. If your browser also forgets its sign-ins after a restart, that has a different
  cause, which we haven't found yet.

## Antigravity text while writing

- **Antigravity agents using ACP no longer show their text twice.** Previously, an agent's reply could appear both as
  a saved message and as live typing at the same time while it was still writing, or when a refresh overlapped with
  live updates. Text now stays in live typing until a block finishes (at a tool call, mid-turn mail or the end of the
  turn) and is then saved once.
- **A temporary database save failure no longer drops text or stalls the turn.** If saving a finished block is refused,
  Orgtree retries it without losing the text, stalling the turn or delivering mid-turn mail twice.

## Fewer graphics pauses after opening a window

- **Background graphics preparation now covers more of the real app.** After startup, the background shader warm-up
  now also prepares the views a real window opens — desks, the whole-org view, the switchboard, a pinned desk and the
  ticket list — reducing first-draw pauses when you open or zoom into them.

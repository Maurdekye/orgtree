# Orgtree 4.14.4

- **Claude Opus 5.6 and Sonnet 5.6:** `claude-opus-5-6` and `claude-sonnet-5-6` are now the latest Opus and Sonnet models. Opus and Sonnet agents set to "latest" (the default) move to 5.6 at their next start; 5.5 stays in each tier's version list, so an agent can be pinned to it. Context window, efforts, prices and seat costs are unchanged from 5.5. Haiku stays at 5.5, Fable at 5.2 and Antigravity's Claude tiers at 5.5.
- **Thread mail follows a re-bind:** when a hub thread moves to another agent, is revoked or its agent is retired, mail that the old agent never read (for example because it was frozen or halted) now goes on to the new one instead of being stranded.
- **Providers warning:** "No supported harness was found" no longer appears when agents can run through a language model server or OpenRouter, and the warning now names OpenCode.
- **Dragging the desk scrollbar:** the transcript no longer jumps when older history loads while you are dragging the scrollbar; the older page is loaded when you let go.

This release bundles Mail hub 2.11.0.

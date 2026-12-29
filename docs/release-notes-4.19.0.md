# Orgtree 4.19.0

## Mail hub invite cards, agent invite tool, and invite log fix

- **Invite files now appear as cards in chats and mail.** When someone sends a `.mailhub-invite` file in a chat,
  thread or mail, Orgtree shows the hub's name, address, expiry and whether your organization is already connected —
  just like in Hubchat. Nothing connects to the hub until you click the card and choose **Join**, and opening an
  invite from a popped-out desk opens the join dialog in that window.
- **Agents holding the organization mailbox can now create invite files for the hub hosted on this computer.** The
  new `orgtree_hub_invite` tool (under the organization-modifying tools group) creates, lists and revokes invites
  for this computer's hosted mail hub. The hub writes the `.mailhub-invite` file directly into the agent's folder so
  the invite code never appears in a tool answer, transcript or log. **App settings > Mail hub** shows which agent
  created each invite, and agents cannot revoke invites you created yourself.
- **Agents are now guided to invite people with invite files.** Agents with org-mailbox access are instructed to use
  `.mailhub-invite` files rather than raw codes.
- **Mail hub invite codes no longer appear in Orgtree's log.** Orgtree **4.13.0 to 4.18.5** wrote the codes of mail
  hub invites to its own log on your computer when creating, redeeming or joining invites or setting up phone access.
  - **Check old logs before sharing them:** if you share a log recorded by Orgtree 4.13.0 through 4.18.5, search it
    for `mhi1_` first and remove or redact any invite codes.
  - **Review open multi-use invites:** open **App settings > Mail hub** and revoke any open invites with more than
    one use that you no longer need.

## Thinking level for OpenCode agents

- **Agents on your own server now offer thinking levels when run with OpenCode.** Models on Ollama, LM Studio,
  OpenCode Go, vLLM, llama.cpp and custom OpenAI-compatible servers now offer **Off**, **Minimal**, **Low**,
  **Medium**, **High**, **Extra high** and **Max** while OpenCode runs them. Nothing is sent until you pick a level
  on the agent — your organization's default thinking level never applies automatically, and moving an agent to a
  model on your own server clears any level left over from a previous model (including once on upgrade for existing
  own-server agents).
- **OpenRouter agents on OpenCode now support thinking levels from Off to Max.** Picking **Off** turns thinking off
  for an OpenRouter agent while OpenCode runs it; moving the agent (or its OpenRouter key) to another harness clears
  **Off** so the organization default applies there. We checked with OpenRouter and one DeepSeek model that Off turns
  thinking off. How much a higher level changes depends on the model. **Note:** if you had previously picked a
  thinking level on an OpenRouter agent running on OpenCode, that level now takes effect on its next turn and can
  change token usage and cost.
- **Clear chat messages when a server refuses or ignores a level.** If a server refuses the chosen thinking level, or
  continues thinking when set to **Off**, Orgtree says so directly in the agent's chat without leaking provider error
  details.

## OpenCode text while writing

- **OpenCode agents no longer show their text twice while writing.** Text now stays in live typing until a block
  finishes (at a tool call, mid-turn mail or the end of the turn) and is then saved once, in order with thinking and
  tool calls. A tool finishing in the middle of a sentence no longer splits the text, and a temporary database save
  failure no longer drops text or stalls the turn.

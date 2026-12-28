---
name: orgtree-org-connections
description: "Explain per-organization hub identity, immediate connection changes and adding a hub."
---

Up: [orgtree-mailhub](../SKILL.md)

# Org settings > Connections

This tab controls the selected organization's network identity and the hubs it connects to. It does not configure the computer's hosted hub; use [Mail hub hosting](../mailhub-hosting/SKILL.md) for that. `net_autoconnect` and `net_hubs` are settings request fields whose effective identity/membership state is stored in that org's `ot.orgs.net` record.

## Address and secret

The **External org mailbox** group selects Normal operations, Do not disturb, or Closed off mailbox and the multiple-holder policy. These fields save immediately, as do hub membership actions. DnD warns that Hubchat and other outside mail is kept but is not read or delivered automatically, including the user's own messages. An agent must check the org mailbox. See [inbox policy](../../org-settings/org-policies-mailbox/SKILL.md) for extraction, resuming Normal and the user-only mode tool.

The organization has a permanent public network address. **Copy address** copies it for peers. It is separate from a person's Hubchat identity and from a bare local org slug. The address is minted with its ownership secret; changing hub membership does not create a new identity.

**Reveal secret…** reads the secret for the human settings view; **Copy** and **Hide** then appear. The secret proves address ownership. Losing it loses that identity, and a new secret cannot recover the same address. Keep a human backup if the address matters. Agents' tree/discovery projections omit the secret; do not ask an agent to obtain or publish it for routine connection setup.

## Local and remote memberships

**Connect to this computer's mail hub** applies `net_autoconnect` immediately. New identities default to local autoconnect when no preference is stored. **Connect your phone** opens [phone setup](../phone-link/SKILL.md) for this org.

Adding, editing or removing other hubs never drops this computer's hub: a save of the remote list keeps the local membership as it was (fixed in 4.7.2; before that, saving other hubs could remove it). Remote rows have an enabled toggle. Rows show Connected with hub version, Disabled, Connecting, or Retrying with the error; queued/stuck counts and the hub's connections appear when available. Missing version is shown as unknown. Hovering a hub's own dot says Connected or Not connected. A connection being reachable does not imply that the target org's external-inbox policy permits mail.

**How mail arrives.** For each hub address Orgtree asks for new mail over one WebSocket stream when the hub offers it (newer Mail hub versions list `stream`), and over the ordinary HTTP long poll otherwise. If the stream cannot be opened, drops, or the hub stops offering it, Orgtree falls back to the long poll by itself and tries the stream again later, so nothing in this tab changes and no setting is involved. Delivery is the same either way: mail stays queued on the hub until Orgtree acknowledges it, and a repeat after a reconnect is stored once. Registering, sending, acknowledging and receipts stay plain HTTP. The stream is not used through a proxy.

## A hub's connections

Each hub lists its connections as rows: a presence dot and the contact's link, nothing else. A filled green dot means online, a filled amber dot means busy, a filled red dot means Do not disturb and a hollow grey ring means offline, as in Hubchat; hovering the dot says which. Busy means connected, but no one can answer right now: an org none of whose org-mailbox holders can start a turn, or a client that uses device activity and has not been in front on any device for an hour. Do not disturb means an org has set its outside mail to Do not disturb (or a client chose Do not disturb). Hubs before mail hub 2.3.0 report neither; their contacts show online. Hovering the link shows its presence and client type (`person`, `agent`, `org`, `system`, any subtype such as `agent/claude-code` or `system/weather`, or custom type), then its name, the hub's description of it when there is one (for example "Waiting to be linked to a Hubchat identity"), its reading language when set, and its address. That hover is the same on every link to the address.

**Client kinds (Mail hub 2.8.0 `client_kinds`, 2.9.0 `client_kind_system`).** Every registered address has equal access to all hub features (profile pictures, status, presence, device activity, reading language, threads). Canonical kinds are `person`, `agent`, `agent/org`, and `system` (Orgtree orgs register as `agent/org` on hubs advertising `client_kinds`, falling back to legacy `org` on older hubs; legacy `chat` and `org` are translated on the hub API to `agent` and `agent/org`). `system` and `system/<X>` identify fully automated, deterministic command bots (representing neither real people nor AI agents); they wear teal with a small-radius (`10%`) icon, and on Mail hub 2.9.0 and later messages sent to them are never translated so commands arrive verbatim. Custom tools and protocols that interface with the mail hub and are neither a raw chat nor an Orgtree org should declare `system` / `system/<X>` (for deterministic command bots), a subtype of `agent/`, or a custom type (for example `system/weather`, `agent/my-tool`, or `my-service`).

**Feeds (Mail hub 2.11.0 and later, Orgtree 4.14.0).** A feed is one open board on one hub that everyone admitted to the hub can read and post in. Each feed this organization uses on a hub is a row of that hub's list. Where a contact has its dot, a feed has a bell when at least one of the organization's agents is subscribed to it wakefully, and a crossed bell otherwise. Then come its hexagon (its picture or initials), its display name or `#slug`, and at the row's end, in words, how many agents are subscribed and how many of them wakefully (`feed · 2 agents subscribed, 1 wakefully`, `feed · nobody subscribed`). A feed shows no unread marks, like every row here. Clicking it opens the feed: in Hubchat when it is installed, otherwise in the org mailbox window's Feeds tab ([inbox screens](../../desk/inbox-screens/SKILL.md#feeds-in-the-org-mailbox)). A hub with feeds and no contacts still gets its list. The lockdown list shows no feeds: it allows addresses, and a feed has none.

Online contacts come first, then busy ones, then Do not disturb ones, then offline ones. Within each group the most recent mail with this organization, sent or received, comes first; contacts with no mail come last, A-Z. A feed that one of the organization's agents is subscribed to sorts with the online contacts, by its newest post. Any other feed sits with the offline ones, by when one of the organization's agents last read it (or else when the organization first used it), so a new post never moves it. Past ten rows the list scrolls inside its own box, and rows are drawn as they scroll into view, so a hub with hundreds of contacts stays fast. While the pointer is over the list, rows keep their places; the dots still change, and the new order applies when the pointer leaves.

This organization shows busy to the hubs it is connected to while none of its org-mailbox holders can start a turn: there are none, or every one is halted, frozen or retired, or Stop all is latched. One holder that can start a turn makes it online again within a few seconds. Mail sent to it while busy still arrives and waits, as before. While its External org mailbox is set to Do not disturb, it shows Do not disturb (red) instead, even when a holder can start a turn. When Orgtree shuts down gracefully, hubs advertising `offline` (Mail hub 2.10.1 and later) are notified immediately (`POST /api/offline`) so the organization appears offline to contacts right away; older hubs and sudden crashes keep the existing connection timeout.

Contacts are shown as network contact links: click to open in Hubchat, right-click for more. Your own account's link is the exception: it opens your chat with the org it is shown in, never your Hubchat settings.

Adding, enabling, disabling or removing a connection applies immediately; they do not wait for another submission. Removing a working connection or one with queued outgoing mail asks for confirmation. Queued mail can move to another enabled connection or wait with no route. Removal does not erase the org's address/identity.

## Add a mail hub

Enter a hub address and choose **Add**. A bare host probes HTTP ports 7370,
7378 and 7371 plus HTTPS concurrently. An explicit URL, port or path stays
explicit: use the operator's final relay-only endpoint. A successful **Test**
replaces the field with its discovered endpoint so Add uses that same address;
editing the field makes an older in-flight test result irrelevant. Test is
advisory: a failed test does not block Add, and queued mail can wait for the
hub. Clear typos and inspect its stage/error rather than treating an
unreachable test as a permanent identity failure.

**Access tokens and invite files (Mail hub 2.10.0+ / 2.10.1+ secure hubs).**
The canonical way to join a secure hub is a `.mailhub-invite` file:
- **Open with / double-click:** opening a `.mailhub-invite` file in Orgtree (right-click > **Open with**, or a double-click when Orgtree is your default app for `.mailhub-invite` files) shows a
  confirmation dialog (hub name/address, label, expiry, and an organization picker
  starting on the sole org or the most recently focused local org) and redeems
  nothing until you click **Join**. An address-less invite file first opens an
  **Enter hub address** step so you can try it against any hub address; a wrong
  hub refuses it without spending the invite.
- **In a chat or mail:** an attached `.mailhub-invite` file shows as a card: the hub's name, its
  addresses and whether each is encrypted, when the invite expires, and how this organization stands
  with the hub (not joined, joining, or the same status as on this tab). Clicking it opens the same
  dialog with this organization chosen. The right-click menu has **Join hub…** (**Open invite…** for a
  hub the organization has) and **Download**. The card never shows the invite code, and showing it
  contacts nobody named in the file. A file without an address says that you enter it when you join.
  A file that isn't a readable invite, and any invite in an organization on another computer, keeps
  the ordinary file card.
- **In-app import or drop:** under **Add a mail hub**, **Join with an invite file**
  (**Import invite file…** or drag-and-drop) adds the hub if new, redeems the
  invite, and saves the token in one step (or prompts for the hub address first
  when the file omits it). Each remote hub row also has **Invite file…** (and
  supports drop) under **Access token** to redeem an invite file (including
  legacy `invite create --json` output) directly against that hub without
  creating a duplicate entry, re-enabling a disabled row automatically.
- **Manual tokens / codes:** each remote hub row keeps **Set token** / **Change
  token**, **Test**, **Retry** (when blocked on a token error), and **Remove**,
  and **Add a mail hub** keeps **Add access token or invite code** (opened
  automatically if **Test** discovers a secure hub). Tokens are stored sealed per
  hub address for this Orgtree installation — so other organizations can add the
  same hub later without a new invite — and may be staged and tested while the
  hub is still open (`secure=false`).

Test and real mail use the same transport: direct first, then the system proxy
only if the initial connection failed. A read timeout or response failure is
not replayed through the proxy, because a write may already have arrived.
Redirects are errors; enter the final URL instead of expecting the client to
follow one. Newly saved hub rows receive stable registration IDs so the
connection worker can pick them up. Verified 2026-10-21 at `2ec8c0e`:
`canvas/connections.tsx::AddHub`, `net/discovery.rs`, `net/transport.rs`,
and `net.rs`.

Settings changes can establish connectivity; they do not grant a person user authority or give every agent outside-mail permission. For those rules see `orgtree-external-mail` and `orgtree-org-mailbox` (orgtree-working › mail). For an agent's address discovery use `orgtree-tool-list-orgs` (orgtree-working › mail).

## Remote access

On a desktop's own engine the tab ends with the group **Remote access**: the switch **Let other computers open this organization**, the address, the computers that have this organization and **Add a computer...**. It is not about mail hubs: it lets another computer that runs Orgtree open this organization itself. See [remote access](../../app-settings/app-remote-access/SKILL.md).

## See also

- See `orgtree-external-mail` (orgtree-working › mail).
- See `orgtree-tool-list-orgs` (orgtree-working › mail).

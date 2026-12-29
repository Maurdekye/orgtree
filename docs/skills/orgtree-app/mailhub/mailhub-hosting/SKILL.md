---
name: orgtree-mailhub-hosting
description: "Explain this installation\u0027s mail hub hosting controls, defaults and save effects."
---

Up: [orgtree-mailhub](../SKILL.md)

# App settings > Mail hub > Hosting

Hosting belongs to the installation: one computer hosts at most one bundled hub. Organizations choose their outbound hub connections separately in [Org settings > Connections](../org-connections/SKILL.md). Hosting settings are stored in `<data>/mailhub-hosting.json` through `/api/desktop/hub`; they are not per-org settings.

## Fields and defaults

| Control | Meaning and default |
| --- | --- |
| Hub name | Display name shown to connected clients and on the hub's operator page. Stored default is empty; the hub is then called like this computer. Save trims it and refuses newline/NUL characters. |
| Short name | The hub's name in feed mentions, `@feed:<short name>/<feed>` (Mail hub 2.14.0). Empty by default: the hub makes one from its name, or from the computer's name while it has none, and uses `mail-hub` when the name has no Latin letters or digits. 1 to 32 lowercase letters and digits in groups joined by single hyphens, not 8 or more characters that are all hex digits. Renaming the hub doesn't change it, except that the first typed name replaces a short name made from the computer's name. Emptying the field keeps the current short name. Earlier short names keep working in mentions. Changing it restarts the hub. Stored as `slug`; the status shows the one in use as `hub_slug`. |
| Maximum attachment size (MiB) | Default 1024 MiB, exactly 1 GiB. UI accepts positive whole MiB and stores bytes as `max_attachment_bytes`. The engine requires a positive safe integer number of bytes. |
| Port | Main hub port, default 7370; integer 1–65535. |
| Listen on | Default **This computer only** (`127.0.0.1`); **This computer and the local network** uses `0.0.0.0`. This is the main operator interface, distinct from the relay-only door. |
| Keep mail | Default **Until it is deleted** (`retention_days: null`). A limited number of days enables **Days to keep mail**, 1–36500. The form starts that choice at 30 days when no saved duration exists. |
| Also serve a relay-only door | Default off (`public_listener: false`), normally port 7371. Carries authenticated client traffic without the full operator mail page. Phone setup can restrict its scope to Tailscale or the home network. |
| Translate messages between people | Default off. When on, mail to a contact who chose a different reading language is translated for them by Anthropic's Claude after it is delivered. **Message text leaves the computer.** Agents and organizations (base kind `agent`, including `agent/org`) get the original unless **Translate messages from agents** is on. On Mail hub 2.9.0 and later, mail **to** `system` / `system/*` clients is never translated (even when **Translate messages from agents** is on) so commands arrive verbatim; outgoing replies from `system` clients may be translated normally. Stored as `translation.enabled`. |
| Translate messages from agents | Default off. Agents and organizations handle languages themselves (they are told each contact's reading language), so by default mail to or from base kind `agent` stays untranslated. When on, messages involving agents are translated too whenever the recipient chose a different language (on Mail hub 2.9.0 and later, messages to `system` / `system/*` clients still stay untranslated). Stored as `translation.translate_agents`. |
| Default language | Default English (`en`). The language taken for people who haven't chosen one, and for agents when their messages are translated. A reader whose language is the same gets no translation of their mail; a reader who chose none gets none. |
| Model | Default `claude-haiku-5-5`. |
| Monthly limit (USD) | Default 5, from 0 to 100000. Past it, mail is delivered untranslated (its readers are told why) until the month ends (UTC) or the limit is raised. |
| Anthropic API key | Write-only: saved through its own route, never shown again; the field says whether a key is stored, and **Forget it** removes it. Without a key nothing is translated. |
| Require access tokens (secure hub) | Default off (`secure: false`, Mail hub 2.10.0+). Applies live without restarting the hub (with a confirmation warning when turning on). When on, every client must present a member access token to connect, register or send mail, and the operator page requires an operator token. Organizations hosted by Orgtree on this computer stay connected automatically using managed host tokens. Tokens and invites can be created and tested while this switch is off so clients can stage credentials first. |
| Credentials | Shown while a 2.10.0+ hub is running: **Create invite…** opens a dialog with **Label**, **Maximum uses** (1–1000) and **Expires in** (e.g. `10m`, `24h`, `7d`), then leads with **Share invite file** / **Download invite file** (a `.mailhub-invite` file Orgtree and Hubchat open directly), an editable **Hub address (optional)** field (clear it to produce an address-less invite file that asks for the hub address when opened), **Scan in Hubchat** QR code when an address is set, and a collapsed **For scripts (raw code)** disclosure for the one-time **Invite code** (`mhi1_…`); **Create token…** opens a dialog with **Label**, **Kind** (`Member` for client access or `Operator` for the read-only hub view) and **Expires in (optional)**, then displays the one-time **Access token** (`mht1_…`). |
| Active invites | Lists unrevoked invites with remaining uses, expiry and, for an agent's, who created it and when, each with **Revoke** (blocks further redemptions; tokens already redeemed remain active unless revoked separately). |
| Access tokens | Lists active tokens with kind (`member`/`operator`), managed badge (Orgtree's own host tokens cannot be revoked from the list), and expiry. **Revoke** immediately cuts off active WebSocket streams, parked polls and push notifications using that token (registered identities remain on the hub until removed separately). |

The limited-retention UI warns that old mail and attachments are deleted hourly, read or not. Keeping indefinitely means until the owners delete it; it is not a backup policy. A stored `org_retention_days` compatibility value is not an active idle-address expiry control: the current host launch does not pass it to the hub.

## Invites from agents

People get an invite as a `.mailhub-invite` file, never as a bare code. For the hub Orgtree hosts here, an agent that holds the org mailbox and has the Org-modifying tools creates one with `orgtree_hub_invite`; turn that group off in an agent's Tools settings to stop it. **Active invites** then says which agent created the invite, in which organization and when. On another hub it administers, an agent uses `orgtree-mailhub invite create` on that computer. The steps, options and who may get the file are on `orgtree-org-mailbox` (orgtree-working › mail).

## Delivery through several hubs

There is no setting: from Orgtree 4.18.0 this computer's hub always takes part. Orgtree 4.15 to 4.17 had a switch, **Deliver through several hubs**; a saved off (`multihub` in `mailhub-hosting.json`) is ignored and leaves the file at the next save. A message can go through more than one hub, so it still arrives if one is down. Orgtree remembers, also after a restart, which hubs a contact's devices use (30 days). The other hubs must offer it too: always from Mail hub 2.13.0, and in 2.12 unless `HUB_MULTIHUB=0`. An older hub takes a message only on its own. **Privacy:** when two sides share a private and a public hub, new messages can go through both, and the public hub's operator can see them; to keep an organization's mail on your own hub, remove its connection to the public one.

## Network exposure

The main operator page has no login while **Require access tokens (secure hub)** is off and can show all mail the hub carries; when access tokens are required, the operator page requires an operator token. Exposing `0.0.0.0` makes that interface reachable wherever the network/firewall allows it. The hub does not itself provide TLS; use an appropriate private network or TLS proxy for the deployment. For other clients, share the relay-only address rather than the main operator port. The relay setting's word “public” does not require an Internet-facing deployment.

The relay's phone scope is managed by [phone setup](../phone-link/SKILL.md). The hosting form displays that scope but does not edit it. Its stored default scope is `all`; do not describe manually enabling the relay as automatically restricting it to Tailscale.

## Save, status and errors

Form edits wait for **Save hosting settings**, except the switches, which save themselves, one at a time: the relay-only door (restarts the hub), and the two **Translation** switches (no restart). Unsaved edits stay in the form and are not saved with a switch; a translation switch goes with the saved language, model and limit. A refused change shows the real state again, with the reason under the switch. A save that changes only the maximum upload limit or the Translation settings writes the hub's runtime file and applies without restarting the hub (the key, too, is read by the hub at each use). Other hosting changes stop and start the hub; a start error normally restores the previous configuration and attempts the previous hub again. This is a hub restart, not an engine restart. Treat any error or stopped/starting status as unresolved, even if an earlier save succeeded.

Turning off a previously enabled relay also asks the desktop to remove its phone firewall rule, with an administrator prompt where needed. If removal is declined the rule can remain, while the door is off. **Refresh hub status** reloads saved configuration and status, so it can replace an unsaved form draft.

Status distinguishes running/healthy, starting and stopped, and shows address, hub version, registered clients and queued count where available. With translation on, the Translation group shows this month's spend and messages translated from the hub's own count, warns at 80% of the limit and when it is reached, asks for a key when none is stored, and says when Anthropic refused the key. Startup errors and settings carried over from an earlier version appear separately; the earlier hubs' mail-migration reports are no longer shown (their files and the old store are kept). The operator-page link appears when healthy. A displayed version or queue count is not proof a particular recipient read a message.

## Upgrades are one-way: back up first

The bundled hub's state is in three places, all inside the data location: its records in the `orgtree_mailhub` database of the engine's own PostgreSQL cluster (under `<data>/pg/`), its files (attachment blobs, logs; a legacy `hub.sqlite3` imported once) in `<data>/mailhub/`, and its settings in `<data>/mailhub-hosting.json` (`mailhub.rs`; `docs/rust-engine/mailhub-v2-hosting.md`, Backups). An Orgtree update that bundles a newer Mail hub can upgrade that database on its first start (Mail hub 2.3.0 in Orgtree 4.5.3, 2.4.0 in 4.5.4, 2.7.0 in 4.9.0; 2.8.0 in 4.9.1 and 2.9.0 in 4.10.0 also call for a backup). After that an older hub cannot open it: going back to an earlier Orgtree leaves the hub stopped with an error that its database is newer than it understands.

From Orgtree 4.15.0 the engine saves that database before a start that would upgrade it, in `<data>/mailhub-backups` (`mail-hub-schema-<number>-<time>.dump`), and does not start the newer hub when it cannot (`hub_backup.rs`). Copies are never deleted. After going back to an earlier Orgtree, run `restore-mail-hub.ps1` from that folder while Orgtree is running, then restart Orgtree. The script takes the newest copy that the installed hub can open, read from what the hub wrote in `mailhub/hub.log` when it refused the database. Mail that arrived after the copy is not in it; the newer database is kept under another name. The script copies the hub's signing key (tables `route_signing` and `route_public_keys`, both or neither, same `hub_id` only) from the newer database, so a later update goes on with it. When it cannot, it puts the mail back all the same and says so; after a later update others then use the hub as a single hub until they remove its connection and add it again.

- **Recovery** (stay on the new schema): install the newer Orgtree again.
- **Rollback** (back to the older version): the saved copy above, or for an update without one: restore a consistent copy, taken before the upgrade while the engine was not running (the user's **Stop engine** in the tray or Runtime settings, see `orgtree-app-runtime-desktop`), of the whole data folder: the PostgreSQL cluster holding `orgtree_mailhub` together with `mailhub/` and `mailhub-hosting.json`. Restoring only the `mailhub/` folder leaves the upgraded database in place and can leave attachment records and blobs out of step. Mail that arrived after the copy is lost, and the engine's own database migrations are one-way too, so the whole folder goes back together.

**Orgtree does not take this backup**, so advise a copy before updating whenever going back is possible. Clients older than the hub keep reading and sending ordinary mail; on Mail hub 2.7.0 and later their replies go to the main conversation rather than a thread. A **standalone** hub (one you run yourself, not the bundled one) is separate: back up its own database and its `HUB_DATA` folder together before upgrading, as that version's [Mail hub release notes](https://github.com/Maurdekye/orgtree-mailhub/releases) and the hub's operations guide describe.

## Connections on this hub

Under the status line the tab lists everyone registered on this computer's hub, in the same rows as [Org settings > Connections](../org-connections/SKILL.md): a green dot for online, an amber dot for busy, a red dot for Do not disturb, a grey ring for offline, and the link, whose hover gives the presence and type. Online addresses come first, then busy, then Do not disturb; within each group, the most recent mail between the address and the organizations here that use this hub comes first, and addresses with none come last, A-Z. Mail between two outside parties does not move them: Orgtree reads its own records and the hub's read-only operator view, never the hub's database. The feeds that the organization on screen uses on this hub are rows of the same list, with that organization's bells and words, as in its own [Connections](../org-connections/SKILL.md) tab (4.14.0); with no organization on screen the list shows no feeds. The list reads again with **Refresh hub status** and after a save. Chat from your phone follows the list, then the hosting settings.

## See also

- [orgtree-org-connections](../org-connections/SKILL.md)
- See `orgtree-tool-transfers` (orgtree-working › mail).

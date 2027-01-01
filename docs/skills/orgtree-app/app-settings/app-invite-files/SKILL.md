---
name: orgtree-app-invite-files
description: "Explain invite files for another computer's Orgtree: *.org-invite (org access) and *.orgtree-invite (full access), creating, opening and revoking them."
---

Up: [orgtree-app-settings](../SKILL.md)

# Invite files

An invite file is the way to connect one computer's Orgtree to organizations that run on another one: a desktop PC or a headless engine. Its owner creates it and sends it; the other person opens it, reads what it gives, and connects with one button. Recommend it first. The way by hand, with an address and a code or token, is for when one side runs an Orgtree older than 4.20.0 ([remote access](../app-remote-access/SKILL.md), [homepage](../../app-shell/homepage/SKILL.md)).

**Invites belong to the user. An agent never creates, opens or uses one.** An agent that receives such a file, or finds its content in a mail, sends the file to the user with `orgtree_send_file`; its card opens the invite. Never repeat the code in it: whoever has it first is let in.

## Two kinds

| | **Org access** | **Full access** |
| --- | --- | --- |
| File | `*.org-invite` | `*.orgtree-invite` |
| Gives | The organizations its owner chose, nothing app-wide | Every organization of that Orgtree, now and later, creating new ones, and the app settings with the provider sign-ins |
| Made on | A desktop or a headless engine | A desktop or a headless engine |
| Never gives | App settings | On a desktop: inviting others, making tokens, changing remote access, or reaching backups and their recovery key. On a headless engine it gives those too. |

Both mean that the other person can run commands there through the agents, with that computer's account. What the file says counts, not its ending: full access in a file named `.org-invite` is refused.

A badge with **Org access** or **Full access** stands on each connection and its organizations on the Homepage, and on each computer in the owner's lists.

The mail hub's `.mailhub-invite` files are something else: they add a mail hub ([org connections](../../mailhub/org-connections/SKILL.md)).

## Create one

**On a desktop:** Org settings > Connections > **Remote access**. With **Let other computers open this organization** on, choose **Create invite file...**.

| Control | Default | Effect |
| --- | --- | --- |
| **Access** | Org access | **Full access** shows its warning and needs a tick that the person is trusted with the whole computer. |
| **Organizations** | This one | What the other computer can open. Lists the organizations whose remote access is on. |
| **Valid for** | 1 day | 1 hour, 1 day or 7 days. The invite works once, for one computer. |
| **Addresses in the file** | | Where the other computer will look for this one, with whether each is encrypted. |
| **Tunnel or proxy** | | Shown when this computer listens for one: the `https` address it gives. |
| **Note** | | Shown to the person who opens it. |

App settings > **Remote access** > **Full access** holds the switch for computers with full access, their list and their open invites. **Change access...** beside a computer changes it between the two kinds without a new invite.

Until it is used it stands under **Open invites**, with **Revoke**. Turning the organization's switch off takes it out of the open invites, and **Stop all remote access** ends them all. At most 20 are open.

**On a headless engine,** where it runs: `orgtree-engine invite create --org <slug> --address <url>` or `--full-access` instead of `--org`; `invite list` and `invite revoke <id>`. Without a kind it lists the organizations and makes nothing. Also `/api/standalone/invites` and the user's MCP tool `orgtree_invites` (orgtree-working › runtime › standalone-engine: orgtree-standalone-engine).

## Open one

Double-click the file, click its card in a chat, drag it into an Orgtree window, or Homepage > **Add a remote engine...** > **Choose invite file...**. The window names the computer, the organizations, the kind of access, the addresses, the note and the last day. Nothing is sent before **Connect**. Connecting doesn't open the user's own computer to anyone.

- **Already connected to that computer:** an org invite adds the organizations that are missing. A full-access invite raises a connection from org access to full access, in place; if that fails, the old access stays. An org invite never lowers full access.
- **Upgrade to full access...** in Connection details takes the file too, or a full access token of a headless engine.
- **Revoked before:** a new invite renews the old connection.
- **"already used", "ran out", "taken back"**: ask its owner for a new one.
- **"Couldn't reach ..."**: the invite was not used, so it can be tried again. Check that the other computer is on, and that both are in the same tailnet or network.
- **"A different computer answers at that address"**: the code was not sent. Usually the file has only a private address and the two are in different networks.

## App settings of the other computer

In a window of one of its organizations App settings are the other computer's, and say so at the top. With org access they can be read, with full access changed. **App settings of (name)...** in Connection details and in the connection's right-click menu leads there. What only works at that computer (windows, sounds, shortcuts, updates, data folder, backups, sign-in windows) isn't there.

The card in a chat shows "Used" or "Run out" only from what this computer knows, so another computer's use of an invite doesn't show there.

## See also

- [orgtree-app-remote-access](../app-remote-access/SKILL.md)
- orgtree-working › runtime › standalone-engine (orgtree-standalone-engine)
- [orgtree-homepage](../../app-shell/homepage/SKILL.md)

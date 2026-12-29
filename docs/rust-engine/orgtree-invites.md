# Invite files to another computer's Orgtree

Ticket: `invite-files-for-remote-orgs-open-a-org-invite-f`. What they connect: [remote-org.md](remote-org.md).
Security notes: [remote-access-security.md](remote-access-security.md).

Someone who lets another computer in sends one file. The other person opens it in Orgtree, sees what it gives, and
connects with one button. [decided: user 2026-12-29 m9ef73d5bdf61]

## Two kinds

| | **Org access** | **Full access** |
|---|---|---|
| File | `*.org-invite` | `*.orgtree-invite` |
| `access` in it | `org` | `full` |
| Gives | the named organizations, nothing app-wide | every organization, now and later, creating them, and the app settings with the provider sign-ins |
| Token it makes | a member's (`remote_access/registry.rs`), on a desktop and on a standalone engine | a standalone engine's full client |

[decided: user 2026-12-29 mefb2185db2f6, m8604b4a460f3]

- **What the file gives counts, not its ending.** Full access in a file named `.org-invite` is refused (`file.rs`
  `SAYS_LESS`), and so is an invite whose engine says it gives something else than its file.
- **Nothing assumes full access.** A request without `access`, and the command without `--org` or `--full-access`, make nothing.
- Never a lasting token in a file: a one-time code (`oti1_` and 26 characters, 130 random bits).

## The register

`<data>/orgtree-invites.json` (`src/invites/mod.rs`), for a desktop and a standalone engine alike. It is not a part of
`remote-access.json`, because an older engine refuses that file as a whole when it holds a field it does not know, and
then lets nobody in. Codes are kept as SHA-256 hashes. An invite is `open`, `used`, `revoked` or past its time;
closed ones stay 30 days so that a second try is told why. At most 20 are open. Valid for 1 hour, 1 day (default) or 7 days.

Switching an organization's remote access off takes it out of the open invites; one with none left is revoked. So does
**Stop all remote access** and deleting the organization. On a standalone engine an organization is open to other
computers from the moment somebody is invited to it.

## Two requests without a token

`POST /api/orgtree-invite/hello` and `/redeem` (`src/invites/api.rs`), at a desktop's remote door and on a standalone
engine. They are the only requests that need none (`Scope::Stranger`). A request with an `Origin` is refused: a page never
makes them.

1. **hello** `{"id", "nonce"}`: the answer's `proof` is HMAC-SHA256 with the hash of the code as key, over the id and the
   asker's random number. Only the maker of the invite and the holder of its file can compute it. It also carries
   `state` (`open`, `used`, `revoked`, `expired`, `unshared`), `access` and the names of the organizations.
2. **redeem** `{"id", "code", "name"}`: sent only to an address whose proof was right. Private addresses exist in many
   networks, and a code must not go to whichever machine happens to have one. The invite is marked used in the write
   before the computer is made, and works again if making it fails.

Naming an invite that was never made, or a wrong code, counts like a wrong token (`limiter.rs`: ten a minute, then 429). An
invite that exists is answered even then, so nobody's guessing closes it.

A computer that is already let in shows its token with `redeem`: an `org` invite adds the organizations it lacks to the same
record, and one that adds nothing is not used up. A `full` one makes a full client that keeps the name others see.

## Opening one

`src/remote/invite.rs`, `POST /api/remotes/invite/look` and `/api/remotes/invite`, this desktop's own.

- `look` reads the file and says what it gives and how it stands **as far as this computer knows**: its own invite and that
  one's state, a connection to the same install, the date. It asks nobody. The card in a chat and the window use only this.
- `accept` runs when **Connect** was pressed, never before. It asks the addresses in the order https, Tailscale, private
  network, by the address rule of every connection (plain http only to this computer, a private network or Tailscale).
- An existing connection to that install is kept: same id, name, windows and aliases. A new token replaces the old one only
  after it proved itself; then the old one is revoked. If it cannot be saved it is revoked and the old one stays. An
  `org` invite never lowers full access.

"The same install" is `installId` (`install_id.rs`) and the process that answers, never the data folder's path.

## Making one

- **Desktop:** Org settings > Connections > Remote access, `/api/remote-access/invites`. The owner's own app only
  (`remote_access::api::owner`), refused at the door to every computer that was let in.
- **Standalone engine:** `/api/standalone/invites` with a full token, the user's MCP tool `orgtree_invites`, and
  `orgtree-engine invite create|list|revoke` (`src/invites/cli.rs`), which asks the running engine with the token of its data
  folder. It must be told the addresses: an engine in a container does not know its own.
- **Agents:** none of this is an agent tool, and the routes need the user's token.

The file's text is in the one answer that makes it. The wire log omits these routes' bodies (`http::quiet_body`).

## Org access on a standalone engine

A member's token works there as at a desktop's door: the same registry, route table (`member::verdict`) and hiding of the
owner's addresses (`shown::answer`). `http::guard` asks for it when the engine's own client registry does not know the token.
`GET /api/host` then says `mode: "host"`, which every connecting version reads as "these organizations only".
`GET /api/standalone/clients` lists members beside the full clients (`scope: "member"`, `orgs`), and the same `DELETE`
and `PATCH` end or rename them.

## Told apart at a glance

`AccessBadge` (`canvas/accessbadge.tsx`): an icon and the words "Org access" or "Full access", never colour alone. It is in
the list of organizations, on a connection's heading and details, in the owner's list of computers and invites, in
the window that opens an invite and on its card. [decided: user 2026-12-29 m4ab046b47f0e]

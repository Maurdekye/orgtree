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
| Token it makes | a member's (`remote_access/registry.rs`), on a desktop and on a standalone engine | a standalone engine's full client; on a desktop an ordinary computer that is also named in `remote-access-full.json` |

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

## Full access to a desktop

`src/remote_access/full.rs`, `member.rs` (`FULL`, `NEVER`, `full_allows`).

- **What a computer has is two files.** `remote-access.json` holds its record as before (token hash, name, the organizations
  it was given one by one). `remote-access-full.json` names the ones with full access and holds the owner's switch for all of
  them. An older engine never reads the second file, so after going back a computer has less than before, never more. A
  second file that cannot be read gives nobody anything.
  A computer with full access only has no organization of its own. Its record names one that cannot exist (the nil UUID,
  `NO_ORG` in `registry.rs`), because every engine refuses the whole first file for a record without an organization. While full access is off, such a
  computer reads its own record, `/api/host` and `/api/desktop/alive` and nothing else (`member::without_org`). An older
  engine has no such rule: there it opens no organization, but it reads the app-wide lists every computer that was let in
  reads (`member::READ`), as long as some organization is shared.
- **Going back and forward again:** an older engine's **Stop all remote access** doesn't know the second file. Who stops
  remote access there and then updates again has full access on as before, and should check the switch.
- **The switch `on`** goes on with the first full invite and off with **Stop all remote access**. While it is on the door
  listens, also when no organization is shared. Off: connections end, open full invites are taken back, the list stays.
- **The door still refuses by default.** `FULL` lists the app-wide routes such a computer has. `NEVER` lists what it never
  reaches: remote access, invites and tokens of every kind (client, live feed, local MCP, this computer's own mail hub), the
  phone link, the connections to other engines, shutdown, crash reports, and what opens a window at that computer. A path
  that both match is refused. A new app-wide route fails a test until it is in one of the two. [decided: user 2026-12-29
  mefb2185db2f6; the limits: coordinator the same day]
- Its answers are not stripped of the owner's e-mail addresses (`Scope::Member { full: true }`): it manages the accounts.
- **Changing the kind** (`PUT /api/remote-access/computers/{id}`) needs no invite. The token stays; the connections end, so
  the change holds at once and the other side learns it from `/api/host` (`access`) when it comes back.
- **The connecting side** keeps `mode: "host-full"` for it (`remote/store.rs`). Its window's app-wide requests go to that
  engine as they always did for a standalone one (`X-Orgtree-Remote`).

### A key for a script

`POST /api/remote-access/keys {"name"}` (`remote_access/api.rs` `key`; `RemoteAccess::admit_full`, which a full invite uses
too). The owner's own app only, and 409 while full access is off. It makes the same record an invite makes, without a code,
and answers `id`, `name` and `key`; the key is in that answer alone. So it's listed, changed and revoked like a computer,
has no end date, and `NEVER` holds for it: a key makes no key. At `127.0.0.1` it needs no other place to listen. The
window's dialog turns **This computer only** and full access on first when they are off. [decided: user 2026-12-29
m99f91223be8e, m3da58a03d879, from GitHub #13]

## Two requests without a token

`POST /api/orgtree-invite/hello` and `/redeem` (`src/invites/api.rs`), at a desktop's remote door and on a standalone
engine. They are the only requests that need none (`Scope::Stranger`). A request with an `Origin` is refused: a page never
makes them.

1. **hello** `{"id", "nonce", "address"?, "clients"?}`: the answer's `proof` is HMAC-SHA256 with the hash of the code as key, over the id and the
   asker's random number. Only the maker of the invite and the holder of its file can compute it. It also carries
   `state` (`open`, `used`, `revoked`, `expired`, `unshared`), `access` and the names of the organizations. `knows` has a
   proof for each id in `clients` that this engine let in: HMAC-SHA256 with the hash of that client's token as key, over
   the invite, the random number, the client and `address`. It is given only while the invite is open and only when
   `address` is one the owner put in this invite.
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
- **A connection's own token goes only to its own address, or to an address that proved it knows the token**
  (`Remotes::identify`). An install id and a process id are claims: they stand in every invite, and anybody can write them
  into a file and answer with them. The proof is `knows`. It names the address, so a server in between that passes the
  questions on to the real computer gets no proof for its own address. When the claim is not proved, the connection's own
  address is asked for the invite; when that doesn't know it either, the file is refused (`invite_unproven`): no token and
  no code was sent, the connection is as before. A computer that moved keeps its connection through the proof, and the
  connection goes to the new address when nothing answers at the old one. The window says what the file claims, never that
  you are already connected. [found in review, 2026-12-29]
- An existing connection to that install is kept: same id, name, windows and aliases. A new token replaces the old one only
  after it proved itself; then the old one is revoked. If it cannot be saved it is revoked and the old one stays. An
  `org` invite never lowers full access.

"The same install" is `installId` (`install_id.rs`) or the process that answers, once it was proved as above; never the
data folder's path.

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

# Feed threads

A feed thread gives ONE agent ONE mail hub feed: it reads, posts, reacts and subscribes there without holding the org
mailbox. USER 2026-12-18 11:43:09Z m6c235f4eea03 (the idea), 2026-12-25 10:19:39Z m35573fb7bd41 "build it". Ticket
`feed-threads-bind-one-feed-to-one-agent-read-pos`. The feeds' own rules are in [hub feeds](../agents/hub-feeds.md),
the contact threads' in [hub threads](hub-threads.md). The hub is not changed and learns nothing new: it sees one org.

## 1. What is stored

`ot.hub_feed_links` (migration 0120): `feed_id`, `agent_id`, `granted_by`, `granted_at`, `ended_at`, `ended_why`; at most
one live row per feed and agent. Any number of agents per feed, and of feeds per agent. Keyed by row ids, so a rename or
a move changes nothing. Why a table of its own and not a row in `hub_thread_links`: that one is keyed by contact address
and thread name, feeds threads' status to the hub and routes mail; none of it fits a feed.

Everything else exists already, per agent: the subscription and its three flags (`hub_feed_agent_subs`), the read marks
(`hub_feed_marks`), the deliveries and the digests. So a feed thread never shares a read position, a flag or a delivery
with a mailbox holder. An agent that is both a holder and has the feed thread has one subscription, not two.

The org still holds one hub subscription per feed, while any agent is subscribed. Two old rules looked at that shared
subscription and now look at the MAILBOX's subscriptions only, so that a feed thread changes nothing for others:
- a weak link's reply (it comes while a holder is subscribed, and wakes when a holder's subscription wakes);
- what still waits for weak links when the last holder leaves (deleted, also when a feed thread keeps the org on).

## 2. What the agent may do, and where it is checked

`hub_feeds::Right` gets `Thread`, and a right is asked for a feed (`require(…, Some(feed), need)`). For one feed the order
is: mailbox holder, then feed thread, then weak link. A feed thread only adds rights: a weak link that also has one keeps
the feed's name and picture and the removal of any of the org's posts. Every existing check goes through it:

| | with a feed thread, on its feed | checked in |
| --- | --- | --- |
| read, long text, subscribers | yes | `require` Inspect (tool, `read`, `body`, `subscribers`) |
| files | yes | `require` Inspect at every fetch (`fetch_file`) |
| subscribe, own flags | yes, under the org's `references_only` limit | `require` Subscribe |
| post, reply, attach | yes, as the org's address | `require` Write (`post`, `send`) |
| react | yes | `require` React |
| remove a post | only its own | `remove`, by `hub_feed_sent` |
| make a feed, name or picture of the feed | no | tool and domain, refused |
| any other feed, search, outside mail | no | the same refusal whatever it names; no hub is asked |

The agent sees its feed threads beside its contact threads: in ORG STATE, the chart and its own state inspection, with
the feed's address and whether it is subscribed (coordinator m1a7e06fb1d58). The prompt's fixed part changes only when
the first one opens and the last one closes. A refusal for want of a right says that a feed thread is the way to get
one feed, and who may open it.

The last row keeps the existing rule that the right comes before the lookup (K41): a named feed is matched only against
the agent's own feed threads in the store. `list` shows only those.

Delivery reads the right again at three points, now per feed: when a page is taken in, when a digest is written, and
after a commit that found a lost right. Losing the mailbox ends the agent's subscriptions except on feeds it has a
thread with.

**References** (`wake_on_reference`, `references_only`) are per reader. A mention of the org's address counts for every
subscriber. A reply counts for the agent that wrote the post it answers when that agent has a feed thread, and does not
count for the holders; a reply to a holder's post does not count for the feed thread. So a holder's delivery is the
same with and without the feed thread.

## 3. Opening and closing

`orgtree_thread`, not `orgtree_feed`: opening gives an agent an outside reach, and that tool, its permission table and
its words already do that for contacts. `orgtree_feed` stays the agent's own tool for its feeds.

- `action=create feed=@feed:<hub>/<slug> agent=<name>` with optional `wake`, `wake_on_reference`, `references_only`.
  The feed must exist. The link and the subscription are written in one transaction; the agent starts at the feed's
  newest post, wakeful unless told otherwise. It may unsubscribe and stay able to read and post.
- `action=close feed=… agent=…` (or `revoke`, the same): ends the link, the subscription and what waits. A holder's own
  subscription stays. The agent's read marks and posts stay.
- `action=list` also returns `feed_threads`: all for the user, a top-level agent and a holder; else one's own and those
  of agents below.
- Who: `may_bind` as for contact threads (the user, a mailbox holder, a top-level agent, any superior of the agent). An
  agent may close its own, never open one for itself. A project can't have one (see section 6).
- The authority is checked before any hub is asked. Refused while the org mailbox is closed; closing works then too.
- The agent gets a quiet notice for both. The mailbox holders get none: a feed thread takes nothing away from them.

## 4. What happens when …

| | |
| --- | --- |
| retire, dissolve, delete | the link and the subscription end in that transaction |
| rehire | nothing comes back; open it again |
| rename, move, swap, another superior | kept; who may close it follows the tree |
| halt, freeze | kept; digests wait like mail |
| org mailbox closed, kill switch, Org Do not disturb | kept; deliveries wait, use is refused, as for holders |
| lockdown, a blocked sender | as for holders: such posts reach nobody as delivery |
| the org leaves the hub or it is unreachable | kept and shown as not connected; goes on when the hub is back. A hub removed from the org's list and added again is a new connection to Orgtree: opening the feed thread again replaces the old one |
| the feed is removed on the hub | the link and its subscription end, and the agent is told. The hub never reuses the name |
| the feed gets another name or picture | nothing: the address is the slug, which never changes |
| export, import, duplicate, template | never carried, like contact threads |
| engine restart | nothing: all of it is in the database |

**Several hubs.** A feed lives on one hub. The same slug on another hub is another feed with its own thread; a bare slug
that two hubs have is refused with both addresses. One hub reached at two addresses counts once (by hub id).

## 5. The agent's name on a post

Not sent. The hub's post has no field for it (`author_ref` stands for the address, not for a writer), and the user
decided that no agent identity leaves the org (feeds design 6.5). Inside Orgtree the post shows its agent, as today.

## 6. Left out, on purpose

A project as the one who handles a feed thread (each new post a job in its queue), and asking for a feed thread with
`action=request`. Both can be added later without changing what is stored.

## 7. Engine and desktop

`GET` org record, `org_inbox`:

- new array `feed_threads`: `{feed, hub, hub_id, slug, name, agent, opened_by, opened_at, connected, subscribed,
  wake, wake_on_reference, references_only, org_references_only}`; `feed` is the `@feed:` address, the four flags are
  null while not subscribed (`org_references_only` is always set). The array's presence says the engine knows feed
  threads.
- each entry of `feeds[].agents` gets `thread: true|false`.

`POST /api/orgs/{slug}/org_inbox/threads`: `{"action":"create"|"close","feed":"@feed:…","agent":"<name>"}` with the three
optional flags. Answer: `{"feed_thread": {…as above…}, "changed": true|false, "note": "…"}`; for `close`, `feed_thread`
is null. Refusals are `{detail}` with 400, 403, 404 or 409, as for contact threads.

`POST /api/orgs/{slug}/org_inbox/feeds` (subscribe, unsubscribe, choices) works for an agent with a feed thread as it
does for a holder. `may_subscribe` stays the holders: whoever is not in it needs a feed thread first.

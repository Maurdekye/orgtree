import './harness'
import { mountView } from './harness'
import test from 'node:test'
import assert from 'node:assert/strict'
import { MailMessage } from '../src/events/segments'
import type { RefWorld } from '../src/canvas/reflinks'

// A feed delivery mail in the transcript (ticket orgtree-transcript-feed-delivery-mail-gets-its-o; the user
// 2026-12-19 14:08Z "this needs special formatting" and "needs a link to the feed itself in its header", 14:10Z
// "this is very poorly formatted"; lead m64ab1be4f777 and its addendum). The texts below are written the way the
// engine writes them (engine domain/hub_feed_digests.rs `render`, `post_block`, `render_read`, `read_post_json`;
// tools/feed.rs `unread_unknown`). D1 and R1 are the two mails of the user's screenshots, with a made-up
// sender address.

const FEED = '@feed:5b9ba8a9/test-feed'
const D1 = `Feed #test-feed "test feed" (${FEED}) · 1 new post

— id p2054c27548b64775a5525af1fb605ce4 · team.77ded7 · 2026-12-19T14:08:24.592Z
here is a second test message in the feed

Older posts: orgtree_feed action=read feed=${FEED} cursor=c1.1.601.0.8`

// three posts: Markdown, the org's own post by its agent, a reply to the org's post that mentions the org, files
const D3 = `Feed #test-feed "test feed" (${FEED}) · 3 new posts

— id p7 · team.77ded7 · 2026-12-19T10:00:00Z
**Ship it** today:

- one
- two

— id p8 · acme.123abc · by scout (your org) · 2026-12-19T10:01:00Z
Done with plan.pdf
Files: plan.pdf (application/pdf, 1040 bytes, file a1); notes.txt (text/plain, 12 bytes, file a2)

— id p9 · team.77ded7 · 2026-12-19T10:02:00Z · reply to p8 (your org's post) · mentions your org
thanks @net:acme.123abc

Older posts: orgtree_feed action=read feed=${FEED} cursor=c1.1.601.0.6`

// more new posts than the digest shows: the newest 2 shown, 3 counted
const DMORE = `Feed #test-feed "test feed" (${FEED}) · 5 new posts, the newest 2 shown

— id p11 · team.77ded7 · 2026-12-19T11:00:00Z
four

— id p12 · team.77ded7 · 2026-12-19T11:01:00Z
five

3 more new posts are not shown and stay unread: orgtree_feed action=read feed=${FEED} cursor=c1.1.601.0.10 unread_only=true`

// references only (render_read): the read object as JSON, as in the user's second screenshot
const R1 = `Feed #test-feed "test feed" (${FEED}) · references only: 2 new posts up to the newest that references your org, as orgtree_feed action=read answers them:
{
  "feed": "${FEED}",
  "posts": [
    {
      "id": "p3b908cf2e39041fea6c0aba874570b33",
      "seq": 9,
      "from": "team.77ded7",
      "at": "2026-12-19T14:09:39.518Z",
      "body": "here is a third message",
      "read": false
    },
    {
      "id": "p7bdf082adc2a41509edb1ee2158a6108",
      "seq": 10,
      "from": "team.77ded7",
      "at": "2026-12-19T14:10:01.539Z",
      "body": "@net:acme.123abc here is a mention of you in the feed",
      "read": false,
      "reference": "mentions your org"
    }
  ],
  "more_unread": 0,
  "before_cursor": "c1.1.601.0.9"
}`

const R_MORE = R1.replace('"more_unread": 0', '"more_unread": 4')
  + `\n4 more unread behind this page: orgtree_feed action=read feed=${FEED} cursor=c1.1.601.0.9 unread_only=true`

const world: RefWorld = { org: 'acme', handles: new Set(['feed']),
  feed: (ref) => ref.id === 'test-feed' ? { outcome: 'ready', label: 'test feed', title: '#test-feed · Studio · Open feed', full: FEED }
    : ref.id === 'orgtree-test' ? { outcome: 'ready', label: 'Orgtree lab', title: '#orgtree-test · Studio · Open feed', full: '@feed:3c7d1e42/orgtree-test' }
    : { outcome: 'absent', title: 'no feed' } }

async function show(t: { after: (f: () => void) => void }, body: string, extra: Record<string, unknown> = {}) {
  const opened: string[] = []
  const v = await mountView(<MailMessage row={{ id: 'm1', from: FEED, kind: 'feed', at: '2026-12-19T14:08:25Z', body, notice: false, ...extra }}
    profile="operator" slug="acme" nid="scout" world={world} onOpen={r => opened.push(r.token)} />, h => h)
  t.after(() => v.unmount())
  return { el: v.el, text: v.el.textContent ?? '', opened }
}

function card(el: Element) {
  const head = el.querySelector('header.turn-mail-head')
  assert.ok(head, 'the mail card has its header')
  const chip = head.querySelector('button.feed-chip')
  assert.ok(chip, 'the header holds the feed chip as a link')
  return { head, chip: chip as HTMLButtonElement, posts: [...el.querySelectorAll('.feed-digest-post')] }
}

function noMachinery(text: string) {
  assert.doesNotMatch(text, /— id |\bp[0-9a-f]{8,}|\bp\d+\b/, 'no post ids')
  assert.doesNotMatch(text, /\d{4}-\d\d-\d\dT\d\d:\d\d/, 'no ISO times')
  assert.doesNotMatch(text, /Older posts:|orgtree_feed|cursor=|unread_only/, 'no tool lines')
  assert.doesNotMatch(text, /[{}]|"seq"|before_cursor|"read"/, 'no JSON')
}

test('the user\'s one-post digest: the feed chip in the header opens the feed, one post block, nothing of the machinery', async t => {
  const { el, text, opened } = await show(t, D1)
  const { head, chip, posts } = card(el)
  assert.match(head.textContent ?? '', /1 new post/)
  assert.doesNotMatch(head.textContent ?? '', /@feed:5b9ba8a9\/test-feed/, 'the chip stands in for the raw address')
  assert.equal(head.querySelector('[title="' + FEED + '"]') !== null, true, 'the full address is in a tooltip')
  chip.click()
  assert.deepEqual(opened, [FEED], 'the chip opens the feed')
  assert.equal(posts.length, 1)
  assert.match(posts[0].textContent ?? '', /team\.77ded7/, 'the author')
  assert.match(posts[0].textContent ?? '', /here is a second test message in the feed/)
  assert.ok(posts[0].querySelector('time'), 'the post\'s local time')
  noMachinery(text)
  assert.doesNotMatch(text, /not shown/, 'a plain "Older posts" line names no unread posts')
})

test('three posts: Markdown drawn, the org\'s agent named, files by name, the reference tagged', async t => {
  const { el, text } = await show(t, D3)
  const { head, posts } = card(el)
  assert.match(head.textContent ?? '', /3 new posts/)
  assert.equal(posts.length, 3)
  assert.ok(posts[0].querySelector('strong'), 'bold')
  assert.equal(posts[0].querySelectorAll('li').length, 2, 'the list')
  assert.match(posts[1].textContent ?? '', /scout/)
  assert.match(posts[1].textContent ?? '', /plan\.pdf/)
  assert.match(posts[1].textContent ?? '', /notes\.txt/)
  assert.doesNotMatch(posts[1].textContent ?? '', /Files:/, 'the files are a list, not the line')
  const tags = [...posts[2].querySelectorAll('.feed-digest-reason')].map(x => x.textContent)
  assert.deepEqual(tags, ["replies to your org's post", 'mentions your org'])
  noMachinery(text)
})

test('posts the digest only counts are named in words', async t => {
  const { el, text } = await show(t, DMORE)
  const { head, posts } = card(el)
  assert.match(head.textContent ?? '', /5 new posts/)
  assert.equal(posts.length, 2)
  assert.match(text, /3 more new posts are not shown; they stay unread\./)
  noMachinery(text)
})

test('a quiet notice gets the same card', async t => {
  const { el, text } = await show(t, D1, { notice: true })
  const { posts } = card(el)
  assert.equal(posts.length, 1)
  assert.match(text, /no reply expected/)
  noMachinery(text)
})

test('references only: the JSON becomes post blocks, the referencing post tagged, no JSON shown', async t => {
  const { el, text } = await show(t, R1)
  const { head, posts } = card(el)
  assert.match(head.textContent ?? '', /2 new posts · references only/)
  assert.equal(posts.length, 2)
  assert.match(posts[0].textContent ?? '', /here is a third message/)
  assert.equal(posts[0].querySelectorAll('.feed-digest-reason').length, 0)
  assert.deepEqual([...posts[1].querySelectorAll('.feed-digest-reason')].map(x => x.textContent), ['mentions your org'])
  noMachinery(text)
  const more = await show(t, R_MORE)
  assert.match(more.text, /4 older unread posts are not shown\./)
  noMachinery(more.text)
})

test('fail open: a digest with a line the card does not know, or JSON that does not parse, renders as its text', async t => {
  // (a line after a blank line inside a post is the post's own text, so the unknown part goes in a head line)
  const odd = D1.replace(' · team.77ded7 · ', ' · team.77ded7 · edited · ')
  for (const body of [odd, D1.replace('· 1 new post', '· 2 new posts'), R1.replace('"posts": [', '"posts": [[')]) {
    const { el, text } = await show(t, body)
    assert.equal(el.querySelectorAll('.feed-digest-post').length, 0, 'no half card')
    assert.match(text, /orgtree_feed|"seq"|— id /, 'the raw text, as before')
  }
})

// The four real deliveries (feed-deliveries-20261219.json: the engine's text, with every identifier replaced by a made-up
// one of the same shape). Each is a card with its count, author and tags, and none of the machinery.
declare const __SRC_DIR__: string
test('the four real deliveries of 2026-12-19 draw as cards', async t => {
  const { readFileSync } = await import('node:fs')
  const path = await import('node:path')
  const real = JSON.parse(readFileSync(path.join(__SRC_DIR__, '..', 'tests', 'feed-deliveries-20261219.json'), 'utf8')).mails as Record<string, { body: string }>
  const want: Record<string, { head: RegExp; posts: number; tags: string[][]; texts: RegExp[] }> = {
    '1-wakeful': { head: /1 new post/, posts: 1, tags: [[]], texts: [/here is a second test message in the feed/] },
    '2-refsonly-mention': { head: /2 new posts · references only/, posts: 2, tags: [[], ['mentions your org']], texts: [/here is a third message/, /here is a mention of you in the feed/] },
    '3-refsonly-reply': { head: /2 new posts · references only/, posts: 2, tags: [[], ["replies to your org's post"]], texts: [/here is another non-waking message/, /here is a reply to you/] },
    '4-wakeful': { head: /1 new post/, posts: 1, tags: [[]], texts: [/message me directly \(not here\) when you get this/] },
  }
  assert.deepEqual(Object.keys(real).sort(), Object.keys(want).sort())
  for (const [name, w] of Object.entries(want)) {
    const { el, text } = await show(t, real[name].body)
    const { head, posts } = card(el)
    assert.match(head.textContent ?? '', w.head, name)
    assert.equal(posts.length, w.posts, name)
    posts.forEach((p, i) => {
      assert.match(p.textContent ?? '', /riverbank\.4a2f9c/, `${name}: the author`)
      assert.match(p.textContent ?? '', w.texts[i], name)
      assert.deepEqual([...p.querySelectorAll('.feed-digest-reason')].map(x => x.textContent), w.tags[i], `${name}: tags`)
    })
    noMachinery(text)
  }
})

import './harness'
import test from 'node:test'
import assert from 'node:assert/strict'
import { feedDigestBrief, notShownWords, parseFeedDigest } from '../src/canvas/feeddigest'

// Every line shape the engine's digest writers can emit (engine domain/hub_feed_digests.rs `render`, `post_block`,
// `render_read`, `read_post_json`; tools/feed.rs `unread_unknown`), and the fail-open rule: anything else is null.
const F = '@feed:96f6f426/shop-app'
const head = (rest: string, name = ' "Shop app"') => `Feed #shop-app${name} (${F}) · ${rest}`
const older = `Older posts: orgtree_feed action=read feed=${F} cursor=c1.2.3.0.4`

test('the digest: a post without a name, an agent not recorded, a reply not to the org, long and cut posts', () => {
  const d = parseFeedDigest([head('3 new posts', ''), '',
    `— id p1 · acme.1 · agent not recorded (your org) · 2026-12-19T10:00:00.5Z · reply to p0`, 'first', '',
    `— id p2 · team.2 · 2026-12-19T10:01:00Z`, 'start of a long one',
    `[long post, 9000 bytes in all: orgtree_feed action=fetch feed=${F} post=p2 saves its whole text]`, '',
    `— id p3 · team.2 · 2026-12-19T10:02:00Z`, 'line one', '', 'line three after a blank line',
    `[cut at 4 KB: orgtree_feed action=read feed=${F} shows it whole]`, '', older].join('\n'))
  assert.ok(d)
  assert.equal(d.name, null)
  assert.deepEqual(d.posts.map(p => [p.ours, p.agent ?? null, p.reply, p.reasons, p.partial]),
    [[true, null, true, [], null], [false, null, false, [], 'long'], [false, null, false, [], 'cut']])
  assert.equal(d.posts[2].body, 'line one\n\nline three after a blank line', 'a blank line inside a post stays in it')
  assert.equal(d.notShown, 0)
  assert.equal(notShownWords(d), null)
})

test('the digest: one post counted, and every post only counted', () => {
  const one = parseFeedDigest([head('2 new posts, the newest 1 shown'), '', `— id p9 · team.2 · 2026-12-19T10:00:00Z`, 'x', '',
    `1 more new post is not shown and stays unread: orgtree_feed action=read feed=${F} cursor=c1 unread_only=true`.replace('stays', 'stay')].join('\n'))
  assert.ok(one)
  assert.equal(one.notShown, 1)
  assert.equal(notShownWords(one), '1 more new post is not shown; it stays unread.')
  const none = parseFeedDigest([head('4 new posts'), '', `4 more new posts are not shown and stay unread: orgtree_feed action=read feed=${F} cursor=c1 unread_only=true`].join('\n'))
  assert.ok(none)
  assert.equal(none.posts.length, 0)
  assert.equal(none.notShown, 4)
})

test('the read form: files, reactions, the org\'s post, a reply reason, an unknown unread count', () => {
  const obj = { feed: F, posts: [
    { id: 'p1', seq: 1, from: 'acme.1', at: '2026-12-19T10:00:00Z', by: 'scout', body: 'ours', files: [{ id: 'a1', name: 'a.png', mime: 'image/png', bytes: 10 }],
      reactions: [{ emoji: '👍', count: 2, actors: ['x', 'y'] }], read: false },
    { id: 'p2', seq: 2, from: 'team.2', at: '2026-12-19T10:01:00Z', reply_to: 'p1', body: 'hi', mention_note: 'Orgtree: @feed:star-hub/shop-app may be on a different hub.', read: false, reference: "reply to p1 (your org's post); mentions your org" },
  ], more_unread: null, before_cursor: 'c1' }
  const text = `${head('references only: 2 new posts up to the newest that references your org, as orgtree_feed action=read answers them:')}\n${JSON.stringify(obj, null, 2)}\n`
    + `An unread count of null is not known until you read that feed: orgtree_feed action=read feed=${F} unread_only=true`
  const d = parseFeedDigest(text)
  assert.ok(d)
  assert.equal(d.form, 'read')
  assert.deepEqual(d.posts[0].files, [{ name: 'a.png', mime: 'image/png', bytes: 10 }])
  assert.deepEqual(d.posts[0].reactions, [{ emoji: '👍', count: 2 }])
  assert.equal(d.posts[0].agent, 'scout')
  assert.deepEqual(d.posts[1].reasons, ["replies to your org's post", 'mentions your org'])
  assert.equal(d.notShown, null)
  assert.equal(notShownWords(d), 'The number of older unread posts is not known yet.')
  const held = { feed: F, posts: [{ id: 'p1', seq: 1, from: 'team.2', at: '2026-12-19T10:00:00Z', body: 'x', read: false }], more_unread: 0 }
  assert.ok(parseFeedDigest(`${head('references only: 1 new post held for you, as orgtree_feed action=read answers them:')}\n${JSON.stringify(held, null, 2)}`))
})

test('fail open: anything the parser does not understand completely is null', () => {
  const good = [head('1 new post'), '', `— id p1 · team.2 · 2026-12-19T10:00:00Z`, 'x', '', older].join('\n')
  assert.ok(parseFeedDigest(good))
  const obj = { feed: F, posts: [{ id: 'p1', seq: 1, from: 'team.2', at: '2026-12-19T10:00:00Z', body: 'x', read: false }], more_unread: 0 }
  const read = (o: unknown, what = '1 new post held for you') => `${head(`references only: ${what}, as orgtree_feed action=read answers them:`)}\n${JSON.stringify(o, null, 2)}`
  for (const bad of [
    good.replace('Feed #', 'Feeds #'),
    good.replace(' · team.2 · ', ' · team.2 · surprise · '),
    good.replace('2026-12-19T10:00:00Z', 'yesterday'),
    good.replace(older, 'Older posts: orgtree_feed action=read feed=@feed:96f6f426/other cursor=c1'),
    good.replace('1 new post', '2 new posts'),
    good + '\nmore',
    read({ ...obj, posts: [{ ...obj.posts[0], extra: 1 }] }),
    read({ ...obj, posts: [{ ...obj.posts[0], reference: 'reply to p1' }] }),
    read({ ...obj, posts: [] }),
    read({ ...obj, feed: '@feed:96f6f426/other' }),
    read(obj, '1 new post that references your org'),
    read({ ...obj, more_unread: 3, before_cursor: 'c1' }),
    read(obj) + '\ntrailing',
  ]) assert.equal(parseFeedDigest(bad), null, bad.slice(-120))
})

test('a mail list\'s preview: the count and the newest post\'s text; raw for anything else', () => {
  const two = [head('2 new posts'), '', `— id p1 · team.2 · 2026-12-19T10:00:00Z`, 'older', '', `— id p2 · team.2 · 2026-12-19T10:01:00Z`, 'newest', '', older].join('\n')
  assert.equal(feedDigestBrief(two), '2 new posts · newest')
  assert.equal(feedDigestBrief('hello'), null)
})

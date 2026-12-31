// passagequotes.test.tsx — a reply to a selected passage looks like a normal reply (docket
// orgtree-a-better-looking-preview-when-you-reply-t; USER 2026-12-31 "Build it as shown"): a small quote that names its source
// in plain words, one block for several passages, no internal part names, no surrounding text on screen.
import { flush, inAct, mountView } from './harness'
import test from 'node:test'
import type { TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import path from 'node:path'
import { SelectionDrafts } from '../src/canvas/selectionpreview'
import { ReplyPreview, ReplySourceProvider } from '../src/canvas/replypreview'
import { indexReplySources, ReplySourceContent } from '../src/canvas/replysource'
import { MailReplyPreview } from '../src/canvas/mailreply'
import { displayReplyWire, replyWire, selectionReplyContext } from '../src/eventReply'
import type { SelectionDraft, SourceIdentity } from '../src/replySelection'

declare const __SRC_DIR__: string
const TITLE = 'Proposed scope'
const snap = (part: string, excerpt: string) => ({ version: 1 as const, selector: { part, projection: 'source-v1' as const,
  unit: 'unicode-scalar' as const, expected_sha256: 'a'.repeat(64), start: 3, end: 9 + excerpt.length }, revision: 1, excerpt,
  prefix: 'before it ', suffix: ' after it', state: 'exact' as const })
const draft = (target: SourceIdentity, part: string, excerpt: string, sender?: string): SelectionDraft => {
  const snapshot = snap(part, excerpt)
  return { target, selection: snapshot.selector, snapshot, ...(sender ? { sender } : {}) }
}
const doc = { kind: 'document' as const, org: 'demo', id: 'scope' }
const event = (eventId: string) => ({ source_event_ref: { org: 'demo', agent: 'design', generation: 1, eventId } })

/** presentation and ticket titles, and what the source check answers */
function server(t: TestContext, state = 'exact') {
  const prior = globalThis.fetch
  globalThis.fetch = (async (input: RequestInfo | URL) => {
    const url = String(input)
    const json = (body: unknown) => new Response(JSON.stringify(body), { status: 200, headers: { 'Content-Type': 'application/json' } })
    if (url.includes('/reply-source')) return json({ text: 'x', sha256: 'b', revision: 2, projection: 'source-v1', unit: 'unicode-scalar',
      offset: 0, next_offset: null, total_scalars: 1, location: { state, ...(state === 'exact' ? { start: 0, end: 1 } : {}) } })
    if (/work-item/.test(url)) return json({ references: [{ slug: 'sound', title: 'Sound for level one', status: 'open' }] })
    if (/document/.test(url)) return json({ id: 'scope', title: TITLE, body: '', documents: [{ id: 'scope', title: TITLE }] })
    return json({})
  }) as typeof fetch
  t.after(() => { globalThis.fetch = prior })
}
async function mount(t: TestContext, node: React.ReactNode) {
  const view = await mountView(<>{node}</>, el => el)
  t.after(() => view.unmount())
  await inAct(async () => { await flush(12) })
  return view.el
}
const noInternals = (text: string) => assert.doesNotMatch(text,
  /document\.body|mail\.body|work_item|tool\.result|Selection ·|Nearby context|Captured excerpt|before it|after it/)
const button = (el: HTMLElement, text: string) => [...el.querySelectorAll('button')].find(b => b.textContent === text)

test('one passage: names the presentation, shows only the passage, one small remove and no Clear all', async t => {
  server(t)
  let removed = -1
  const el = await mount(t, <SelectionDrafts selections={[draft(doc, 'document.body', 'Level **packs**')]} onRemove={i => { removed = i }} onClear={() => {}} />)
  const frames = el.querySelectorAll('.reply-preview')
  assert.equal(frames.length, 1)
  assert.equal(frames[0]!.querySelector('.reply-preview-head > span')?.textContent, `Quoted from ${TITLE}`)
  assert.equal(el.querySelector('.selection-excerpt')?.textContent, 'Level packs', 'the words, without Markdown marks')
  noInternals(el.textContent!)
  assert.doesNotMatch(el.textContent!, /Clear all|Cancel all/)
  await inAct(() => el.querySelector<HTMLButtonElement>('button[aria-label="Remove reply"]')!.click())
  assert.equal(removed, 0)
})

const NAMES: [string, SelectionDraft, string][] = [
  ['an agent mail', draft({ kind: 'mail', org: 'demo', id: 'm1' }, 'mail.body', 'a', 'design'), 'design’s message'],
  ['a mail of the user', draft({ kind: 'mail', org: 'demo', id: 'm2' }, 'mail.body', 'a', 'user'), '@user’s message'],
  ['a mail of unknown author', draft({ kind: 'mail', org: 'demo', id: 'm3' }, 'mail.body', 'a'), 'a message'],
  ['an agent answer', draft(event('e4'), 'text', 'a', 'design'), 'design’s message'],
  ['chat text of unknown author', draft(event('e4'), 'text', 'a'), 'design’s chat'],
  ['a thought', draft(event('e4'), 'thinking', 'a'), 'design’s thoughts'],
  ['a tool result', draft(event('e4'), 'tool.result', 'a'), 'design’s tool details'],
  ['a ticket', draft({ kind: 'work_item', org: 'demo', slug: 'sound' }, 'work_item.objective', 'a'), 'ticket “Sound for level one”'],
]
for (const [what, selection, name] of NAMES) test(`the heading names ${what} in plain words`, async t => {
  server(t)
  const el = await mount(t, <SelectionDrafts selections={[selection]} onRemove={() => {}} onClear={() => {}} />)
  assert.equal(el.querySelector('.reply-preview-head > span')?.textContent, `Quoted from ${name}`)
})

test('several passages share one block: a line and a remove each, Clear all, and the source once when it is the same', async t => {
  server(t)
  const removed: number[] = []; let cleared = 0
  const el = await mount(t, <SelectionDrafts selections={[draft(doc, 'document.body', 'one'), draft(doc, 'document.body', 'second')]}
    onRemove={i => removed.push(i)} onClear={() => { cleared++ }} />)
  assert.equal(el.querySelectorAll('.reply-preview').length, 1)
  assert.equal(el.querySelector('.reply-preview-head > span')!.textContent, `2 passages quoted from ${TITLE}`)
  assert.deepEqual([...el.querySelectorAll('.selection-excerpt')].map(e => e.textContent), ['one', 'second'])
  assert.equal(el.querySelectorAll('.passage-source').length, 0, 'the lines do not repeat the source')
  await inAct(() => el.querySelectorAll<HTMLButtonElement>('button[aria-label="Remove passage"]')[1]!.click())
  assert.deepEqual(removed, [1])
  await inAct(() => button(el, 'Clear all')!.click())
  assert.equal(cleared, 1)
})

test('passages from different places name each source; from four on the first two show and the rest open', async t => {
  server(t)
  const el = await mount(t, <SelectionDrafts onRemove={() => {}} onClear={() => {}} selections={[draft(doc, 'document.body', 'one'),
    draft({ kind: 'mail', org: 'demo', id: 'm1' }, 'mail.body', 'two', 'design'), draft(event('e4'), 'text', 'three'), draft(doc, 'document.body', 'fourth')]} />)
  assert.equal(el.querySelector('.reply-preview-head > span')!.textContent, '4 quoted passages')
  assert.deepEqual([...el.querySelectorAll('.passage-source')].map(e => e.textContent), [TITLE, 'design’s message'])
  await inAct(() => button(el, 'and 2 more')!.click())
  assert.equal(el.querySelectorAll('.selection-excerpt').length, 4)
})

test('a click checks the source; a line appears only when the passage cannot be shown as it was', async t => {
  server(t, 'changed')
  const el = await mount(t, <SelectionDrafts selections={[draft(doc, 'document.body', 'one')]} onRemove={() => {}} onClear={() => {}} />)
  assert.equal(el.querySelector('[role="status"]')?.textContent ?? '', '')
  await inAct(async () => { el.querySelector<HTMLElement>('.reply-preview')!.click(); await flush(8) })
  assert.equal(el.querySelector('[role="status"]')?.textContent, 'This text has changed since it was quoted.')
})

test('a check that fails says so, not that the original is gone; a missing original does', async t => {
  server(t, 'unavailable')
  const el = await mount(t, <SelectionDrafts selections={[draft(doc, 'document.body', 'one')]} onRemove={() => {}} onClear={() => {}} />)
  const check = () => inAct(async () => { el.querySelector<HTMLElement>('.reply-preview')!.click(); await flush(8) })
  await check()
  assert.equal(el.querySelector('[role="status"]')?.textContent, 'The original is no longer available.')
  const answering = globalThis.fetch
  globalThis.fetch = (async () => { throw new TypeError('no engine') }) as typeof fetch
  await check()
  assert.equal(el.querySelector('[role="status"]')?.textContent, 'Couldn’t check the original. Try again.')
  globalThis.fetch = answering
})

test('a quoted code block and an opened list show their own lines, not "[code]" or one long line', async t => {
  server(t)
  const text = 'Do both:\n\n- first\n- second\n\n```\nnpm test\n```'
  const el = await mount(t, <SelectionDrafts selections={[draft(doc, 'document.body', text)]} onRemove={() => {}} onClear={() => {}} />)
  assert.equal(el.querySelector('.selection-excerpt')?.textContent, 'Do both:\n\n• first\n• second\n\nnpm test')
})

test('a passage found where it was opens, with no line', async t => {
  server(t)
  let opened = 0
  const world = { org: 'demo', handles: new Set(['doc']), docs: new Map([['scope', TITLE]]) } as never
  const el = await mount(t, <MailReplyPreview org="demo" world={world} onOpen={() => { opened++ }}
    row={{ reply_to: { kind: 'document', org: 'demo', id: 'scope', from: 'design', at: '', gist: 'one', selection: snap('document.body', 'one') } }} />)
  await inAct(async () => { el.querySelector<HTMLElement>('.reply-preview')!.click(); await flush(8) })
  assert.equal(opened, 1)
  assert.equal(el.querySelector('[role="status"]')?.textContent ?? '', '')
})

test('after sending: the same quote without a remove, several in one block, whole messages apart', async t => {
  server(t)
  const stored = (id: string, excerpt: string) => ({ kind: 'mail', org: 'demo', box: 'user', id, from: 'design', at: '', gist: excerpt, selection: snap('mail.body', excerpt) })
  const el = await mount(t, <MailReplyPreview org="demo" row={{ replies: [stored('m1', 'one'),
    { kind: 'mail', id: 'm9', from: 'writer', at: '', gist: 'whole message' }, stored('m1', 'second')] }} />)
  const frames = [...el.querySelectorAll('.reply-preview')]
  assert.equal(frames.length, 2)
  assert.match(frames[0]!.textContent!, /In reply to writer.*whole message/)
  assert.match(frames[1]!.textContent!, /^2 passages quoted from design’s message/)
  assert.equal(frames[1]!.querySelectorAll('button[aria-label^="Remove"]').length, 0)
  assert.doesNotMatch(el.textContent!, /Clear all/)
  noInternals(el.textContent!)
})

test('a transcript passage takes its author from the loaded message, and what is sent does not change', async t => {
  server(t)
  const d = draft(event('e4'), 'text', 'one', 'design')
  const reply = selectionReplyContext(d, { org: 'demo', agent: 'design', generation: 1, eventId: '' })
  assert.deepEqual(replyWire(reply), { target: d.target, selection: d.snapshot.selector })
  assert.equal((displayReplyWire(reply) as { sender?: string }).sender, 'design', 'the row shown while sending names the author too')
  const sources = indexReplySources({ messages: [{ role: 'assistant', event_id: 'e4', text: 'one two', ts: '2026-12-31T10:00:00Z' }] })
  const { sender: _sender, ...unnamed } = reply
  const el = await mount(t, <ReplySourceProvider value={r => <ReplySourceContent source={sources.get(r.eventId)!} slug="demo" nid="design" profile="operator" />}>
    <ReplyPreview reply={unnamed} available onLocate={() => {}} /></ReplySourceProvider>)
  assert.equal(el.querySelector('.reply-preview-head > span')?.textContent, 'Quoted from design’s message')
})

test('the remove control is the same small × on normal replies and quotes; the text links are links', () => {
  const css = readFileSync(path.join(__SRC_DIR__, 'styles.css'), 'utf8')
  const rule = (selector: string) => { const at = css.search(new RegExp('^' + selector.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'), 'm')); return at < 0 ? '' : css.slice(at).match(/\{([^}]*)\}/)?.[1] ?? '' }
  const remove = rule('.reply-preview.reply-preview > .reply-preview-head > button[aria-label="Remove reply"]')
  assert.match(remove, /border:\s*0/); assert.match(remove, /background:\s*transparent/); assert.match(remove, /min-height:\s*0/)
  const link = rule('button.reply-disclosure.reply-disclosure.reply-disclosure')
  assert.match(link, /border:\s*0/); assert.match(link, /text-decoration:\s*underline/)
})

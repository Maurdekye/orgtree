// presentationmarkallread.test.tsx — Presentations panel "Mark all read"
// (@ticket:orgtree/presentations-panel-add-a-mark-all-read-button).
//
// Reuses the Inbox "Mark all read" button placement (<div className="row"><button>),
// label, hidden-when-all-read visibility, error toast, and existing docviewed.ts
// + POST /api/orgs/{slug}/documents/viewed persistence/sync path.
//
// Run: node apps/desktop/renderer/tests/run.mjs presentationmarkallread

import { advance, flush, inAct, mountView, realClock, useFakeClock } from './harness'
import test from 'node:test'
import assert from 'node:assert/strict'
import { AgentGalleryView, DocGalleryModal, openingPresentation } from '../src/canvas/gallery'
import { PresentationCard } from '../src/canvas/docs'
import { docUnread } from '../src/canvas/docviewed'
import { RefProse, useRefRoutes } from '../src/canvas/reflinks'
import { RefMdBody } from '../src/canvas/refmd'
import { md } from '../src/canvas/shared'
import { canvasAttractRoutes } from '../src/attract/canvas'
import type { DocRow } from '../src/api'
import type { CanvasNode } from '../src/canvas/shared'

const T0 = '2026-10-18T10:00:00.000Z'
const T1 = '2026-10-19T10:00:00.000Z'
const T2 = '2026-10-19T11:00:00.000Z'
const T3 = '2026-10-19T12:00:00.000Z'
const T4 = '2026-10-19T13:00:00.000Z'
const noop = () => {}

const ok = (body: unknown, status = 200) =>
  new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } })

const makeRow = (id: string, title: string, at: string, viewed_at: string | null, over: Partial<DocRow> = {}): DocRow => ({
  id, node: 'writer', title, at, viewed_at, format: 'markdown', bytes: 120, evicted: false,
  node_state: 'live', tier: 'sol', presented_by: 'writer', presenter_tier: 'sol', ...over,
})

const markButton = (el: Element): HTMLButtonElement | undefined =>
  [...el.querySelectorAll<HTMLButtonElement>('button')].find(b => b.textContent === 'Mark all read')

function RefProbe({ slug, text, markdown = false }: { slug: string; text: string; markdown?: boolean }) {
  const routes = useRefRoutes(slug, new Map([['writer', { kind: 'agent', title: 'writer', state: 'live' }]]), { onOpenDoc: noop })
  return markdown
    ? <RefMdBody className="md" html={md(text)} world={routes.world} onOpen={routes.onOpen} />
    : <RefProse text={text} world={routes.world} onOpen={routes.onOpen} />
}

test('§1 DocGalleryModal: "Mark all read" clears unread & modified rows, @doc links, desk cards, attract docs, and hides itself', async t => {
  useFakeClock()
  const savedFetch = globalThis.fetch
  const slug = 'pres-mark-all-e2e'
  const rows: DocRow[] = [
    makeRow('read-doc', 'Already read', T3, T3),
    makeRow('modified-doc', 'Modified doc', T3, T0, { format: 'html' }),
    makeRow('still-unread', 'Still unread', T2, null),
    makeRow('oldest-unread', 'Oldest unread', T1, null),
  ]
  const viewedPosts: { id: string; at: string }[][] = []
  globalThis.fetch = (async (input, init) => {
    const url = new URL(String(input), 'http://fixture')
    if (url.pathname.endsWith('/documents/viewed')) {
      const body = JSON.parse(String(init?.body ?? '{}')) as { marks?: { id: string; at: string }[] }
      const marks = body.marks ?? []
      viewedPosts.push(marks)
      for (const m of marks) {
        const hit = rows.find(r => r.id === m.id)
        if (hit && (!hit.viewed_at || hit.viewed_at < m.at)) hit.viewed_at = m.at
      }
      return ok({ ok: true })
    }
    const refsParam = url.searchParams.get('refs')
    if (refsParam !== null) {
      const asked = refsParam.split(',').filter(Boolean)
      const refs = asked.flatMap(ref => {
        const r = rows.find(d => d.id === ref)
        return r ? [{ ref, id: r.id, title: r.title, format: r.format, at: r.at, viewed_at: r.viewed_at }] : []
      })
      return ok({ refs })
    }
    const id = url.pathname.match(/\/documents\/([^/]+)$/)?.[1]
    if (id) {
      const r = rows.find(d => d.id === id)
      return r ? ok({ ...r, body: '# Body ' + id }) : ok({ detail: 'not found' }, 404)
    }
    if (url.pathname.endsWith('/documents')) {
      return ok({ documents: rows, total: rows.length, offset: 0, next_offset: null })
    }
    if (url.pathname.endsWith('/work-items-view')) {
      return ok({ items: [] })
    }
    return ok({})
  }) as typeof fetch

  const toasts: string[][] = []
  const mentionText = `Check @doc:${slug}/still-unread, @doc:${slug}/modified-doc and @doc:${slug}/read-doc.`
  const view = await mountView(<>
    <DocGalleryModal slug={slug} toast={m => toasts.push(m)} close={noop} />
    <div className="ref-react"><RefProbe slug={slug} text={mentionText} /></div>
    <div className="ref-md"><RefProbe slug={slug} text={mentionText} markdown /></div>
    <PresentationCard slug={slug} doc={rows[2]!} className="doc-badge" onOpen={noop}>Still unread</PresentationCard>
    <PresentationCard slug={slug} doc={rows[1]!} className="doc-chip" compact onOpen={noop}>Modified</PresentationCard>
    <PresentationCard slug={slug} doc={rows[1]!} className="presentation-chat-card" onOpen={noop}>Modified doc</PresentationCard>
  </>, el => el)
  t.after(async () => {
    await view.unmount()
    globalThis.fetch = savedFetch
    localStorage.removeItem('orgtree-docs-viewed-' + slug)
    realClock()
  })
  await inAct(async () => { await flush(15) })

  // Before click: oldest-unread was auto-opened and read, while still-unread and modified-doc remain flagged.
  const btn = markButton(view.el)
  assert.ok(btn, '"Mark all read" button is rendered while unread or modified items exist')
  assert.equal(btn.closest('.row')?.querySelectorAll('button').length, 1, 'same Inbox footer .row placement (sole button)')
  assert.equal(btn.querySelector('svg'), null, 'no new icon on Mark all read button')
  assert.equal(view.el.querySelectorAll('.doc-gallery-row.unread').length, 2, 'two rows flagged before click')
  assert.equal(view.el.querySelectorAll('.ref-react .ref-flare').length, 2, 'React @doc links flare before click')
  assert.equal(view.el.querySelectorAll('.ref-md .ref-flare').length, 2, 'Markdown @doc links flare before click')
  assert.equal(view.el.querySelectorAll('.doc-badge.doc-new').length, 1, 'desk badge flares unread before click')
  assert.equal(view.el.querySelectorAll('.doc-chip.doc-updated').length, 1, 'canvas chip flares modified before click')
  assert.equal(view.el.querySelectorAll('.presentation-chat-card.doc-updated').length, 1, 'chat card flares modified before click')

  const map = new Map<string, CanvasNode>([
    ['writer', {
      id: 'writer', title: 'writer', kind: 'agent', tier: 'sol', state: 'live', busy: false,
      documents: rows.map(r => ({ id: r.id, title: r.title, at: r.at, viewed_at: r.viewed_at, format: r.format })),
    } as unknown as CanvasNode],
  ])
  const attract = canvasAttractRoutes(() => ({
    enabled: true, slug, tree: { user_inbox_count: 0 } as never, map,
    pinnedIds: () => new Set(), goToAgent: noop, fitAll: noop, openDoc: noop,
    readerIds: () => [], closeReader: noop,
  }))
  const beforeAttract = await attract.collect(0)
  assert.deepEqual(beforeAttract.docs.map(d => d.id).sort(), ['modified-doc', 'still-unread'], 'attract collects unread/modified docs before click')

  viewedPosts.length = 0
  await inAct(async () => { btn.click(); await flush(15) })

  // One batch POST carrying both remaining unread/modified docs at their current versions.
  assert.equal(viewedPosts.length, 1, 'single batch POST to /documents/viewed')
  assert.deepEqual(
    [...viewedPosts[0]!].sort((a, b) => a.id.localeCompare(b.id)),
    [{ id: 'modified-doc', at: T3 }, { id: 'still-unread', at: T2 }],
    'batch marks only unread/modified docs at their current version',
  )
  assert.equal(toasts.length, 0, 'no error toast on success')

  // All flares cleared everywhere, and button + footer row gone.
  assert.equal(view.el.querySelectorAll('.doc-gallery-row.unread').length, 0, 'no unread gallery rows after click')
  assert.equal(view.el.querySelectorAll('.doc-gallery-row[data-doc-unread]').length, 0, 'no data-doc-unread rows after click')
  assert.equal(view.el.querySelectorAll('.ref-react .ref-flare').length, 0, 'no React @doc flares after click')
  assert.equal(view.el.querySelectorAll('.ref-md .ref-flare').length, 0, 'no Markdown @doc flares after click')
  assert.equal(view.el.querySelectorAll('.doc-badge[data-doc-unread], .doc-chip[data-doc-unread], .presentation-chat-card[data-doc-unread]').length, 0, 'no desk/chat/canvas presentation card flares after click')
  assert.equal(markButton(view.el), undefined, 'button hides when nothing is unread or modified')
  assert.equal([...view.el.querySelectorAll('.row')].filter(r => r.children.length === 0).length, 0, 'no empty .row footer left behind')

  // Attract and opening focus no longer see unread presentations.
  const afterAttract = await attract.collect(0)
  assert.deepEqual(afterAttract.docs, [], 'attract collects zero unread docs after click')
  assert.equal(openingPresentation(slug, rows, 'read-doc'), 'read-doc', 'opening falls back to remembered read doc, not cleared ones')

  // Persisted in localStorage at current version, so a later replacement flares modified again.
  const saved = JSON.parse(localStorage.getItem('orgtree-docs-viewed-' + slug) ?? '{}') as Record<string, string>
  assert.equal(saved['still-unread'], T2)
  assert.equal(saved['modified-doc'], T3)
  assert.equal(docUnread(slug, 'modified-doc', T4, T3), 'updated', 'a newer replacement after Mark all read flares updated again')
})

test('§2 DocGalleryModal: all-read and empty panels hide "Mark all read" with no empty footer row', async t => {
  const savedFetch = globalThis.fetch
  for (const [label, rows] of [
    ['all-read', [makeRow('r1', 'Read one', T2, T2), makeRow('r2', 'Read two', T1, T1)]],
    ['empty', [] as DocRow[]],
  ] as const) {
    const slug = 'pres-mark-all-' + label
    globalThis.fetch = (async input => {
      const url = new URL(String(input), 'http://fixture')
      const id = url.pathname.match(/\/documents\/([^/]+)$/)?.[1]
      if (id === 'viewed') return ok({ ok: true })
      if (id) return ok({ ...rows.find(r => r.id === id), body: '# Body' })
      return ok({ documents: rows, total: rows.length, offset: 0, next_offset: null })
    }) as typeof fetch
    const view = await mountView(<DocGalleryModal slug={slug} toast={noop} close={noop} />, el => el)
    await inAct(async () => { await flush(15) })
    assert.equal(markButton(view.el), undefined, `${label}: button hidden`)
    assert.equal([...view.el.querySelectorAll('.row')].filter(r => r.children.length === 0).length, 0, `${label}: no empty .row`)
    await view.unmount()
    localStorage.removeItem('orgtree-docs-viewed-' + slug)
  }
  globalThis.fetch = savedFetch
})

test('§3 DocGalleryModal: failed /documents/viewed toasts "error: ..." like Inbox, keeps flares and button for retry', async t => {
  const savedFetch = globalThis.fetch
  const slug = 'pres-mark-all-err'
  const rows: DocRow[] = [
    makeRow('u1', 'First unread', T1, null),
    makeRow('u2', 'Second unread', T2, null),
    makeRow('m1', 'Modified one', T3, T0),
  ]
  let failViewed = false
  globalThis.fetch = (async input => {
    const url = new URL(String(input), 'http://fixture')
    if (url.pathname.endsWith('/documents/viewed')) {
      return failViewed ? ok({ detail: 'engine busy' }, 500) : ok({ ok: true })
    }
    const id = url.pathname.match(/\/documents\/([^/]+)$/)?.[1]
    if (id) return ok({ ...rows.find(r => r.id === id), body: '# Body' })
    return ok({ documents: rows, total: rows.length, offset: 0, next_offset: null })
  }) as typeof fetch
  const toasts: string[][] = []
  const view = await mountView(<DocGalleryModal slug={slug} toast={m => toasts.push(m)} close={noop} />, el => el)
  t.after(async () => {
    await view.unmount()
    globalThis.fetch = savedFetch
    localStorage.removeItem('orgtree-docs-viewed-' + slug)
  })
  await inAct(async () => { await flush(15) })

  failViewed = true
  const btn = markButton(view.el)
  assert.ok(btn, 'button visible before failed attempt')
  await inAct(async () => { btn.click(); await flush(15) })

  assert.equal(toasts.length, 1, 'one error toast fired')
  assert.match(toasts[0]![0] ?? '', /^error: /, 'uses Inbox/DM "error: <message>" toast format')
  assert.equal(view.el.querySelectorAll('.doc-gallery-row.unread').length, 2, 'unread & modified rows remain highlighted after failure')
  assert.ok(markButton(view.el), 'button stays visible for retry')

  // Retry succeeds
  failViewed = false
  await inAct(async () => { markButton(view.el)!.click(); await flush(15) })
  assert.equal(view.el.querySelectorAll('.doc-gallery-row.unread').length, 0, 'retry clears remaining rows')
  assert.equal(markButton(view.el), undefined, 'button hides after successful retry')
})

test('§4 DocGalleryModal: marks unloaded pages of the listed set and respects Show retired agents', async t => {
  const savedFetch = globalThis.fetch
  const slug = 'pres-mark-all-paged'
  // 50 live presentations (> DOC_PAGE 40) + 1 retired unread presentation on page 0
  const hiredRows = Array.from({ length: 50 }, (_, i) =>
    makeRow(`live-${i}`, `Live doc ${i}`, new Date(Date.UTC(2026, 9, 20, 0, 0, 50 - i)).toISOString(), null))
  const retiredRow = makeRow('retired-0', 'Retired doc', T1, null, { node: 'old-agent', node_state: 'archived' })
  const allRows = [hiredRows[0]!, retiredRow, ...hiredRows.slice(1)]
  const markedIds = new Set<string>()
  globalThis.fetch = (async (input, init) => {
    const url = new URL(String(input), 'http://fixture')
    if (url.pathname.endsWith('/documents/viewed')) {
      const body = JSON.parse(String(init?.body ?? '{}')) as { marks?: { id: string; at: string }[] }
      for (const m of body.marks ?? []) {
        markedIds.add(m.id)
        const hit = allRows.find(r => r.id === m.id)
        if (hit && (!hit.viewed_at || hit.viewed_at < m.at)) hit.viewed_at = m.at
      }
      return ok({ ok: true })
    }
    const id = url.pathname.match(/\/documents\/([^/]+)$/)?.[1]
    if (id) return ok({ ...allRows.find(r => r.id === id), body: '# Body' })
    const q = url.searchParams
    const visible = q.get('visible') === 'true'
    const hired = q.get('hired') === '1'
    const pool = visible && hired ? hiredRows : allRows
    const offset = Number(q.get('offset') ?? 0)
    const limit = Number(q.get('limit') ?? 40)
    const slice = pool.slice(offset, offset + limit)
    return ok({ documents: slice, total: pool.length, offset, next_offset: offset + slice.length < pool.length ? offset + slice.length : null })
  }) as typeof fetch
  const view = await mountView(<DocGalleryModal slug={slug} toast={noop} close={noop} />, el => el)
  t.after(async () => {
    await view.unmount()
    globalThis.fetch = savedFetch
    localStorage.removeItem('orgtree-docs-viewed-' + slug)
  })
  await inAct(async () => { await flush(15) })

  assert.equal(view.el.querySelectorAll('.doc-gallery-row').length, 39, 'only hired rows from page 0 rendered initially (retired hidden)')
  const btn = markButton(view.el)
  assert.ok(btn, 'Mark all read visible on paged list')
  await inAct(async () => { btn.click(); await flush(20) })

  assert.equal(markedIds.has('live-49'), true, 'unloaded row on page 2 was marked read')
  assert.equal(markedIds.has('live-0'), true, 'row on page 1 was marked read')
  assert.equal(markedIds.has('retired-0'), false, 'hidden retired row was NOT marked while Show retired is unchecked')
  assert.equal(markButton(view.el), undefined, 'button hides once all listed hired rows are read')

  // Reveal retired agents -> retired unread row appears and brings back Mark all read
  const toggle = view.el.querySelector<HTMLInputElement>('.gallery-showretired input[type="checkbox"]')!
  await inAct(async () => { toggle.click(); await flush(10) })
  assert.equal(view.el.querySelectorAll('.doc-gallery-row.unread').length, 1, 'retired unread row visible after toggle')
  const btn2 = markButton(view.el)
  assert.ok(btn2, 'Mark all read reappears for unread retired row')
  await inAct(async () => { btn2.click(); await flush(15) })
  assert.equal(markedIds.has('retired-0'), true, 'retired row marked read once listed')
  assert.equal(markButton(view.el), undefined, 'button hides again once all listed rows are read')
})

test('§5 AgentGalleryView: "Mark all read" marks only that scope and leaves other agents untouched', async t => {
  const savedFetch = globalThis.fetch
  const slug = 'pres-mark-all-agent'
  const writerRows: DocRow[] = [
    makeRow('w-auto', 'Writer oldest', T1, null),
    makeRow('w-new', 'Writer new', T2, null),
    makeRow('w-mod', 'Writer modified', T3, T0),
  ]
  const otherRow = makeRow('other-new', 'Other new', T2, null, { node: 'other' })
  const markedIds: string[] = []
  globalThis.fetch = (async (input, init) => {
    const url = new URL(String(input), 'http://fixture')
    if (url.pathname.endsWith('/documents/viewed')) {
      const body = JSON.parse(String(init?.body ?? '{}')) as { marks?: { id: string; at: string }[] }
      markedIds.push(...(body.marks ?? []).map(m => m.id))
      return ok({ ok: true })
    }
    const id = url.pathname.match(/\/documents\/([^/]+)$/)?.[1]
    if (id) return ok({ ...writerRows.find(r => r.id === id), body: '# Body' })
    return ok({ documents: writerRows, total: writerRows.length, offset: 0, next_offset: null })
  }) as typeof fetch
  const view = await mountView(
    <AgentGalleryView slug={slug} nid="writer" node={{ id: 'writer', kind: 'agent' } as never} toast={noop} />,
    el => el,
  )
  t.after(async () => {
    await view.unmount()
    globalThis.fetch = savedFetch
    localStorage.removeItem('orgtree-docs-viewed-' + slug)
  })
  await inAct(async () => { await flush(15) })

  const btn = markButton(view.el)
  assert.ok(btn, 'AgentGalleryView renders Mark all read while unread/modified exist')
  await inAct(async () => { btn.click(); await flush(15) })

  assert.equal(view.el.querySelectorAll('.doc-gallery-row.unread').length, 0, 'all writer rows cleared')
  assert.equal(markButton(view.el), undefined, 'button hidden once scope is read')
  assert.equal(markedIds.includes('w-new'), true)
  assert.equal(markedIds.includes('w-mod'), true)
  assert.equal(docUnread(slug, otherRow.id, otherRow.at, otherRow.viewed_at), 'new', 'unrelated agent doc stays unread')
})

test('§6 attract/canvas: respects engine viewed_at even without a localStorage mark (cross-window sync)', async t => {
  const savedFetch = globalThis.fetch
  const slug = 'pres-mark-all-attract-engine'
  localStorage.removeItem('orgtree-docs-viewed-' + slug)
  globalThis.fetch = (async () => ok({ items: [] })) as typeof fetch
  t.after(() => { globalThis.fetch = savedFetch })
  const map = new Map<string, CanvasNode>([
    ['writer', {
      id: 'writer', title: 'writer', kind: 'agent', tier: 'sol', state: 'live', busy: false,
      documents: [
        { id: 'already-viewed-remotely', title: 'Remote read', at: T2, viewed_at: T2 },
        { id: 'still-modified', title: 'Modified', at: T3, viewed_at: T1 },
        { id: 'brand-new', title: 'New', at: T2, viewed_at: null },
      ],
    } as unknown as CanvasNode],
  ])
  const routes = canvasAttractRoutes(() => ({
    enabled: true, slug, tree: { user_inbox_count: 0 } as never, map,
    pinnedIds: () => new Set(), goToAgent: noop, fitAll: noop, openDoc: noop,
    readerIds: () => [], closeReader: noop,
  }))
  const collected = await routes.collect(0)
  assert.deepEqual(
    collected.docs.map(d => d.id).sort(),
    ['brand-new', 'still-modified'],
    'engine viewed_at excludes remotely-read doc from attract mode',
  )
})

test('§7 reopen scroll unread focus clears after Mark all read, and cross-window storage sync hides button', async t => {
  useFakeClock()
  const savedFetch = globalThis.fetch
  const proto = HTMLElement.prototype
  const origRect = proto.getBoundingClientRect
  const origClientH = Object.getOwnPropertyDescriptor(proto, 'clientHeight')
  const origScrollH = Object.getOwnPropertyDescriptor(proto, 'scrollHeight')
  const slug = 'pres-mark-all-scroll-sync'
  const rows: DocRow[] = Array.from({ length: 20 }, (_, i) =>
    makeRow(
      `doc-${i}`,
      `Document ${i}`,
      new Date(Date.UTC(2026, 9, 20, 0, 0, 20 - i)).toISOString(),
      i === 18 || i === 19 ? null : new Date(Date.UTC(2026, 9, 20, 0, 0, 20 - i)).toISOString(),
    ))
  const rect = (top: number, height: number) =>
    ({ top, bottom: top + height, left: 0, right: 300, width: 300, height, x: 0, y: top, toJSON() {} }) as DOMRect
  Object.defineProperty(proto, 'clientHeight', { configurable: true, get() { return this.classList.contains('mailer-list') ? 180 : 0 } })
  Object.defineProperty(proto, 'scrollHeight', { configurable: true, get() { return this.classList.contains('mailer-list') ? 4000 : 0 } })
  proto.getBoundingClientRect = function () {
    if (this.classList.contains('mailer-list')) return rect(100, 180)
    if (this.classList.contains('doc-gallery-row')) {
      const list = this.closest<HTMLElement>('.mailer-list')!
      const idx = [...list.querySelectorAll('.doc-gallery-row')].indexOf(this)
      return rect(100 + idx * 60 - list.scrollTop, 60)
    }
    return rect(0, 0)
  }
  globalThis.fetch = (async (input, init) => {
    const url = new URL(String(input), 'http://fixture')
    if (url.pathname.endsWith('/documents/viewed')) {
      const body = JSON.parse(String(init?.body ?? '{}')) as { marks?: { id: string; at: string }[] }
      for (const m of body.marks ?? []) {
        const hit = rows.find(r => r.id === m.id)
        if (hit && (!hit.viewed_at || hit.viewed_at < m.at)) hit.viewed_at = m.at
      }
      return ok({ ok: true })
    }
    const id = url.pathname.match(/\/documents\/([^/]+)$/)?.[1]
    if (id) return ok({ ...rows.find(r => r.id === id), body: '# Body ' + id })
    return ok({ documents: rows, total: rows.length, offset: 0, next_offset: null })
  }) as typeof fetch

  const view = await mountView(<DocGalleryModal slug={slug} toast={noop} close={noop} />, el => el)
  t.after(async () => {
    await view.unmount()
    globalThis.fetch = savedFetch
    proto.getBoundingClientRect = origRect
    if (origClientH) Object.defineProperty(proto, 'clientHeight', origClientH)
    else delete (proto as unknown as Record<string, unknown>).clientHeight
    if (origScrollH) Object.defineProperty(proto, 'scrollHeight', origScrollH)
    else delete (proto as unknown as Record<string, unknown>).scrollHeight
    localStorage.removeItem('orgtree-docs-viewed-' + slug)
    realClock()
  })
  await inAct(async () => { await flush(15) })

  // Fresh open scrolled down to oldest unread (doc-19); doc-18 remains unread so button shows.
  assert.ok(view.el.querySelector<HTMLElement>('.mailer-list')!.scrollTop > 0, 'before Mark all read, fresh open scrolled to unread row')
  const btn = markButton(view.el)
  assert.ok(btn, 'Mark all read visible for remaining unread row')
  await inAct(async () => { btn.click(); await flush(15) })
  assert.equal(markButton(view.el), undefined, 'button hidden after Mark all read')

  // Fresh reopen now stays at scrollTop 0 (no unread scroll focus).
  await view.render(null)
  await view.render(<DocGalleryModal slug={slug} toast={noop} close={noop} />)
  await inAct(async () => { await flush(15) })
  assert.equal(view.el.querySelector<HTMLElement>('.mailer-list')!.scrollTop, 0, 'fresh reopen after Mark all read does not scroll for unread focus')

  // Cross-window storage sync: a new unread doc cleared in another window clears here too.
  rows[0] = makeRow('doc-0', 'Document 0', T4, T3)
  await view.render(null)
  await view.render(<DocGalleryModal slug={slug} toast={noop} close={noop} jumpTo={{ id: 'doc-1', seq: 1 }} />)
  await inAct(async () => { await flush(15) })
  assert.ok(markButton(view.el), 'modified doc-0 brings Mark all read back')
  const prevMap = JSON.parse(localStorage.getItem('orgtree-docs-viewed-' + slug) ?? '{}') as Record<string, string>
  prevMap['doc-0'] = T4
  localStorage.setItem('orgtree-docs-viewed-' + slug, JSON.stringify(prevMap))
  await inAct(async () => {
    window.dispatchEvent(new window.StorageEvent('storage', { key: 'orgtree-docs-viewed-' + slug }))
    await flush(5)
  })
  assert.equal(view.el.querySelectorAll('.doc-gallery-row.unread').length, 0, 'cross-window storage event clears modified flare')
  assert.equal(markButton(view.el), undefined, 'cross-window storage event hides Mark all read')
})

test('§8 unloaded-only unread: explicit jump, continued selection, sparse gap, filters, all-read paged hiding, and legacy fallback', async t => {
  const savedFetch = globalThis.fetch
  const cleanupSlugs: string[] = []
  t.after(() => {
    globalThis.fetch = savedFetch
    for (const s of cleanupSlugs) localStorage.removeItem('orgtree-docs-viewed-' + s)
  })

  // Helper building a realistic paged /documents mock (with optional server unread counts).
  const servePaged = (
    allRows: DocRow[],
    { includeUnreadCounts, searchField = true }: { includeUnreadCounts: boolean; searchField?: boolean },
  ) => {
    const markedIds: string[] = []
    let pageReads = 0
    let viewedWrites = 0
    const isRowUnread = (r: DocRow) => !r.viewed_at || r.viewed_at < r.at
    globalThis.fetch = (async (input, init) => {
      const url = new URL(String(input), 'http://fixture')
      if (url.pathname.endsWith('/documents/viewed')) {
        viewedWrites++
        const body = JSON.parse(String(init?.body ?? '{}')) as { marks?: { id: string; at: string }[] }
        for (const m of body.marks ?? []) {
          markedIds.push(m.id)
          const hit = allRows.find(r => r.id === m.id)
          if (hit && (!hit.viewed_at || hit.viewed_at < m.at)) hit.viewed_at = m.at
        }
        return ok({ ok: true })
      }
      const id = url.pathname.match(/\/documents\/([^/]+)$/)?.[1]
      if (id) {
        const r = allRows.find(d => d.id === id)
        return r ? ok({ ...r, body: '# Body ' + id }) : ok({ detail: 'not found' }, 404)
      }
      if (url.pathname.endsWith('/documents')) {
        pageReads++
        const q = url.searchParams
        const node = q.get('node') ?? ''
        const visible = q.get('visible') === 'true'
        const hired = q.get('hired') === '1'
        const search = searchField ? (q.get('search') ?? '').trim().toLowerCase() : ''
        const locate = q.get('locate') ?? ''
        const limit = Number(q.get('limit') ?? 40)
        const terms = search ? search.split(/\s+/) : []
        const pool = allRows.filter(r =>
          (!node || r.node === node)
          && (!visible || !hired || r.node_state === 'live')
          && (terms.length === 0 || terms.every(term => `${r.title} ${r.id}`.toLowerCase().includes(term))),
        )
        let offset = Number(q.get('offset') ?? 0)
        if (locate) {
          const idx = pool.findIndex(r => r.id === locate)
          if (idx >= 0) offset = Math.floor(idx / limit) * limit
        }
        const slice = pool.slice(offset, offset + limit)
        const unread_total = pool.filter(isRowUnread).length
        const unread_hired = pool.filter(r => r.node_state === 'live' && isRowUnread(r)).length
        return ok({
          documents: slice,
          total: pool.length,
          offset,
          next_offset: offset + slice.length < pool.length ? offset + slice.length : null,
          ...(locate ? { located: locate, located_id: locate } : {}),
          ...(includeUnreadCounts ? { unread_total, unread_hired } : {}),
        })
      }
      return ok({})
    }) as typeof fetch
    return {
      markedIds,
      getPageReads: () => pageReads,
      getViewedWrites: () => viewedWrites,
      resetCounts: () => { pageReads = 0; viewedWrites = 0; markedIds.length = 0 },
    }
  }

  // 8a. DocGalleryModal with explicit jumpTo on an all-read loaded page + unread older row on unloaded page 2 (with engine unread counts)
  {
    const slug = 'pres-mark-all-unloaded-jump'
    cleanupSlugs.push(slug)
    const rows: DocRow[] = Array.from({ length: 50 }, (_, i) => {
      const ts = new Date(Date.UTC(2026, 9, 20, 0, 0, 50 - i)).toISOString()
      return makeRow(`doc-${i}`, `Live ${i}`, ts, i === 45 ? null : ts)
    })
    // Also an unread retired doc on page 2 to verify filter preservation
    rows.push(makeRow('retired-unloaded', 'Retired unloaded', T0, null, { node: 'old-agent', node_state: 'archived' }))
    const api = servePaged(rows, { includeUnreadCounts: true })
    const view = await mountView(<DocGalleryModal slug={slug} toast={noop} close={noop} jumpTo={{ id: 'doc-0', seq: 1 }} />, el => el)
    await inAct(async () => { await flush(15) })

    assert.equal(view.el.querySelectorAll('.doc-gallery-row.unread').length, 0, '8a: every loaded row on page 0 is read')
    const btn = markButton(view.el)
    assert.ok(btn, '8a: Mark all read is visible when only an unloaded hired row is unread')
    api.resetCounts()
    await inAct(async () => { btn.click(); await flush(20) })

    assert.ok(api.getPageReads() >= 1, '8a: clicking paged the server for unloaded rows')
    assert.equal(api.getViewedWrites(), 1, '8a: single batch write covered unloaded unread row')
    assert.deepEqual(api.markedIds, ['doc-45'], '8a: marked unloaded hired row without touching hidden retired row')
    assert.equal(markButton(view.el), undefined, '8a: button hides once all hired rows (loaded & unloaded) are read')

    // Reveal retired agents -> unloaded retired unread row brings button back immediately without extra page reads
    const toggle = view.el.querySelector<HTMLInputElement>('.gallery-showretired input[type="checkbox"]')!
    await inAct(async () => { toggle.click(); await flush(10) })
    const btnRetired = markButton(view.el)
    assert.ok(btnRetired, '8a: Show retired surfaces Mark all read for unloaded retired unread row')
    await inAct(async () => { btnRetired.click(); await flush(20) })
    assert.equal(api.markedIds.includes('retired-unloaded'), true, '8a: unloaded retired row marked read once in scope')
    assert.equal(markButton(view.el), undefined, '8a: button hides once every loaded and unloaded row is read')
    await view.unmount()
  }

  // 8b. All-read paged list (50+ rows, all read) hides Mark all read even on explicit jump
  {
    const slug = 'pres-mark-all-paged-all-read'
    cleanupSlugs.push(slug)
    const rows: DocRow[] = Array.from({ length: 50 }, (_, i) => {
      const ts = new Date(Date.UTC(2026, 9, 20, 0, 0, 50 - i)).toISOString()
      return makeRow(`read-${i}`, `Read ${i}`, ts, ts)
    })
    servePaged(rows, { includeUnreadCounts: true })
    const view = await mountView(<DocGalleryModal slug={slug} toast={noop} close={noop} jumpTo={{ id: 'read-0', seq: 1 }} />, el => el)
    await inAct(async () => { await flush(15) })
    assert.equal(markButton(view.el), undefined, '8b: all-read paged panel hides Mark all read')
    await view.unmount()
  }

  // 8c. Sparse gap: jumpTo distant read doc-240 -> pages 0..39 and 240..279 all read, unread doc-100 sits in the gap (w.more === false)
  {
    const slug = 'pres-mark-all-sparse-gap'
    cleanupSlugs.push(slug)
    const rows: DocRow[] = Array.from({ length: 280 }, (_, i) => {
      const ts = new Date(Date.UTC(2026, 9, 20, 0, 0, 0) - i * 60_000).toISOString()
      return makeRow(`gap-${i}`, `Gap doc ${i}`, ts, i === 100 ? null : ts)
    })
    const api = servePaged(rows, { includeUnreadCounts: true })
    const view = await mountView(<DocGalleryModal slug={slug} toast={noop} close={noop} jumpTo={{ id: 'gap-240', seq: 1 }} />, el => el)
    await inAct(async () => { await flush(20) })

    assert.ok(view.el.querySelector('[data-doc-gap]'), '8c: sparse gap rendered between page 0 and distant page')
    assert.equal(view.el.querySelectorAll('.doc-gallery-row.unread').length, 0, '8c: both loaded pages are all read')
    const btn = markButton(view.el)
    assert.ok(btn, '8c: Mark all read visible when unread doc sits inside an unloaded sparse gap')
    api.resetCounts()
    await inAct(async () => { btn.click(); await flush(20) })
    assert.deepEqual(api.markedIds, ['gap-100'], '8c: marked unread row inside the sparse gap')
    assert.equal(markButton(view.el), undefined, '8c: button hides once gap unread is cleared')
    await view.unmount()
  }

  // 8d. AgentGalleryView with continuedSelection on read row + unloaded unread row (legacy server omitting unread_total/unread_hired)
  {
    useFakeClock()
    const slug = 'pres-mark-all-continued-legacy'
    cleanupSlugs.push(slug)
    const rows: DocRow[] = Array.from({ length: 50 }, (_, i) => {
      const ts = new Date(Date.UTC(2026, 9, 20, 0, 0, 50 - i)).toISOString()
      return makeRow(`agent-doc-${i}`, `Agent doc ${i}`, ts, i === 48 ? null : ts, { node: 'writer' })
    })
    const api = servePaged(rows, { includeUnreadCounts: false })
    const view = await mountView(
      <AgentGalleryView slug={slug} nid="writer" node={{ id: 'writer', kind: 'agent' } as never}
        toast={noop} continuedSelection="agent-doc-0" />,
      el => el,
    )
    t.after(() => realClock())
    await inAct(async () => { await flush(15) })

    assert.equal(view.el.querySelectorAll('.doc-gallery-row.unread').length, 0, '8d: loaded page 0 rows are all read')
    const btn = markButton(view.el)
    assert.ok(btn, '8d: Mark all read visible even when server omits unread_total and only an unloaded page is unread')
    api.resetCounts()
    await inAct(async () => { btn.click(); await flush(20) })

    assert.ok(api.getPageReads() >= 1, '8d: paged server to find unloaded unread row')
    assert.equal(api.getViewedWrites(), 1, '8d: wrote unloaded unread row via /documents/viewed')
    assert.deepEqual(api.markedIds, ['agent-doc-48'], '8d: marked only the unloaded unread row')
    assert.equal(markButton(view.el), undefined, '8d: button hides immediately after clearing unloaded row')
    // Ensure bumpLive() refetch (120 ms) does not re-show button on legacy server response
    await inAct(async () => {
      await advance(200)
      await flush(15)
    })
    assert.equal(markButton(view.el), undefined, '8d: button stays hidden after livebus refetch on legacy server')
    await view.unmount()
    realClock()
  }

  // 8e. Search filter: unloaded unread match shows button and marks ONLY matching rows; all-read search hides button even if non-matching rows are unread
  {
    const slug = 'pres-mark-all-search-unloaded'
    cleanupSlugs.push(slug)
    const rows: DocRow[] = [
      ...Array.from({ length: 45 }, (_, i) => {
        const ts = new Date(Date.UTC(2026, 9, 20, 0, 0, 50 - i)).toISOString()
        return makeRow(`alpha-${i}`, `Alpha report ${i}`, ts, i === 44 ? null : ts)
      }),
      makeRow('beta-unread', 'Beta unrelated', T4, null),
    ]
    const api = servePaged(rows, { includeUnreadCounts: true })
    const view = await mountView(<DocGalleryModal slug={slug} toast={noop} close={noop} jumpTo={{ id: 'alpha-0', seq: 1 }} />, el => el)
    await inAct(async () => { await flush(15) })

    const input = view.el.querySelector<HTMLInputElement>('input[type="search"], input[placeholder*="Search"]')!
    assert.ok(input, '8e: search input present')
    const setVal = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value')!.set!
    await inAct(async () => {
      setVal.call(input, 'alpha')
      input.dispatchEvent(new window.Event('input', { bubbles: true }))
      await flush(20)
    })

    assert.equal(view.el.querySelectorAll('.doc-gallery-row.unread').length, 0, '8e: loaded search page 0 is all read')
    const btn = markButton(view.el)
    assert.ok(btn, '8e: Mark all read visible for unloaded unread search match')
    api.resetCounts()
    await inAct(async () => { btn.click(); await flush(20) })
    assert.deepEqual(api.markedIds, ['alpha-44'], '8e: marks only matching unloaded unread doc, not beta-unread')
    assert.equal(markButton(view.el), undefined, '8e: button hides once all search matches are read even though beta-unread is still unread')
    assert.equal(docUnread(slug, 'beta-unread', T4, null), 'new', '8e: non-matching doc remains unread')
    await view.unmount()
  }
})

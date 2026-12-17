import './harness'
import { advance, flush, JSDOM, mountView, realClock, useFakeClock } from './harness'
import test from 'node:test'
import assert from 'node:assert/strict'
import { presentationDocument } from '../src/canvas/docs'
import { DocGalleryModal } from '../src/canvas/gallery'
import { bumpLive } from '../src/livebus'

// USER 2026-12-17 13:46:53Z md00d30e6a57c: "if a presentation updates while i'm actively viewing it, i have to clikc
// away and then back to see the new version"; and "make sure the scroll position is kept roughly when possible"
// (@coordinator-opus m96eca1f3cfb1: anchor to the nearest heading or the same relative position, markdown and HTML).
// Docket presentation-viewer-doesn-t-refresh-when-the-ope. An update with `replaces` keeps the id and moves `at`.

const encoder = new TextEncoder()
type Row = { id: string; title: string; format: 'html' | 'markdown'; at: string }

function serve(rows: Row[], bodies: Record<string, string>) {
  const calls: string[] = []
  globalThis.fetch = (async (url: RequestInfo | URL, init?: RequestInit) => {
    const u = new URL(String(url), 'http://localhost')
    calls.push((init?.method ?? 'GET') + ' ' + u.pathname)
    const full = rows.map((r) => ({ node: 'agent', tier: 'sol', node_state: 'live', evicted: false, viewed_at: r.at, ...r }))
    const mock = u.pathname.match(/\/documents\/([^/]+)\/mockup$/)?.[1]
    if (mock) {
      const bytes = encoder.encode(bodies[mock] ?? '')
      return { ok: true, status: 200, statusText: 'OK', headers: new Headers({ 'Content-Length': String(bytes.byteLength) }),
        body: { cancel: async () => {} },
        arrayBuffer: async () => bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength),
        text: async () => bodies[mock] ?? '' } as unknown as Response
    }
    const id = u.pathname.match(/\/documents\/([^/]+)$/)?.[1]
    const json = (v: unknown) => ({ ok: true, status: 200, headers: new Headers(), json: async () => v }) as unknown as Response
    if (id === 'viewed') return json({ ok: true })
    if (id) return json({ ...full.find((r) => r.id === id), body: bodies[id] ?? '' })
    return json({ documents: full, total: full.length, next_offset: null, offset: 0,
      ...(u.searchParams.has('opening') ? { opening_id: rows[0]!.id, opening_position: 0 } : {}) })
  }) as typeof fetch
  return calls
}

async function gallery(t: test.TestContext) {
  useFakeClock()
  const view = await mountView(<DocGalleryModal slug="org" toast={() => {}} close={() => {}} />, (host) => host)
  t.after(async () => { try { await view.unmount() } finally { realClock() } })
  await flush(); await flush()
  return view
}
// the agent's orgtree_present with `replaces` reaches this window as the server's 'changed' broadcast
const update = async () => { bumpLive(); await advance(500); await flush(); await flush() }

test('an open markdown presentation shows its new version when it is updated, without clicking away', async (t) => {
  const rows: Row[] = [{ id: 'plan', title: 'Plan', format: 'markdown', at: '2026-12-17T10:00:00Z' }]
  const bodies: Record<string, string> = { plan: '# Plan\n\nfirst version' }
  serve(rows, bodies)
  const view = await gallery(t)
  const read = () => view.el.querySelector('.mailer-read .mailer-body')?.textContent ?? ''
  assert.match(read(), /first version/)
  rows[0]!.at = '2026-12-17T10:05:00Z'; bodies.plan = '# Plan\n\nsecond version'
  await update()
  assert.match(read(), /second version/, 'the reader shows the update in place')
  assert.ok(view.el.querySelector('.mailer-read .mailer-body'), 'and never blanks to loading on the way')
})

test('a refreshed markdown presentation keeps the reader at the same heading', async (t) => {
  const rows: Row[] = [{ id: 'long', title: 'Long', format: 'markdown', at: '2026-12-17T10:00:00Z' }]
  const bodies: Record<string, string> = { long: '## Alpha\n\na\n\n## Beta\n\nb\n\n## Gamma\n\nc' }
  serve(rows, bodies)
  // jsdom does no layout: each heading sits at a fixed place in its version's content, and the pane scrolls over it
  const v1: Record<string, number> = { Alpha: 0, Beta: 500, Gamma: 1000 }
  const v2: Record<string, number> = { Alpha: 0, Inserted: 400, Beta: 900, Gamma: 1400 }
  let pane: HTMLElement | null = null, top = 0
  const E = window.Element
  const rect = E.prototype.getBoundingClientRect
  E.prototype.getBoundingClientRect = function (this: Element) {
    if (pane && this === pane) return { top: 0, bottom: 500, left: 0, right: 600, width: 600, height: 500, x: 0, y: 0 } as DOMRect
    if (pane && /^H[1-6]$/.test(this.tagName) && pane.contains(this)) {
      const map = pane.textContent?.includes('Inserted') ? v2 : v1
      const y = (map[this.textContent?.trim() ?? ''] ?? 0) - top
      return { top: y, bottom: y + 20, left: 0, right: 600, width: 600, height: 20, x: 0, y } as DOMRect
    }
    return rect.call(this)
  }
  t.after(() => { E.prototype.getBoundingClientRect = rect })
  const view = await gallery(t)
  pane = view.el.querySelector<HTMLElement>('.mailer-read')
  assert.ok(pane)
  Object.defineProperty(pane, 'scrollTop', { configurable: true, get: () => top, set: (v: number) => { top = v } })
  Object.defineProperty(pane, 'clientHeight', { configurable: true, get: () => 500 })
  Object.defineProperty(pane, 'scrollHeight', { configurable: true, get: () => pane!.textContent?.includes('Inserted') ? 2000 : 1500 })
  top = 600 // reading Beta's section, 100 px below its heading
  rows[0]!.at = '2026-12-17T10:05:00Z'; bodies.long = '## Alpha\n\na\n\n## Inserted\n\nnew\n\n## Beta\n\nb\n\n## Gamma\n\nc'
  await update()
  assert.match(pane.textContent ?? '', /Inserted/, 'the new version is shown')
  assert.equal(top, 1000, 'still 100 px into Beta, though a section came in above it')
})

test('an open HTML presentation loads its new version into the same frame when it is updated', async (t) => {
  const rows: Row[] = [{ id: 'dash', title: 'Dashboard', format: 'html', at: '2026-12-17T10:00:00Z' }]
  const bodies: Record<string, string> = { dash: '<!doctype html><p>first dashboard</p>' }
  serve(rows, bodies)
  const view = await gallery(t)
  const frame = view.el.querySelector<HTMLIFrameElement>('iframe.html-presentation-frame')
  assert.ok(frame?.getAttribute('srcdoc')?.includes('first dashboard'))
  rows[0]!.at = '2026-12-17T10:05:00Z'; bodies.dash = '<!doctype html><p>second dashboard</p>'
  await update()
  const now = view.el.querySelector<HTMLIFrameElement>('iframe.html-presentation-frame')
  assert.ok(now?.getAttribute('srcdoc')?.includes('second dashboard'), 'the frame shows the update')
  assert.equal(now, frame, 'in the same frame, which keeps its place across the reload (next test)')
})

// The app listens to nothing from the frame (one-way, USER m2da6e3eb205d), so the frame keeps its own place: its
// window's name outlives the srcdoc reload of the same frame. jsdom runs the script here; it does no layout either.
function frameWindow(html: string, name: string, layout: Record<string, number>) {
  let saved = ''
  const dom = new JSDOM(presentationDocument(html, true, ''), {
    runScripts: 'dangerously',
    beforeParse(w) {
      w.name = name
      ;(w as unknown as { requestAnimationFrame: (f: () => void) => number }).requestAnimationFrame = (f) => w.setTimeout(f, 0) as unknown as number
      const tops = new WeakMap<object, number>()
      Object.defineProperty(w.Element.prototype, 'scrollTop', { configurable: true,
        get(this: object) { return tops.get(this) ?? 0 }, set(this: object, v: number) { tops.set(this, v) } })
      Object.defineProperty(w.Element.prototype, 'clientHeight', { configurable: true, get: () => 500 })
      Object.defineProperty(w.Element.prototype, 'scrollHeight', { configurable: true, get: () => 3000 })
      w.Element.prototype.getBoundingClientRect = function (this: Element) {
        const root = this.ownerDocument.documentElement
        const y = /^H[1-6]$/.test(this.tagName) ? (layout[this.textContent?.trim() ?? ''] ?? 0) - (tops.get(root) ?? 0) : 0
        return { top: y, bottom: y + 20, left: 0, right: 600, width: 600, height: 20, x: 0, y } as DOMRect
      }
    },
  })
  // the reader scrolls, and the frame writes its place a moment later (Chromium keeps a name set while the page is
  // shown across the srcdoc change, but not one set in pagehide: measured in Electron 44 / Chromium 152)
  const scrolled = async () => {
    dom.window.document.dispatchEvent(new dom.window.Event('scroll'))
    await new Promise((r) => dom.window.setTimeout(r, 250))
    saved = dom.window.name
    return saved
  }
  return { dom, root: dom.window.document.documentElement, scrolled }
}
const loaded = (dom: JSDOM) => new Promise<void>((done) => {
  if (dom.window.document.readyState === 'complete') dom.window.setTimeout(done, 5)
  else dom.window.addEventListener('load', () => dom.window.setTimeout(done, 5))
})

test('the HTML frame keeps the reader at the same heading across the reload of an update', async () => {
  const first = frameWindow('<!doctype html><h2>Alpha</h2><h2>Beta</h2><h2>Gamma</h2>', '', { Alpha: 0, Beta: 800, Gamma: 1600 })
  await loaded(first.dom)
  first.root.scrollTop = 900 // 100 px into Beta
  const name = await first.scrolled()
  first.dom.window.close()
  assert.notEqual(name, '', 'the frame left its place in its window name')
  let seenByPage = 'unset'
  const next = frameWindow('<!doctype html><h2>Alpha</h2><h2>New</h2><h2>Beta</h2><h2>Gamma</h2>'
    + '<script>window.seenByPage = window.name</script>', name, { Alpha: 0, New: 800, Beta: 1600, Gamma: 2400 })
  seenByPage = (next.dom.window as unknown as { seenByPage: string }).seenByPage
  await loaded(next.dom)
  assert.equal(next.root.scrollTop, 1700, 'still 100 px into Beta')
  assert.equal(seenByPage, '', "the page's own scripts see the name empty")
  assert.match(next.dom.window.name, /^orgtree-presentation-place:/, 'and the restored place is kept for the next update')
  next.dom.window.close()
})

test('a name the page set itself is never overwritten by scrolling', async () => {
  const page = frameWindow('<!doctype html><h2>Alpha</h2><h2>Beta</h2>', '', { Alpha: 0, Beta: 800 })
  await loaded(page.dom)
  page.dom.window.name = 'the-page-s-own'
  page.root.scrollTop = 900
  assert.equal(await page.scrolled(), 'the-page-s-own')
  page.dom.window.close()
})

test('the HTML frame falls back to the same relative position when the heading is gone', async () => {
  const first = frameWindow('<!doctype html><p>no headings</p>', '', {})
  await loaded(first.dom)
  first.root.scrollTop = 1250 // halfway: 3000 high, 500 shown
  const name = await first.scrolled()
  first.dom.window.close()
  const next = frameWindow('<!doctype html><p>still none</p>', name, {})
  await loaded(next.dom)
  assert.equal(next.root.scrollTop, 1250)
  next.dom.window.close()
})

test('a fresh HTML frame starts at the top and leaves a name it did not write alone', async () => {
  const fresh = frameWindow('<!doctype html><h2>Alpha</h2>', 'the-author-s-own', { Alpha: 0 })
  await loaded(fresh.dom)
  assert.equal(fresh.root.scrollTop, 0)
  assert.equal(fresh.dom.window.name, 'the-author-s-own')
  fresh.dom.window.close()
})

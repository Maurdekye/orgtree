// threadpictures.test.tsx — hub thread pictures in Orgtree desktop (Orgtree 4.9.1+, Mail hub 2.8.0+):
//   §1 pure decisions: threadsSig sees picture changes, threadPictureWhyNot gates on `thread_pictures`
//   §2 rendering: ThreadLink, HubThreadChips, RefChip (@thread:) and RefMdBody show the picture when set
//      and keep the default thread SVG mark when unset or removed
//   §3 editor dialog: 5 MiB guard before reading, preview + square crop save, removal, cache update
//   §4 Threads tab button & right-click menu entries respect hub capability
//
// Run: ORGTREE_TEST_DEPS=S:\orgtree\orgtree\package.json node apps/desktop/renderer/tests/run.mjs threadpictures
import { flush, inAct, mountView } from './harness'
import test from 'node:test'
import type { TestContext } from 'node:test'
import assert from 'node:assert/strict'
import type { HubThread } from '../src/types'
import {
  NO_THREAD_PICTURES_HUB, THREAD_NOT_ON_HUB, resetHubThreads, setHubThreads, threadPictureWhyNot, threadsSig,
} from '../src/canvas/hubthreads'
import { resetThreadPictures } from '../src/canvas/threadpictures'
import { HubThreadChips, OrgThreadsTab, ThreadLink, ThreadPictureDialog, hubThreadMenuEntries } from '../src/canvas/hubthreadsui'
import { RefChip, resolveRef } from '../src/canvas/reflinks'
import { RefMdBody } from '../src/canvas/refmd'

const PEER = '@net:alex.3f9c2a'
const PIC_META = { revision: '00000000000000000100-aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa', sha256: 'b'.repeat(64), width: 64, height: 64, bytes: 120 }
const PIC_WIRE = { ...PIC_META, data: 'AQID' }
const th = (over: Partial<HubThread> = {}): HubThread => ({
  peer: PEER, name: 'auth-fix', open: true, hubs: ['http://cap:8765'], known: true,
  binder: { name: 'scout', kind: 'agent', pending: false }, weak: [],
  listening: true, active_now: false, peer_active_now: false, peer_active_at: null, state_by: null,
  picture: null, ...over,
} as unknown as HubThread)
const jsonResp = (v: unknown, status = 200) => new Response(JSON.stringify(v), { status, headers: { 'Content-Type': 'application/json' } })
const settle = () => inAct(async () => { await flush(8) })

test('§1 threadsSig tracks picture changes and threadPictureWhyNot gates on thread_pictures capability', () => {
  assert.notEqual(threadsSig([th()]), threadsSig([th({ picture: PIC_META })]))
  assert.notEqual(
    threadsSig([th({ picture: PIC_META })]),
    threadsSig([th({ picture: { ...PIC_META, revision: '00000000000000000101-cccccccccccccccccccccccccccccccc' } })]),
  )
  const oldHub = { enabled: true, connected: true, name: 'depot', version: '2.7.0', address: 'http://old:8765', features: ['threads'] }
  const capHub = { enabled: true, connected: true, name: 'office', version: '2.8.0', address: 'http://cap:8765', features: ['threads', 'thread_pictures'] }
  assert.equal(threadPictureWhyNot(th({ known: false }), [capHub]), THREAD_NOT_ON_HUB)
  assert.equal(threadPictureWhyNot(th({ hubs: ['http://cap:8765'] }), [oldHub, capHub]), null)
  assert.equal(threadPictureWhyNot(th({ hubs: ['http://old:8765', 'http://cap:8765'] }), [oldHub, capHub]), null)
  const why = threadPictureWhyNot(th({ hubs: ['http://old:8765'] }), [oldHub, capHub])
  assert.ok(why && why.includes('depot') && why.includes('thread pictures'), String(why))
  assert.equal(threadPictureWhyNot(th({ hubs: ['http://old:8765'] }), [{ ...oldHub, features: undefined }]), null, 'unknown features not counted against')
  assert.equal(threadPictureWhyNot(th({ hubs: ['http://cap:8765'] }), [{ ...capHub, connected: false }]), 'None of the hubs holding this thread is connected.')
  assert.ok(NO_THREAD_PICTURES_HUB.includes('thread pictures'))
})

test('§2 ThreadLink, HubThreadChips, RefChip and RefMdBody render thread picture when set and fallback SVG when unset', async (t: TestContext) => {
  const oldFetch = globalThis.fetch
  let picCalls = 0
  globalThis.fetch = (async (url: unknown) => {
    const u = new URL(String(url), 'http://localhost')
    if (u.pathname === '/api/orgs/acme/org_inbox/threads/picture') {
      picCalls++
      const name = u.searchParams.get('thread')
      return jsonResp({ picture: name === 'auth-fix' ? PIC_WIRE : null })
    }
    return jsonResp({}, 404)
  }) as typeof fetch
  t.after(() => { globalThis.fetch = oldFetch; resetHubThreads(); resetThreadPictures() })

  resetHubThreads()
  resetThreadPictures()
  const pictured = th({ name: 'auth-fix', picture: PIC_META })
  const plain = th({ name: 'billing', picture: null })
  setHubThreads('acme', { threads: [pictured, plain] })

  const world = { org: 'acme', thread: () => ({ outcome: 'ready' as const }) }
  const refPic = resolveRef({ kind: 'thread', org: 'acme', contact: 'alex.3f9c2a', id: 'auth-fix' }, world)
  const refPlain = resolveRef({ kind: 'thread', org: 'acme', contact: 'alex.3f9c2a', id: 'billing' }, world)
  const view = await mountView(
    <div>
      <div className="s-link"><ThreadLink org="acme" peer={PEER} name="auth-fix" /><ThreadLink org="acme" peer={PEER} name="billing" /></div>
      <div className="s-chips"><HubThreadChips org="acme" inbox={{ threads: [pictured, plain] }} position={() => ({ x: 0, y: 0 })} onFold={() => {}} /></div>
      <div className="s-ref"><RefChip r={refPic} onOpen={() => {}} /><RefChip r={refPlain} onOpen={() => {}} /></div>
      <div className="s-md"><RefMdBody html={{ __html: '<p>See @thread:acme/alex.3f9c2a/auth-fix and @thread:acme/alex.3f9c2a/billing</p>' }} world={world} onOpen={() => {}} /></div>
    </div>,
    (el) => el,
  )
  t.after(() => view.unmount())
  await settle()

  assert.equal(picCalls, 1, 'only the pictured thread is fetched, once across all 4 surfaces')
  for (const cls of ['.s-link', '.s-chips', '.s-ref', '.s-md']) {
    const box = view.el.querySelector(cls)!
    const imgs = [...box.querySelectorAll('img')]
    assert.equal(imgs.length, 1, `${cls} must render 1 thread picture img`)
    assert.equal(imgs[0]!.getAttribute('src'), 'data:image/png;base64,AQID', `${cls} src`)
    const svgs = [...box.querySelectorAll('.ref-mark-thread svg')]
    assert.equal(svgs.length, 1, `${cls} must keep 1 fallback SVG for the unset thread`)
  }
})

test('§3 ThreadPictureDialog validates 5 MiB limit, previews, saves crop, and removes picture', async (t: TestContext) => {
  const oldFetch = globalThis.fetch
  const posts: { path: string; body: Record<string, unknown> }[] = []
  globalThis.fetch = (async (url: unknown, init?: RequestInit) => {
    const path = new URL(String(url), 'http://localhost').pathname
    if (init?.method === 'POST') {
      const body = JSON.parse(String(init.body)) as Record<string, unknown>
      posts.push({ path, body })
      if (path.endsWith('/profile-picture/preview')) return jsonResp({ data: 'AQ==', width: 400, height: 200 })
      if (path.endsWith('/org_inbox/threads/picture')) {
        return jsonResp(body.remove ? { updated: true, removed: true, picture: null } : { updated: true, removed: false, picture: PIC_WIRE })
      }
    }
    if (path.endsWith('/org_inbox/threads/picture')) return jsonResp({ picture: null })
    return jsonResp({}, 404)
  }) as typeof fetch
  t.after(() => { globalThis.fetch = oldFetch; resetHubThreads(); resetThreadPictures() })

  resetHubThreads(); resetThreadPictures()
  setHubThreads('acme', { threads: [th()] })
  const toasts: string[] = []
  let savedCount = 0
  let closedCount = 0
  const view = await mountView(
    <ThreadPictureDialog org="acme" peer={PEER} name="auth-fix" toast={(lines) => toasts.push(...lines)} onClose={() => { closedCount++ }} onSaved={() => { savedCount++ }} />,
    (el) => el,
  )
  t.after(() => view.unmount())
  await settle()

  const modal = document.body.querySelector<HTMLElement>('.modalpin-over > .overlay.thread-pic-bg > .settings.content-height.thread-pic-modal')!
  assert.ok(modal, 'ThreadPictureDialog must portal via ModalOverPins using .overlay + .settings.content-height')

  // Oversized file refused before reading bytes.
  const input = modal.querySelector<HTMLInputElement>('input[type="file"]')!
  let reads = 0
  Object.defineProperty(input, 'files', { configurable: true, value: [{ size: 5 * 1024 * 1024 + 1, async arrayBuffer() { reads++; return new ArrayBuffer(0) } }] })
  await inAct(() => { input.dispatchEvent(new Event('change', { bubbles: true })) })
  await settle()
  assert.equal(reads, 0)
  assert.match(modal.textContent ?? '', /up to 5 MiB/)

  // Valid file previews and saves with crop.
  Object.defineProperty(input, 'files', { configurable: true, value: [{ size: 3, async arrayBuffer() { return Uint8Array.from([7, 8, 9]).buffer } }] })
  await inAct(() => { input.dispatchEvent(new Event('change', { bubbles: true })) })
  await settle()
  const saveBtn = [...modal.querySelectorAll('button')].find((b) => b.textContent === 'Save picture')!
  assert.ok(saveBtn)
  await inAct(() => { saveBtn.click() })
  await settle()
  assert.equal(posts.length, 2)
  assert.match(posts[0]!.path, /\/profile-picture\/preview$/)
  assert.deepEqual(posts[1]!.body, { peer: PEER, thread: 'auth-fix', data: 'BwgJ', crop: { x: 0.5, y: 0.5, size: 1 } })
  assert.equal(savedCount, 1)

  // Removal button posts { peer, thread, remove: true }.
  const remBtn = [...modal.querySelectorAll('button')].find((b) => b.getAttribute('aria-label') === 'Remove thread picture')!
  assert.ok(remBtn)
  await inAct(() => { remBtn.click() })
  await settle()
  assert.deepEqual(posts[2]!.body, { peer: PEER, thread: 'auth-fix', remove: true })
  assert.equal(savedCount, 2)

  // Escape closes via useEsc.
  await inAct(() => { document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })) })
  assert.equal(closedCount, 1)
})

test('§4 OrgThreadsTab picture button and hubThreadMenuEntries gate on thread_pictures hub support', async (t: TestContext) => {
  const oldFetch = globalThis.fetch
  globalThis.fetch = (async (url: unknown) => {
    const path = new URL(String(url), 'http://localhost').pathname
    if (path.endsWith('/net/recent')) return jsonResp({ recent: {} })
    if (path.endsWith('/org_inbox/threads')) return jsonResp({ threads: [th({ hubs: ['http://old:8765'] }), th({ name: 'cap', hubs: ['http://cap:8765'], picture: PIC_META })] })
    if (path.endsWith('/org_inbox/threads/picture')) return jsonResp({ picture: PIC_WIRE })
    return jsonResp({}, 404)
  }) as typeof fetch
  t.after(() => { globalThis.fetch = oldFetch; resetHubThreads(); resetThreadPictures() })

  const hubs = [
    { enabled: true, connected: true, name: 'depot', version: '2.7.0', address: 'http://old:8765', features: ['threads'] },
    { enabled: true, connected: true, name: 'office', version: '2.8.0', address: 'http://cap:8765', features: ['threads', 'thread_pictures'] },
  ]
  const threads = [th({ hubs: ['http://old:8765'] }), th({ name: 'cap', hubs: ['http://cap:8765'], picture: PIC_META })]
  setHubThreads('acme', { threads }, hubs)

  const view = await mountView(
    <OrgThreadsTab slug="acme" inbox={{ threads }} net={{ slug: 'acme', hubs }} nodes={[{ id: 'scout', state: 'live', tier: 'opus' }]} toast={() => {}} />,
    (el) => el,
  )
  t.after(() => view.unmount())
  await settle()
  await settle()

  const rows = [...view.el.querySelectorAll('.org-threads-row')]
  const oldPicBtn = rows[0]!.querySelector<HTMLButtonElement>('.org-threads-pic-btn')!
  const capPicBtn = rows[1]!.querySelector<HTMLButtonElement>('.org-threads-pic-btn')!
  assert.equal(oldPicBtn.disabled, true)
  assert.match(oldPicBtn.title, /depot/)
  assert.equal(capPicBtn.disabled, false)
  assert.ok(capPicBtn.querySelector('img'))

  const anchor = document.createElement('button')
  const oldMenu = hubThreadMenuEntries('acme', 'alex.3f9c2a/auth-fix', anchor, () => {})
  const setEntry = oldMenu.find((e) => typeof e !== 'string' && e.label === 'Set thread picture…')
  assert.ok(setEntry && typeof setEntry !== 'string' && setEntry.disabled, 'old hub disables Set thread picture')
  const capMenu = hubThreadMenuEntries('acme', 'alex.3f9c2a/cap', anchor, () => {})
  const chgEntry = capMenu.find((e) => typeof e !== 'string' && e.label === 'Change thread picture…')
  const remEntry = capMenu.find((e) => typeof e !== 'string' && e.label === 'Remove thread picture')
  assert.ok(chgEntry && typeof chgEntry !== 'string' && !chgEntry.disabled)
  assert.ok(remEntry && typeof remEntry !== 'string' && !remEntry.disabled)
})

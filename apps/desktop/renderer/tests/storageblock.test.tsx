// The Storage block of org, agent and project settings: sizes, the two Empty buttons, measuring again.
import { flush, inAct, mountView } from './harness'
import test, { type TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { StorageBlock } from '../src/canvas/storageblock'
import type { Storage, StorageSum } from '../src/api'

const GB = 1024 ** 3
const sum = (over: Partial<StorageSum> = {}): StorageSum => ({ bytes: 3 * GB, temp_bytes: GB, folders: 1, temp_folders: 1, agents: 1, retired: 0, shared: 0, deleted: 0, also_used_by: [], measured_at: '2026-12-31T15:00:00Z', working: [], ...over })
const below = sum({ bytes: 30 * GB, temp_bytes: 12 * GB, folders: 9, temp_folders: 7, agents: 6, retired: 2, shared: 3, working: ['ann', 'bob'], also_used_by: ['eve'] })

async function block(t: TestContext, answers: (Storage | Response)[], props: { node?: string; kind: 'org' | 'agent' | 'project' }) {
  const g = globalThis as unknown as Record<string, unknown>
  const saved = g.fetch
  const calls: string[] = []
  g.fetch = async (url: unknown, init?: RequestInit) => {
    calls.push(`${init?.method ?? 'GET'} ${String(url)}${init?.body ? ` ${String(init.body)}` : ''}`)
    if (String(url).includes('/empty-temp')) return new Response(JSON.stringify({ freed: 12 * GB, at_least: false, left: 2, refused: 0 }))
    const next = answers.length > 1 ? answers.shift()! : answers[0]!
    return next instanceof Response ? next.clone() : new Response(JSON.stringify(next))
  }
  const view = await mountView(<StorageBlock slug="acme" active {...props} />, (el) => el)
  t.after(async () => { await view.unmount(); g.fetch = saved })
  await inAct(() => flush(10))
  const doc = view.el.ownerDocument
  const buttons = () => [...doc.querySelectorAll('button')]
  return { calls, text: () => doc.body.textContent ?? '', buttons,
    async click(name: RegExp) {
      const b = buttons().filter((x) => name.test(x.textContent ?? '')).at(-1)
      assert.ok(b, `no button ${name} in ${doc.body.textContent}`)
      await inAct(async () => { b.click(); await flush(20) })
    } }
}

test('each button says what it frees, asks first, names who works, and tells what stayed', async (t) => {
  const v = await block(t, [{ own: sum(), all: below, measuring: 0 }, { own: sum({ temp_bytes: 0 }), all: sum({ folders: 9, agents: 6, temp_bytes: 0 }), measuring: 0 }], { kind: 'agent', node: 'lead dev' })
  assert.deepEqual(v.calls, ['GET /api/orgs/acme/storage?node=lead%20dev&refresh=true'])
  assert.ok(v.buttons().some((b) => /^Empty temp folder \(1(\.0+)? GB\)$/.test(b.textContent ?? '')), v.text())
  assert.match(v.text(), /30(\.0+)? GB, 12(\.0+)? GB of it temporary · 6 agents \(2 retired\) and 3 shared folders/)
  await v.click(/^Empty all temp folders \(12(\.0+)? GB\)$/)
  assert.match(v.text(), /in 7 temp folders of everyone below and of lead dev is deleted and cannot be brought back/)
  assert.match(v.text(), /Working right now: ann, bob\./)
  assert.match(v.text(), /eve uses one of these folders too\./)
  assert.equal(v.calls.length, 1, 'nothing before the yes')
  await v.click(/^Empty \(12(\.0+)? GB\)$/)
  assert.equal(v.calls[1], 'POST /api/orgs/acme/storage/empty-temp?node=lead%20dev {"all":true}')
  assert.match(v.text(), /12(\.0+)? GB freed\. 2 files are in use and stayed\./)
  assert.equal(v.calls.at(-1), 'GET /api/orgs/acme/storage?node=lead%20dev', 'only opening asks to measure')
  assert.ok(v.buttons().filter((b) => /^Empty/.test(b.textContent ?? '')).every((b) => b.disabled), 'nothing left to empty')
})

test('old numbers show at once while new ones are measured, and a missing one is said', async (t) => {
  const v = await block(t, [{ own: sum(), all: { ...below, measured_at: null }, measuring: 4 }], { kind: 'org' })
  assert.match(v.text(), /Measuring 4 folders…/)
  const all = v.buttons().find((b) => /^Empty all/.test(b.textContent ?? ''))!
  assert.equal(all.textContent, 'Empty all temp folders (measuring…)')
  assert.equal(all.disabled, true, 'not with a number that is too low')
  assert.equal(v.buttons().find((b) => /^Empty temp folder/.test(b.textContent ?? ''))!.disabled, false)
})

test('measuring again asks the engine; an agent with nobody below has one line', async (t) => {
  const v = await block(t, [{ own: sum(), all: sum(), measuring: 0 }], { kind: 'agent', node: 'ann' })
  assert.equal(v.buttons().filter((b) => /^Empty/.test(b.textContent ?? '')).length, 1)
  await v.click(/^Measure again$/)
  assert.ok(v.calls.includes('POST /api/orgs/acme/storage/measure?node=ann'))
})

test('an older engine on another computer: nothing is shown', async (t) => {
  const v = await block(t, [new Response(JSON.stringify({ detail: 'no route' }), { status: 404 })], { kind: 'org' })
  assert.doesNotMatch(v.text(), /Storage/)
})

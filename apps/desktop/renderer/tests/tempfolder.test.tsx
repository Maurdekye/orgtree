// Org settings: the shared temp folder's size and its Empty button.
import { flush, inAct, mountView } from './harness'
import test, { type TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { SharedTempFolder } from '../src/canvas/tempfolder'

async function row(t: TestContext, answers: unknown[]) {
  const g = globalThis as unknown as Record<string, unknown>
  const saved = g.fetch
  const calls: string[] = [], toasts: string[] = []
  g.fetch = async (url: unknown, init?: RequestInit) => {
    calls.push(`${init?.method ?? 'GET'} ${String(url)}`)
    if (init?.method === 'POST') return new Response(JSON.stringify({ freed: 3 * 1024 ** 3, at_least: false, left: 2 }))
    const next = answers.length > 1 ? answers.shift() : answers[0]
    return next instanceof Response ? next.clone() : new Response(JSON.stringify(next))
  }
  const view = await mountView(<SharedTempFolder slug="acme" active toast={(lines) => { toasts.push(String(lines[0])) }} />, (el) => el)
  t.after(async () => { await view.unmount(); g.fetch = saved })
  await inAct(() => flush(10))
  const doc = view.el.ownerDocument
  const button = (name: string) => [...doc.querySelectorAll('button')].filter((b) => b.textContent === name).at(-1)
  return { calls, toasts, text: () => doc.body.textContent ?? '', button, doc,
    async click(name: string) { assert.ok(button(name), `${name} in ${doc.body.textContent}`); await inAct(async () => { button(name)!.click(); await flush(10) }) } }
}

test('it shows the size and empties after a question', async (t) => {
  const v = await row(t, [{ path: 'S:\\data\\temp', bytes: 3 * 1024 ** 3, files: 1200 }, { path: 'S:\\data\\temp', bytes: 0, files: 0 }])
  assert.match(v.text(), /3(\.0+)? GB in 1,200 files/)
  await v.click('Empty…')
  assert.match(v.text(), /cannot be brought back/)
  assert.equal(v.calls.filter((c) => c.startsWith('POST')).length, 0, 'not before the yes')
  await v.click('Empty')
  await inAct(() => flush(20))
  assert.deepEqual(v.calls.filter((c) => c.startsWith('POST')), ['POST /api/orgs/acme/temp-folder'])
  assert.match(v.toasts[0]!, /3(\.0+)? GB deleted\. Files that are in use stayed\./)
  assert.match(v.text(), /Empty\. Agents keep/)
  assert.equal(v.button('Empty…')!.disabled, true, 'nothing to empty')
})

test('a size that is not known yet', async (t) => {
  const v = await row(t, [{ path: 'x', bytes: null, files: null }])
  assert.match(v.text(), /Measuring…/)
})

test('an older engine on another computer has no such folder: nothing is shown', async (t) => {
  const v = await row(t, [new Response(JSON.stringify({ detail: 'no route' }), { status: 404 })])
  assert.doesNotMatch(v.text(), /temp folder/i)
  assert.equal(v.calls.length, 1)
})

// The switches of this computer's mail hub save themselves, as soon as they are flipped (user 2026-12-22 mb6f20378a410).
// Delivery through several hubs has no switch: it is always available (user 2026-12-25 m6375615f9f38).
import { flush, inAct, mountView } from './harness'
import test, { afterEach } from 'node:test'
import assert from 'node:assert/strict'
import { HostHub } from '../src/canvas/hosthub'

const HUB = {
  version: 2 as const, port: 7370, bind: '127.0.0.1' as const, name: 'desk', retention_days: null, org_retention_days: 45,
  public_listener: false, public_listener_port: 7371,
  status: { running: true, healthy: true, address: 'http://127.0.0.1:7370', exposed: false },
}
const json = (v: unknown) => new Response(JSON.stringify(v), { headers: { 'Content-Type': 'application/json' } })

let mounted: { unmount: () => Promise<void> | void } | null = null
afterEach(async () => { await mounted?.unmount(); mounted = null })

const DOOR = 'Also serve a relay-only door on port 7371'

/** The settings page; `more` is what the engine answers besides HUB, `refuse` makes the next save fail. */
async function page(more: Record<string, unknown> = {}) {
  const hub = { more, refuse: '', puts: [] as Record<string, unknown>[], hold: null as Promise<void> | null }
  ;(globalThis as unknown as Record<string, unknown>).fetch = async (input: unknown, init?: RequestInit) => {
    const url = String(input)
    if (url === '/api/desktop/hub' && init?.method === 'PUT') {
      const body = JSON.parse(String(init.body)) as Record<string, unknown>
      hub.puts.push(body)
      if (hub.hold) await hub.hold
      if (hub.refuse) return new Response(JSON.stringify({ error: hub.refuse }), { status: 400, headers: { 'Content-Type': 'application/json' } })
      hub.more = { ...hub.more, ...body }
    }
    if (url === '/api/desktop/hub') return json({ ...HUB, ...hub.more })
    if (url === '/api/desktop/hub/access') return json({ tokens: [], invites: [] })
    return json({ rows: [], recent: {} })
  }
  const view = await mountView(<HostHub active />, el => el)
  mounted = view
  await flush()
  const box = (label = DOOR) => {
    const b = view.el.querySelector<HTMLInputElement>(`input[type="checkbox"][aria-label="${label}"]`)
    assert.ok(b, 'the switch is shown')
    return b
  }
  const name = () => view.el.querySelector<HTMLInputElement>('input[aria-label="Mail hub name"]')!
  const rename = (v: string) => inAct(() => {
    Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value')!.set!.call(name(), v)
    name().dispatchEvent(new window.Event('input', { bubbles: true }))
  })
  const save = () => inAct(() => { [...view.el.querySelectorAll('button')].find(b => b.textContent === 'Save hosting settings')!.click() })
  return { hub, view, box, name, rename, save, text: () => view.el.textContent ?? '' }
}

test('no switch for delivery through several hubs, also with a setting left over from an older version', async () => {
  const { view, text } = await page({ multihub: false })
  assert.ok(view.el.querySelector(`input[aria-label="${DOOR}"]`), 'the page is shown')
  assert.equal(view.el.querySelector('input[aria-label="Deliver through several hubs"]'), null)
  assert.ok(!/several hubs|more than one hub/i.test(text()))
})

test('flipping a switch saves it alone, at once, and keeps unsaved edits elsewhere', async () => {
  const { hub, box, name, rename, save, text } = await page()
  assert.equal(box().checked, false)
  await rename('half typed')
  let go = () => {}
  hub.hold = new Promise(r => { go = r })
  await inAct(() => { box().click() })
  assert.deepEqual(hub.puts, [{ public_listener: true }], 'only the switch, without Save')
  assert.match(text(), /Restarting this computer's hub/)
  assert.ok(box().matches(':disabled'), 'not flipped twice')
  assert.equal(box().checked, true, 'the chosen state shows at once, not when the hub is back')
  hub.hold = null
  await inAct(() => { go() })
  await flush()
  assert.equal(box().checked, true)
  assert.ok(!box().matches(':disabled'))
  assert.match(text(), /Saved\. The door is on\./)
  assert.equal(name().value, 'half typed', 'not lost')
  // Save then sends the edit, and leaves the switch alone
  await save()
  await flush()
  assert.equal(hub.puts.length, 2)
  assert.equal(hub.puts[1].name, 'half typed')
  assert.ok(!('public_listener' in hub.puts[1]))
  assert.ok(!('multihub' in hub.puts[1]))
})

test('a refused flip shows the real state and why, and keeps unsaved edits', async () => {
  const { hub, box, name, rename, text } = await page()
  await rename('half typed')
  hub.refuse = 'the hub process exited (code 1): no'
  let go = () => {}
  hub.hold = new Promise(r => { go = r })
  await inAct(() => { box().click() })
  assert.equal(box().checked, true, 'the chosen state while it is tried')
  hub.hold = null
  await inAct(() => { go() })
  await flush()
  assert.equal(box().checked, false, 'and the real one when it is refused')
  assert.match(text(), /the hub process exited \(code 1\): no/)
  assert.equal(name().value, 'half typed')
  hub.refuse = ''
  await inAct(() => { box().click() })
  await flush()
  assert.equal(box().checked, true)
  assert.ok(!/exited/.test(text()), 'the old error is gone')
})

test('the relay-only door saves itself, alone', async () => {
  const { hub, box, name, rename, save, text } = await page()
  await rename('half typed')
  await inAct(() => { box().click() })
  await flush()
  assert.deepEqual(hub.puts, [{ public_listener: true }])
  assert.equal(box().checked, true)
  assert.equal(name().value, 'half typed')
  hub.refuse = 'could not bind the door'
  await inAct(() => { box().click() })
  await flush()
  assert.equal(box().checked, true, 'still on')
  assert.match(text(), /could not bind the door/)
  hub.refuse = ''
  await save()
  await flush()
  assert.ok(!('public_listener' in hub.puts[2]))
})

test('a translation switch saves with the saved language, model and limit, not the edited ones', async () => {
  const { hub, view, box } = await page()
  const saved = { enabled: false, default_language: 'en', model: 'claude-haiku-5-5', monthly_limit_usd: 5, translate_agents: false }
  const limit = () => view.el.querySelector<HTMLInputElement>('input[aria-label="Monthly translation limit (USD)"]')!
  await inAct(() => {
    Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value')!.set!.call(limit(), '40')
    limit().dispatchEvent(new window.Event('input', { bubbles: true }))
  })
  let go = () => {}
  hub.hold = new Promise(r => { go = r })
  await inAct(() => { box('Translate messages between people').click() })
  assert.equal(box('Translate messages between people').checked, true, 'the chosen state shows at once')
  hub.hold = null
  await inAct(() => { go() })
  await flush()
  await inAct(() => { box('Translate messages from agents').click() })
  await flush()
  assert.deepEqual(hub.puts, [
    { translation: { ...saved, enabled: true } },
    { translation: { ...saved, enabled: true, translate_agents: true } },
  ])
  assert.equal(limit().value, '40', 'not lost')
  assert.equal(box('Translate messages between people').checked, true)
  assert.equal(box('Translate messages from agents').checked, true)
})

test('requiring access tokens, on or off, keeps unsaved edits', async () => {
  const { hub, box, name, rename } = await page()
  await rename('half typed')
  hub.more = { secure: true, status: { ...HUB.status, supports_secure_hubs: true } }
  // the hub is read again, with its access tokens on
  await inAct(() => { box().click() })
  await flush()
  assert.equal(box('Require access tokens (secure hub)').checked, true)
  let go = () => {}
  hub.hold = new Promise(r => { go = r })
  await inAct(() => { box('Require access tokens (secure hub)').click() })
  assert.equal(box('Require access tokens (secure hub)').checked, false, 'the chosen state shows at once')
  hub.hold = null
  await inAct(() => { go() })
  await flush()
  assert.deepEqual(hub.puts[1], { secure: false })
  assert.equal(box('Require access tokens (secure hub)').checked, false)
  assert.equal(name().value, 'half typed')
})

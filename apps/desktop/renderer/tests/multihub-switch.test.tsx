// "Deliver through several hubs": this computer's mail hub, off by default, saved with the hosting form
// (coordinator 2026-12-21 me938339677e8; @ticket:orgtree/integrate-multi-hub-deliveries-into-orgtree-engi).
import { flush, inAct, mountView } from './harness'
import test from 'node:test'
import assert from 'node:assert/strict'
import { HostHub, readHosting } from '../src/canvas/hosthub'

const HUB = {
  version: 2 as const, port: 7370, bind: '127.0.0.1' as const, name: 'desk', retention_days: null, org_retention_days: 45,
  public_listener: false, public_listener_port: 7371,
  status: { running: true, healthy: true, address: 'http://127.0.0.1:7370', exposed: false },
}
const json = (v: unknown) => new Response(JSON.stringify(v), { headers: { 'Content-Type': 'application/json' } })

test('the switch is off by default, sits with the hosting settings and is saved with them', async () => {
  // an engine that does not send it yet reads as off
  assert.equal(readHosting(HUB).multihub, false)
  assert.equal(readHosting({ ...HUB, multihub: true }).multihub, true)
  const puts: Record<string, unknown>[] = []
  let on = false
  ;(globalThis as unknown as Record<string, unknown>).fetch = async (input: unknown, init?: RequestInit) => {
    const url = String(input)
    if (url === '/api/desktop/hub' && init?.method === 'PUT') {
      const body = JSON.parse(String(init.body)) as Record<string, unknown>
      puts.push(body)
      on = body.multihub === true
    }
    if (url === '/api/desktop/hub') return json({ ...HUB, multihub: on })
    if (url === '/api/desktop/hub/access') return json({ tokens: [], invites: [] })
    return json({ rows: [], recent: {} })
  }
  const view = await mountView(<HostHub active />, el => el)
  await flush()
  const box = () => view.el.querySelector<HTMLInputElement>('input[type="checkbox"][aria-label="Deliver through several hubs"]')
  const shown = () => { const b = box(); assert.ok(b, 'the switch is shown'); return b.checked }
  assert.equal(shown(), false)
  await inAct(() => { box()!.click() })
  assert.equal(shown(), true)
  assert.equal(puts.length, 0, 'nothing is sent before Save')
  await inAct(() => { [...view.el.querySelectorAll('button')].find(b => b.textContent === 'Save hosting settings')!.click() })
  await flush()
  assert.equal(puts.length, 1)
  assert.equal(puts[0].multihub, true)
  assert.equal(shown(), true)
})

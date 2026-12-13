import { flush, inAct, mountView } from './harness'
import test from 'node:test'
import assert from 'node:assert/strict'
import { useState } from 'react'
import { AccountsPanel } from '../src/canvas/accounts'
import { AddHub } from '../src/canvas/connections'
import type { AccountsPayload, ProvidersPayload } from '../src/types'

const g = globalThis as unknown as Record<string, unknown>
const HUB_CONFIG = {
  version: 2, port: 7370, bind: '127.0.0.1', name: 'desk', retention_days: null,
  org_retention_days: 45, public_listener: false, public_listener_port: 7371,
  status: { running: true, healthy: true, address: 'http://127.0.0.1:7370', exposed: false, hub_name: 'desk', orgs: 1, queued: 0 },
}
const ACCOUNTS: AccountsPayload = { version: 2, primary: { id: 'primary', signed_in: true, email: 'me@example.test' }, keys: [], assignments: {} } as unknown as AccountsPayload
const PROVIDERS: ProvidersPayload = { providers: [] }

async function type(field: HTMLInputElement, value: string) {
  await inAct(() => {
    Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value')!.set!.call(field, value)
    field.dispatchEvent(new Event('input', { bubbles: true }))
  })
}

test('Mail hub settings are compact and contain no authentication controls', async () => {
  const seen: string[] = []
  g.fetch = async (input: unknown) => {
    const url = String(input); seen.push(url)
    const body = url === '/api/desktop/hub' ? HUB_CONFIG
      : url.startsWith('/api/accounts') ? ACCOUNTS
      : url.startsWith('/api/providers') ? PROVIDERS
      : url.startsWith('/api/runtime-settings') ? { warming_enabled: true } : {}
    return new Response(JSON.stringify(body), { headers: { 'Content-Type': 'application/json' } })
  }
  const view = await mountView(<AccountsPanel toast={() => {}} close={() => {}} />, el => el)
  try {
    await inAct(async () => { await flush(8) })
    const tab = [...view.el.querySelectorAll<HTMLButtonElement>('[role="tab"]')].find(b => b.textContent?.trim() === 'Mail hub')!
    await inAct(async () => { tab.click(); await flush(8) })
    // the Translation group's Anthropic API key (Mail hub 2.4.0) and the
    // optional Access control group (Mail hub 2.10.0, off by default) are
    // user-approved v2 surfaces, not the retired v1 /hub/peers surface: the
    // retired words are checked everywhere else
    const surface = view.el.querySelector('.host-hub')!.cloneNode(true) as HTMLElement
    const translation = [...surface.querySelectorAll('.set-group')].filter(g => g.querySelector('.set-group-head')?.textContent === 'Translation')
    assert.equal(translation.length, 1)
    translation.forEach(g => g.remove())
    const accessControl = [...surface.querySelectorAll('.set-group')].filter(g => g.querySelector('.set-group-head')?.textContent === 'Access control')
    assert.equal(accessControl.length, 1)
    accessControl.forEach(g => g.remove())
    const text = surface.textContent!
    assert.match(text, /Mail hub.*Running/s)
    for (const retired of ['credential', 'invitation', 'allowed to connect', 'revoke access', 'token', 'key']) {
      assert.doesNotMatch(text.toLowerCase(), new RegExp(retired), `${retired} is not in the compact surface`)
    }
    assert.equal(view.el.querySelector('.hub-peers'), null)
    assert.ok(seen.includes('/api/desktop/hub'))
    assert.ok(!seen.some(url => url.includes('/hub/peers')))
  } finally { await view.unmount(); delete g.fetch }
})

test('adding a hub is one address field; the reachability test reports without gating', async () => {
  const probes: string[] = []
  g.fetch = async (input: unknown) => {
    probes.push(String(input))
    return new Response(JSON.stringify({ ok: true, name: 'office' }), { headers: { 'Content-Type': 'application/json' } })
  }
  const patches: unknown[] = []
  function Fixture() {
    const [address, setAddress] = useState('https://hub.example')
    return <AddHub slug="org" address={address} setAddress={setAddress} toast={() => {}}
      current={[{ id: 'r1', address: 'http://old.example:7370', enabled: true }]} busy={false}
      apply={async patch => { patches.push(patch); return true }} />
  }
  const view = await mountView(<Fixture />, el => el)
  try {
    assert.equal(view.el.querySelectorAll('form input').length, 1)
    await inAct(async () => {
      const buttons = [...view.el.querySelectorAll<HTMLButtonElement>('button')]
      buttons.find(b => b.textContent === 'Test')!.click(); await flush(8)
    })
    assert.ok(probes.some(u => String(u).includes('/api/net/probe?address=')))
    assert.match(view.el.querySelector('[role="status"]')!.textContent!, /Reachable — office/)
    await inAct(async () => { view.el.querySelector<HTMLButtonElement>('button[type="submit"]')!.click(); await flush(8) })
    // the existing list rides along untouched; the new entry is appended
    assert.deepEqual(patches, [{ net_hubs: [
      { id: 'r1', address: 'http://old.example:7370', enabled: true },
      { address: 'https://hub.example', enabled: true },
    ] }])
  } finally { await view.unmount(); delete g.fetch }
})

test('a discovered hub endpoint is the address saved after Test', async () => {
  g.fetch = async () => new Response(JSON.stringify({ ok: true, name: 'office', address: 'http://office.example:7378' }), { headers: { 'Content-Type': 'application/json' } })
  const patches: unknown[] = []
  function Fixture() {
    const [address, setAddress] = useState('office.example')
    return <AddHub slug="org" address={address} setAddress={setAddress} toast={() => {}} current={[]} busy={false}
      apply={async patch => { patches.push(patch); return true }} />
  }
  const view = await mountView(<Fixture />, el => el)
  try {
    await inAct(async () => { [...view.el.querySelectorAll<HTMLButtonElement>('button')].find(b => b.textContent === 'Test')!.click(); await flush(8) })
    assert.equal(view.el.querySelector<HTMLInputElement>('input')!.value, 'http://office.example:7378')
    await inAct(async () => { view.el.querySelector<HTMLButtonElement>('button[type="submit"]')!.click(); await flush(8) })
    assert.deepEqual(patches, [{ net_hubs: [{ address: 'http://office.example:7378', enabled: true }] }])
  } finally { await view.unmount(); delete g.fetch }
})

test('an old hub test cannot replace or validate an address edited while it was pending', async () => {
  let finish!: (response: Response) => void
  g.fetch = () => new Promise<Response>(resolve => { finish = resolve })
  function Fixture() {
    const [address, setAddress] = useState('old.example')
    return <AddHub slug="org" address={address} setAddress={setAddress} toast={() => {}} current={[]} busy={false} apply={async () => true} />
  }
  const view = await mountView(<Fixture />, el => el)
  try {
    await inAct(() => { [...view.el.querySelectorAll<HTMLButtonElement>('button')].find(b => b.textContent === 'Test')!.click() })
    await type(view.el.querySelector<HTMLInputElement>('input')!, 'new.example')
    await inAct(async () => { finish(new Response(JSON.stringify({ ok: true, name: 'old office', address: 'http://old.example:7378' }), { headers: { 'Content-Type': 'application/json' } })); await flush(8) })
    assert.equal(view.el.querySelector<HTMLInputElement>('input')!.value, 'new.example')
    assert.equal(view.el.querySelector('[role="status"]') === null, true)
  } finally { await view.unmount(); delete g.fetch }
})

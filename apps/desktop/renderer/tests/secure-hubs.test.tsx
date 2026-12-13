// Red-first renderer tests for Orgtree 4.12.0 Mail hub "secure hubs" UI
// (@ticket:orgtree/mail-hub-secure-hubs-optional-access-tokens-requ, Plan v2 §5.1).

import { flush, inAct, mountView } from './harness'
import test from 'node:test'
import assert from 'node:assert/strict'
import { useState } from 'react'
import { AddHub, Connections, hubStatusText } from '../src/canvas/connections'
import { HostHub } from '../src/canvas/hosthub'
import { PhonePanel } from '../src/canvas/phonelink'
import type { NetHub, TreePayload } from '../src/types'

const g = globalThis as unknown as Record<string, unknown>

const SECURE_CAPABLE_HUB = {
  version: 2,
  port: 7370,
  bind: '127.0.0.1',
  name: 'desk',
  retention_days: null,
  org_retention_days: 45,
  max_attachment_bytes: 1024 ** 3,
  public_listener: false,
  public_listener_port: 7371,
  secure: false,
  status: {
    running: true,
    healthy: true,
    address: 'http://127.0.0.1:7370',
    exposed: false,
    hub_name: 'desk',
    hub_version: '2.10.0',
    orgs: 2,
    queued: 0,
    secure: false,
    supports_secure_hubs: true,
  },
}

test('HostHub Access control toggle confirms before turning secure on and lists tokens/invites', async () => {
  const calls: { url: string; method: string; body?: string }[] = []
  let secureOn = false
  g.fetch = async (input: unknown, init?: RequestInit) => {
    const url = String(input)
    const method = (init?.method ?? 'GET').toUpperCase()
    const body = typeof init?.body === 'string' ? init.body : undefined
    calls.push({ url, method, body })
    if (url === '/api/desktop/hub' && method === 'PUT') {
      const parsed = JSON.parse(body || '{}')
      secureOn = !!parsed.secure
      return new Response(
        JSON.stringify({
          ...SECURE_CAPABLE_HUB,
          secure: secureOn,
          status: { ...SECURE_CAPABLE_HUB.status, secure: secureOn },
        }),
        { headers: { 'Content-Type': 'application/json' } },
      )
    }
    if (url === '/api/desktop/hub') {
      return new Response(
        JSON.stringify({
          ...SECURE_CAPABLE_HUB,
          secure: secureOn,
          status: { ...SECURE_CAPABLE_HUB.status, secure: secureOn },
        }),
        { headers: { 'Content-Type': 'application/json' } },
      )
    }
    if (url === '/api/desktop/hub/access') {
      return new Response(
        JSON.stringify({
          tokens: [
            {
              id: 'tok_local_1',
              token_hint: 'mht1_aaaa',
              label: 'Orgtree local organizations',
              kind: 'member',
              created_at: '2026-12-13T18:00:00Z',
              active: true,
              managed: true,
            },
          ],
          invites: [],
        }),
        { headers: { 'Content-Type': 'application/json' } },
      )
    }
    if (url === '/api/desktop/hub/connections') {
      return new Response(JSON.stringify({ running: true, connections: [], recent: {} }), {
        headers: { 'Content-Type': 'application/json' },
      })
    }
    return new Response('{}', { headers: { 'Content-Type': 'application/json' } })
  }

  const view = await mountView(<HostHub active />, el => el)
  try {
    await inAct(async () => { await flush(10) })
    const text = view.el.textContent!
    assert.match(text, /Access control/, 'Access control group must render on HostHub')
    assert.match(text, /Require access tokens/i, 'Secure hub toggle must render')
    assert.match(text, /Create invite/i, 'Create invite button must be available even while secure=false for staging')
    assert.match(text, /Create token/i, 'Create token button must be available even while secure=false for staging')
    assert.match(text, /Orgtree local organizations/, 'Managed local token must appear in token list')

    const toggle = view.el.querySelector<HTMLInputElement>('input[type="checkbox"][aria-label*="Require access tokens" i]')
      ?? [...view.el.querySelectorAll<HTMLInputElement>('input[type="checkbox"]')].find(c =>
        c.closest('.set-row, label')?.textContent?.toLowerCase().includes('require access tokens'))
    assert.ok(toggle, 'Require access tokens checkbox must exist')
    assert.equal(toggle.checked, false)

    // Clicking ON opens ConfirmModal first — zero PUT /api/desktop/hub until confirmed.
    const putsBefore = calls.filter(c => c.url === '/api/desktop/hub' && c.method === 'PUT').length
    await inAct(async () => { toggle.click(); await flush(6) })
    assert.equal(
      calls.filter(c => c.url === '/api/desktop/hub' && c.method === 'PUT').length,
      putsBefore,
      'Turning secure ON must ask ConfirmModal before saving',
    )
    const modalText = document.body.textContent || ''
    assert.match(modalText, /Hubchat/i, 'ConfirmModal must warn about disconnected devices')
    assert.match(modalText, /stay connected automatically/i, 'ConfirmModal must note local orgs stay connected')
  } finally {
    await view.unmount()
    delete g.fetch
  }
})

test('Connections hubStatusText and row controls handle token_error and open-hub token staging', async () => {
  const heldHub = {
    id: 'r1',
    address: 'https://vault.example',
    enabled: true,
    connected: false,
    queued: 1,
    error: 'Access token required',
    token_error: 'hub_token_required',
    token_set: false,
    roster: [],
  } as unknown as NetHub
  assert.match(hubStatusText(heldHub), /Access token required/i)
  assert.doesNotMatch(hubStatusText(heldHub), /Retrying — HTTP 403/i)

  g.fetch = async () => new Response(JSON.stringify({ recent: {} }), {
    headers: { 'Content-Type': 'application/json' },
  })
  const tree = {
    slug: 'acme',
    net: { slug: 'acme.user.a1b2c3', hubs: [heldHub] },
  } as unknown as TreePayload
  function Fixture() {
    const [adding, setAdding] = useState('')
    return <Connections tree={tree} toast={() => {}} adding={adding} setAdding={setAdding} />
  }
  const view = await mountView(<Fixture />, el => el)
  try {
    await inAct(async () => { await flush(6) })
    const text = view.el.textContent!
    assert.match(text, /Access token/i, 'External hub row must expose Access token controls')
    const setBtn = [...view.el.querySelectorAll<HTMLButtonElement>('button')].find(b =>
      /Set token|Change token/i.test(b.textContent || ''))
    assert.ok(setBtn, 'Set token button must appear on hub row')
  } finally {
    await view.unmount()
    delete g.fetch
  }
})

test('AddHub reveals masked token/invite input when Test detects secure=true', async () => {
  g.fetch = async (input: unknown) => {
    const url = String(input)
    if (url.startsWith('/api/net/probe')) {
      return new Response(
        JSON.stringify({ ok: true, name: 'vault', version: '2.10.0', secure: true, address: 'https://vault.example' }),
        { headers: { 'Content-Type': 'application/json' } },
      )
    }
    return new Response('{}', { headers: { 'Content-Type': 'application/json' } })
  }
  function Fixture() {
    const [address, setAddress] = useState('https://vault.example')
    return <AddHub slug="acme" address={address} setAddress={setAddress} toast={() => {}} current={[]} busy={false} apply={async () => true} />
  }
  const view = await mountView(<Fixture />, el => el)
  try {
    await inAct(async () => {
      const btn = [...view.el.querySelectorAll<HTMLButtonElement>('button')].find(b => b.textContent === 'Test')!
      btn.click()
      await flush(8)
    })
    assert.match(view.el.querySelector('[role="status"]')!.textContent!, /requires.*access token/i)
    const tokenInput = view.el.querySelector<HTMLInputElement>('input[data-streamer-field="secret"]')
    assert.ok(tokenInput, 'AddHub must reveal a streamer-masked token/invite input when hub is secure')
  } finally {
    await view.unmount()
    delete g.fetch
  }
})

test('PhonePanel masks setup QR and warns about token revocation on unlink when hub is secure', async () => {
  g.fetch = async (input: unknown) => {
    const url = String(input)
    if (url.startsWith('/api/desktop/phone')) {
      return new Response(
        JSON.stringify({
          download_url: 'https://example.invalid/apk',
          download_qr: '<svg/>',
          link: { org: 'acme', address: 'phone.user.111111', name: 'Phone', at: '2026-12-13T18:00:00Z', via: 'code', token_id: 'tok_phone_1' },
          org: { slug: 'acme', name: 'Acme', address: 'acme.user.222222', on_local_hub: true, persons: [], code: null },
          tailscale: { state: 'T2', pc: 'desk', account: 'owner', ipv4: '100.64.0.1' },
          access: { state: 'A1', scope: 'tailnet', port: 7371, door: '100.64.0.1', firewall: '100.64.0.0/10' },
          hub: { running: true, healthy: true, secure: true },
          card: { show: false, dismissed: false, org: 'acme' },
          warnings: {},
          hubchat_pc: false,
        }),
        { headers: { 'Content-Type': 'application/json' } },
      )
    }
    return new Response('{}', { headers: { 'Content-Type': 'application/json' } })
  }
  const view = await mountView(<PhonePanel org="acme" onClose={() => {}} />, el => el)
  try {
    await inAct(async () => { await flush(8) })
    const text = view.el.textContent!
    assert.match(text, /revoke.*access token|access token.*revoked/i, 'Secure hub PhonePanel must explain that Unlink also revokes the phone access token')
  } finally {
    await view.unmount()
    delete g.fetch
  }
})

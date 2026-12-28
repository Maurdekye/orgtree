// Red-first renderer tests for Orgtree 4.12.0 Mail hub "secure hubs" UI
// (@ticket:orgtree/mail-hub-secure-hubs-optional-access-tokens-requ, Plan v2 §5.1).

import { flush, inAct, mountView } from './harness'
import test from 'node:test'
import assert from 'node:assert/strict'
import { useState } from 'react'
import { AddHub, Connections, hubStatusText } from '../src/canvas/connections'
import { HostHub } from '../src/canvas/hosthub'
import { InviteFileDialog } from '../src/canvas/invitefiledialog'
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
          invites: [
            { id: 'inv_a', label: 'Alex', max_uses: 1, uses: 0, created_at: '2026-12-28T10:00:00Z', expires_at: '2099-01-01T10:00:00Z', created_by: { agent: 'rhea', org: 'Workshop', slug: 'workshop', at: '2026-12-28T10:00:00Z' } },
            { id: 'inv_b', label: 'My phone', max_uses: 1, uses: 0, created_at: '2026-12-28T10:00:00Z', expires_at: '2099-01-01T10:00:00Z' },
          ],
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
    const invites = [...view.el.querySelectorAll('ul[aria-label="Active hub invites"] li')].map(li => li.textContent!)
    assert.match(invites[0]!, /Alex.*created by rhea \(Workshop\)/, 'an agent’s invite says who created it')
    assert.doesNotMatch(invites[1]!, /created by/, 'the user’s own says nothing')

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

test('HostHub CreateInviteDialog leads with Download invite file and allows address-less download', async () => {
  g.fetch = async (input: unknown, init?: RequestInit) => {
    const url = String(input)
    const method = (init?.method ?? 'GET').toUpperCase()
    if (url === '/api/desktop/hub') return new Response(JSON.stringify(SECURE_CAPABLE_HUB), { headers: { 'Content-Type': 'application/json' } })
    if (url === '/api/desktop/hub/access') return new Response(JSON.stringify({ tokens: [], invites: [] }), { headers: { 'Content-Type': 'application/json' } })
    if (url === '/api/desktop/hub/connections') return new Response(JSON.stringify({ running: true, connections: [], recent: {} }), { headers: { 'Content-Type': 'application/json' } })
    if (url === '/api/desktop/hub/invites' && method === 'POST') {
      return new Response(JSON.stringify({
        id: 'inv_0123456789abcdef',
        invite: 'mhi1_secret_invite_code_1234',
        label: 'Alex phone',
        kind: 'member',
        max_uses: 1,
        uses: 0,
        created_at: '2026-12-15T10:00:00Z',
        expires_at: '2026-12-16T10:00:00Z',
        hub_url: 'http://100.64.0.1:7371',
        hub_name: 'desk',
        hub_id: '11111111-2222-3333-4444-555555555555',
        qr: '<svg/>',
      }), { headers: { 'Content-Type': 'application/json' } })
    }
    return new Response('{}', { headers: { 'Content-Type': 'application/json' } })
  }

  const view = await mountView(<HostHub active />, el => el)
  try {
    await inAct(async () => { await flush(10) })
    const openBtn = [...view.el.querySelectorAll<HTMLButtonElement>('button')].find(b => /Create invite/i.test(b.textContent || ''))!
    await inAct(async () => { openBtn.click(); await flush(4) })
    const dialog = document.body.querySelector('[role="dialog"]')!
    const labelInput = dialog.querySelector<HTMLInputElement>('input[aria-label="Invite label"]')!
    const setter = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value')!.set!
    await inAct(async () => {
      setter.call(labelInput, 'Alex phone')
      labelInput.dispatchEvent(new Event('input', { bubbles: true }))
      await flush(2)
    })
    const createBtn = [...dialog.querySelectorAll<HTMLButtonElement>('button')].find(b => b.textContent === 'Create invite')!
    await inAct(async () => { createBtn.click(); await flush(8) })

    const dlBtn = [...dialog.querySelectorAll<HTMLButtonElement>('button')].find(b => /Download invite file/i.test(b.textContent || ''))
    assert.ok(dlBtn, 'CreateInviteDialog must lead with a "Download invite file" button')
    assert.ok(dlBtn.classList.contains('primary'), '"Download invite file" must be the primary action')

    // Clearing the optional hub address must NOT disable Download invite file.
    const addrInput = dialog.querySelector<HTMLInputElement>('input[aria-label*="Hub address" i]')
    assert.ok(addrInput, 'CreateInviteDialog must expose an editable optional Hub address input')
    await inAct(async () => {
      setter.call(addrInput, '')
      addrInput.dispatchEvent(new Event('input', { bubbles: true }))
      await flush(2)
    })
    assert.equal(dlBtn.disabled, false, 'Download invite file must stay enabled when hub address is cleared (address-less invite)')

    // Raw code must be tucked inside a collapsed scripts disclosure, not shown as primary sharing text.
    const details = dialog.querySelector('details')
    assert.ok(details, 'Raw invite code must be tucked inside a <details> disclosure for scripts')
    assert.equal(details.open, false, 'Raw invite code disclosure must start collapsed')
  } finally {
    await view.unmount()
    delete g.fetch
  }
})

test('Connections AddHub and HubTokenControls expose .mailhub-invite file import and drop', async () => {
  const posted: { url: string; body?: string }[] = []
  g.fetch = async (input: unknown, init?: RequestInit) => {
    const url = String(input)
    if ((init?.method ?? 'GET').toUpperCase() === 'POST') {
      posted.push({ url, body: typeof init?.body === 'string' ? init.body : undefined })
      return new Response(JSON.stringify({
        ok: true,
        address: 'https://vault.example',
        hub_name: 'Vault Hub',
        already_connected: false,
        reenabled: false,
      }), { headers: { 'Content-Type': 'application/json' } })
    }
    return new Response(JSON.stringify({ recent: {} }), { headers: { 'Content-Type': 'application/json' } })
  }
  const heldHub = {
    id: 'r1',
    address: 'https://vault.example',
    enabled: true,
    connected: false,
    queued: 0,
    error: 'Access token required',
    token_error: 'hub_token_required',
    token_set: false,
    roster: [],
  } as unknown as NetHub
  const tree = { slug: 'acme', net: { slug: 'acme.user.a1b2c3', hubs: [heldHub] } } as unknown as TreePayload
  function Fixture() {
    const [adding, setAdding] = useState('')
    return <Connections tree={tree} toast={() => {}} adding={adding} setAdding={setAdding} />
  }
  const view = await mountView(<Fixture />, el => el)
  try {
    await inAct(async () => { await flush(6) })
    const importBtn = [...view.el.querySelectorAll<HTMLButtonElement>('button')].find(b => /Import invite file/i.test(b.textContent || ''))
    assert.ok(importBtn, 'AddHub must expose an "Import invite file…" button')
    const rowImportBtn = [...view.el.querySelectorAll<HTMLButtonElement>('button')].find(b => /^Invite file/i.test((b.textContent || '').trim()))
    assert.ok(rowImportBtn, 'Each external hub row must expose an "Invite file…" button')
    const fileInputs = [...view.el.querySelectorAll<HTMLInputElement>('input[type="file"]')]
    assert.ok(fileInputs.some(i => (i.accept || '').includes('.mailhub-invite')), 'File input must accept .mailhub-invite')
  } finally {
    await view.unmount()
    delete g.fetch
  }
})

test('InviteFileDialog prompts address-first for address-less files and never redeems before Join', async () => {
  const posts: { url: string; body: string }[] = []
  g.fetch = async (input: unknown, init?: RequestInit) => {
    const url = String(input)
    if (url === '/api/orgs') {
      return new Response(JSON.stringify([
        { slug: 'alpha', name: 'Alpha' },
        { slug: 'beta', name: 'Beta' },
      ]), { headers: { 'Content-Type': 'application/json' } })
    }
    if ((init?.method ?? 'GET').toUpperCase() === 'POST') {
      posts.push({ url, body: String(init?.body || '') })
      return new Response(JSON.stringify({
        ok: true,
        address: 'https://mailhub.example.com',
        hub_name: 'Example Hub',
        already_connected: false,
        reenabled: false,
        token_set: true,
      }), { headers: { 'Content-Type': 'application/json' } })
    }
    return new Response('{}', { headers: { 'Content-Type': 'application/json' } })
  }

  const addrlessJson = JSON.stringify({
    format: 'orgtree-mailhub-invite',
    version: 1,
    invite: 'mhi1_secret_never_render_me_1234',
    label: 'Work laptop',
    expires_at: '2026-12-20T00:00:00Z',
  })
  const joinedMsgs: string[] = []
  const view = await mountView(
    <InviteFileDialog
      request={{ fileName: 'laptop.mailhub-invite', content: addrlessJson, defaultOrg: 'beta' }}
      fallbackOrg="beta"
      onClose={() => {}}
      onJoined={m => joinedMsgs.push(m)}
    />,
    el => el,
  )
  try {
    await inAct(async () => { await flush(6) })
    const dialog = document.body.querySelector('[role="dialog"]')!
    assert.match(dialog.textContent || '', /Enter hub address/i, 'Address-less file must open address-first dialog')
    assert.doesNotMatch(dialog.textContent || '', /mhi1_secret_never_render_me/, 'Raw invite secret must never render in dialog')
    assert.equal(posts.length, 0, 'Opening an invite file must not redeem anything before Join')

    const addrInput = dialog.querySelector<HTMLInputElement>('input[aria-label="Hub address"]')!
    const setter = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value')!.set!
    await inAct(async () => {
      setter.call(addrInput, 'https://mailhub.example.com')
      addrInput.dispatchEvent(new Event('input', { bubbles: true }))
      await flush(2)
    })
    const contBtn = [...dialog.querySelectorAll<HTMLButtonElement>('button')].find(b => b.textContent === 'Continue')!
    await inAct(async () => { contBtn.click(); await flush(6) })

    assert.match(dialog.textContent || '', /Join secure mail hub/i, 'Continue must advance to confirm screen')
    assert.match(dialog.textContent || '', /https:\/\/mailhub\.example\.com/)
    assert.match(dialog.textContent || '', /Work laptop/)
    assert.equal(posts.length, 0, 'Advancing to confirm screen must still not redeem before Join')

    const select = dialog.querySelector<HTMLSelectElement>('select[aria-label="Organization"]')!
    assert.equal(select.value, 'beta', 'Org picker must start on the most recently focused org (defaultOrg)')

    const joinBtn = [...dialog.querySelectorAll<HTMLButtonElement>('button')].find(b => b.textContent === 'Join')!
    await inAct(async () => { joinBtn.click(); await flush(8) })
    assert.equal(posts.length, 1, 'Clicking Join must call accept-invite once')
    assert.equal(posts[0]!.url, '/api/orgs/beta/net/accept-invite')
    const sent = JSON.parse(posts[0]!.body)
    assert.equal(sent.hub_address, 'https://mailhub.example.com')
    assert.equal(joinedMsgs.length, 1)
  } finally {
    await view.unmount()
    delete g.fetch
  }
})

test('InviteFileDialog with hub address opens confirm screen directly and preselects sole org', async () => {
  const posts: string[] = []
  g.fetch = async (input: unknown, init?: RequestInit) => {
    const url = String(input)
    if (url === '/api/orgs') {
      return new Response(JSON.stringify([{ slug: 'solo', name: 'Solo Org' }]), {
        headers: { 'Content-Type': 'application/json' },
      })
    }
    if ((init?.method ?? 'GET').toUpperCase() === 'POST') {
      posts.push(url)
      return new Response(JSON.stringify({ ok: true, address: 'https://vault.example', token_set: true }), {
        headers: { 'Content-Type': 'application/json' },
      })
    }
    return new Response('{}', { headers: { 'Content-Type': 'application/json' } })
  }
  const withHub = JSON.stringify({
    format: 'orgtree-mailhub-invite',
    version: 1,
    hubs: ['https://vault.example'],
    hub_name: 'Vault Hub',
    invite: 'mhi1_with_hub_secret_9876',
    label: 'Desktop',
  })
  const view = await mountView(
    <InviteFileDialog request={{ fileName: 'vault.mailhub-invite', content: withHub }} fallbackOrg={null} onClose={() => {}} />,
    el => el,
  )
  try {
    await inAct(async () => { await flush(6) })
    const dialog = document.body.querySelector('[role="dialog"]')!
    assert.match(dialog.textContent || '', /Join secure mail hub/i, 'File with hubs opens directly on confirm screen')
    assert.match(dialog.textContent || '', /Vault Hub/)
    assert.match(dialog.textContent || '', /https:\/\/vault\.example/)
    assert.equal(posts.length, 0, 'Nothing redeemed before Join')
    const select = dialog.querySelector<HTMLSelectElement>('select[aria-label="Organization"]')!
    assert.equal(select.value, 'solo', 'Sole org must be preselected')
  } finally {
    await view.unmount()
    delete g.fetch
  }
})

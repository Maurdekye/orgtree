// Invite files to another computer's Orgtree (docs/rust-engine/orgtree-invites.md; USER 2026-12-29 m9ef73d5bdf61, mefb2185db2f6,
// m8604b4a460f3, m4ab046b47f0e): the card, the window that explains one, and making one.
//
// Run:  node tests/run.mjs orgtreeinvites
import { flush, inAct, mountView } from './harness'
import test, { type TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { useState } from 'react'
import { fileUrl } from '../src/api'
import { AccessBadge } from '../src/canvas/accessbadge'
import { SentFileCard } from '../src/canvas/filecard'
import { InviteFileDialogHost, openInviteFileDialog, requestOfFile } from '../src/canvas/invitefiledialog'
import { inviteStatus } from '../src/canvas/orgtreeinvitecard'
import { CreateInviteDialog, OpenInvites } from '../src/canvas/orgtreeinvitemake'
import { doneSentence, givesSentence, isOrgtreeInviteName, type InviteLook, type OpenInvite } from '../src/orgtreeinvites'
import type { DoorView, RemoteAccessView, SharedOrgView } from '../src/remoteaccess'
import { accessOf } from '../src/remotes'
import { askForSettings, settingsAsked } from '../src/remotehere'
import { HomepageView } from '../src/shell/homepage'

const CODE = 'oti1_0123456789ABCDEFGHJKMNPQRS'
const FILE = JSON.stringify({ format: 'orgtree-invite', code: CODE })
const look = (extra: Partial<InviteLook> = {}): InviteLook => ({
  install: { name: 'PC1', kind: 'desktop' }, access: 'org', organizations: ['Garden shop'],
  addresses: [{ url: 'http://pc1.tail1234.ts.net:7431', net: 'tailscale', encrypted: true }, { url: 'http://192.168.1.20:7431', net: 'private', encrypted: false }],
  expires_at: '2099-01-04T20:00:00Z', expired: false, note: 'For the checkout page', standing: 'new', own_state: null, remote: null, ...extra,
})
const json = (value: unknown, status = 200) => new Response(JSON.stringify(value), { status, headers: { 'Content-Type': 'application/json' } })
Object.assign(globalThis, { CustomEvent: window.CustomEvent })

const overview = (on: boolean): RemoteAccessView => ({ computer: 'PC1', port: 7431, default_port: 7431, lan: false, orgs: shared, door: door(), full: { on, limit: 32, computers: [] } })

let n = 0
/** The engine's answers, and every request in order. */
function served(t: TestContext, seen: InviteLook | Response, accept: () => Response = () => json({ remote: { id: 'r1', name: 'PC1', access: 'org' }, happened: 'added', organizations: ['Garden shop'] })) {
  const org = `inv${++n}`, path = 'out/pc1.org-invite', href = fileUrl(org, 'maker', path), asked: { what: string; body: unknown }[] = []
  const before = globalThis.fetch
  globalThis.fetch = (async (input: unknown, init?: RequestInit) => {
    const url = String(input)
    if (url === '/api/app/records') return json({})
    asked.push({ what: `${init?.method ?? 'GET'} ${url}`, body: typeof init?.body === 'string' ? JSON.parse(init.body) : undefined })
    if (url === href) return new Response(FILE)
    if (url === '/api/remotes/invite/look') return seen instanceof Response ? seen.clone() : json(seen)
    if (url === '/api/remotes/invite') return accept()
    if (url === '/api/remote-access/invites' && init?.method === 'POST') return json({ file_name: 'pc1-8f0c12.org-invite', content: FILE, addresses: [],
      invite: { id: 'i1', access: 'org', orgs: [{ slug: 'shop', name: 'Garden shop' }], note: null, created_at: '', expires_at: '2099-01-04T20:00:00Z' } })
    if (url.startsWith('/api/remote-access/invites')) return json({ invites: [] })
    if (url === '/api/remote-access?fresh=1') return json({ ...overview(false), refusal: null })
    if (url.startsWith('/api/remote-access')) return json(overview(true))
    return json({})
  }) as typeof fetch
  t.after(() => { globalThis.fetch = before })
  return { org, path, href, asked, whats: () => asked.map((a) => a.what) }
}
const click = (el: HTMLElement) => inAct(async () => { el.click(); await flush(8) })
const dialog = () => document.body.querySelector<HTMLElement>('[role="dialog"]')
const button = (within: ParentNode, label: string) => [...within.querySelectorAll('button')].find((b) => b.textContent === label)
async function card(t: TestContext, s: ReturnType<typeof served>, name = 'pc1.org-invite') {
  const v = await mountView(<><InviteFileDialogHost defaultOrg={null} />
    <SentFileCard slug={s.org} nid="maker" file={{ name, path: s.path, bytes: 300, note: null }} /></>, (el) => el)
  t.after(() => v.unmount())
  await inAct(() => flush(8))
  return v.el
}

test('a file opened during the first setup shows its window at once, and keeps it when the setup goes away', async (t) => {
  const s = served(t, look())
  const props = { orgs: [], freshness: 'current' as const, ageMs: 0, error: null, onOpenOrg: () => {}, onCreateOrg: () => {}, onDelete: () => {} }
  let done = () => {}
  const Home = () => { const [setup, setSetup] = useState(true); done = () => setSetup(false); return <HomepageView {...props} onboarding={setup ? <p>Welcome to Orgtree</p> : null} /> }
  const v = await mountView(<Home />, (el) => el)
  t.after(() => v.unmount())
  assert.match(v.el.textContent!, /Welcome to Orgtree/)
  await inAct(async () => { openInviteFileDialog({ fileName: 'pc1.org-invite', content: FILE }); await flush(8) })
  assert.match(dialog()?.textContent ?? 'no window', /Connect to PC1/)
  await inAct(async () => { done(); await flush(8) })
  assert.doesNotMatch(v.el.textContent!, /Welcome to Orgtree/)
  assert.match(dialog()?.textContent ?? 'no window', /Connect to PC1/, 'the same window is still there')
  assert.equal(document.body.querySelectorAll('[role="dialog"]').length, 1)
  assert.deepEqual(s.whats().filter((w) => /invite/.test(w)), ['POST /api/remotes/invite/look'], 'it was read once, and nothing was connected')
})

test('the words of the two kinds, and which files are these', () => {
  for (const name of ['a.org-invite', 'A.ORGTREE-INVITE ', 'x.orgtree-invite']) assert.ok(isOrgtreeInviteName(name), name)
  for (const name of ['a.mailhub-invite', 'org-invite', 'a.org-invite.txt', null]) assert.ok(!isOrgtreeInviteName(name), String(name))
  assert.match(givesSentence(look()), /open 1 organization that runs on PC1/)
  assert.match(givesSentence(look({ access: 'full' })), /full access to the Orgtree on PC1: all its organizations, now and later, and its app settings/)
  assert.equal(accessOf({ scope: 'member' }), 'org')
  assert.equal(accessOf({}), 'full', 'an older engine\'s connection has all of it')
  assert.match(doneSentence({ remote: { id: 'r', name: 'PC1', access: 'full' }, happened: 'nothing', organizations: [] }), /already have full access/)
  const states: [Partial<InviteLook>, RegExp][] = [[{ standing: 'own', own_state: 'used' }, /^Used$/], [{ expired: true }, /^Run out/], [{}, /^Not connected$/],
    [{ standing: 'connected', remote: { id: 'r', name: 'PC1', access: 'org', state: 'connected' } }, /^Says it's from PC1, which you're connected to$/],
    [{ access: 'full', standing: 'connected', remote: { id: 'r', name: 'PC1', access: 'org', state: 'connected' } }, /with org access/]]
  for (const [extra, wanted] of states) assert.match(inviteStatus(look(extra)).text, wanted)
})

test('the badge says the kind in words and with a mark of its own', async (t) => {
  const v = await mountView(<><AccessBadge access="org" /><AccessBadge access="full" /></>, (el) => el)
  t.after(() => v.unmount())
  const [org, full] = [...v.el.querySelectorAll('.access-badge')]
  assert.deepEqual([org!.textContent, full!.textContent], ['Org access', 'Full access'])
  assert.ok(!org!.classList.contains('org'), 'that class is a row of the list of organizations: the badge would fill the row and push the name out')
  assert.notEqual(org!.querySelector('path')!.getAttribute('d'), full!.querySelector('path')!.getAttribute('d'))
})

test('the card shows what the file gives and asks only this computer; the window connects only on Connect', async (t) => {
  const s = served(t, look())
  const el = await card(t, s)
  const shown = el.querySelector<HTMLButtonElement>('button.orgtree-invitecard')!
  for (const part of ['PC1', 'Org access', 'Garden shop', 'Not connected', 'For the checkout page']) assert.ok(shown.textContent!.includes(part), `${part} in ${shown.textContent}`)
  assert.ok(!el.innerHTML.includes('oti1_'), 'the code is nowhere in the page')
  assert.deepEqual(new Set(s.whats()), new Set([`GET ${s.href}`, 'POST /api/remotes/invite/look']))
  await click(shown)
  const text = dialog()!.textContent!
  for (const part of ['Connect to PC1', 'Encrypted by Tailscale', 'Private network, not encrypted', "Connecting doesn't open this computer to anyone", 'Connect only if you know who sent it', 'keep running on PC1']) assert.ok(text.includes(part), `${part} in ${text}`)
  assert.ok(!dialog()!.innerHTML.includes('oti1_'))
  assert.ok(!s.whats().includes('POST /api/remotes/invite'), 'nothing connects by looking')
  await click(button(dialog()!, 'Connect')!)
  assert.deepEqual(s.asked.at(-1)!.what === 'POST /api/remotes/invite' ? s.asked.at(-1)!.body : s.asked.find((a) => a.what === 'POST /api/remotes/invite')!.body, { content: FILE, file_name: 'pc1.org-invite' })
  assert.match(dialog()!.textContent!, /Connected to PC1/)
})

test('full access looks like a warning, on the card and in the window; an existing connection is upgraded', async (t) => {
  const s = served(t, look({ access: 'full', standing: 'connected', remote: { id: 'r1', name: 'PC1', access: 'org', state: 'connected' } }),
    () => json({ remote: { id: 'r1', name: 'PC1', access: 'full' }, happened: 'upgraded', organizations: [] }))
  const el = await card(t, s, 'pc1.orgtree-invite')
  const shown = el.querySelector<HTMLButtonElement>('button.orgtree-invitecard.full')!
  assert.match(shown.textContent!, /Full accessAll its organizations, its app settings and provider sign-ins/)
  await click(shown)
  assert.match(dialog()!.textContent!, /The file says it comes from PC1, which you're connected to\. If PC1 confirms that, this raises that connection from org access to full access\. If it doesn't, nothing is sent or changed\./)
  assert.doesNotMatch(el.textContent! + dialog()!.textContent!, /already connected/, 'whose file it is, is not known before that computer confirmed it')
  assert.match(dialog()!.textContent!, /change its provider sign-ins/)
  await click(button(dialog()!, 'Upgrade to full access')!)
  assert.match(dialog()!.textContent!, /now has full access to PC1/)
})

test('an invite that cannot be used offers no Connect; a refusal keeps the window; a bad file is an ordinary one', async (t) => {
  const own = served(t, look({ standing: 'own', own_state: 'open' }))
  await click((await card(t, own)).querySelector<HTMLButtonElement>('button.orgtree-invitecard')!)
  assert.match(dialog()!.textContent!, /this computer's own Orgtree/)
  assert.ok(!button(dialog()!, 'Connect'))
  await click(button(dialog()!, 'Close')!)

  const used = served(t, look(), () => json({ detail: 'This invite was already used.', code: 'invite_used' }, 422))
  await click((await card(t, used)).querySelector<HTMLButtonElement>('button.orgtree-invitecard')!)
  await click(button(dialog()!, 'Connect')!)
  assert.match(dialog()!.querySelector('[role="alert"]')!.textContent!, /already used/)
  assert.ok(button(dialog()!, 'Connect'), 'the window stays')
  await click(button(dialog()!, 'Cancel')!)

  const bad = served(t, json({ detail: 'It was renamed or changed.', code: 'invite_says_less' }, 400))
  const el = await card(t, bad)
  assert.ok(!el.querySelector('.orgtree-invitecard'))
  assert.match(el.querySelector('a.filecard')!.textContent!, /renamed or changed/)
})

test('a file that is too large is refused before it is read', async () => {
  const request = await requestOfFile(new File(['x'.repeat(20_000)], 'big.org-invite'))
  assert.match(request.error!, /too large/)
  assert.equal(request.content, undefined)
})

const door = (extra: Partial<DoorView> = {}): DoorView => ({ state: 'open', reason: null, port: 7431, lan: false, local: false,
  addresses: [{ kind: 'tailscale', ip: '100.64.0.9', port: 7431, url: 'http://pc1.tail1234.ts.net:7431', encrypted: true }], ...extra })
const shared: SharedOrgView[] = [{ slug: 'shop', name: 'Garden shop', on: true, computers: 0, connected: 0, connected_now: [] }, { slug: 'web', name: 'Website', on: true, computers: 0, connected: 0, connected_now: [] }]

test('making one: the organizations are chosen, the warning is there, and the file is saved with nothing of it left', async (t) => {
  const s = served(t, look())
  const saved: string[] = []
  const before = window.URL.createObjectURL
  Object.assign(window.URL, { createObjectURL: () => 'blob:x', revokeObjectURL: () => {} })
  t.after(() => { Object.assign(window.URL, { createObjectURL: before }) })
  const onDownload = (e: Event) => { const a = (e.target as Element).closest?.('a[download]'); if (a) { saved.push(a.getAttribute('download')!); e.preventDefault() } }
  document.addEventListener('click', onDownload, true)
  t.after(() => document.removeEventListener('click', onDownload, true))
  const v = await mountView(<CreateInviteDialog slug="shop" shared={shared} door={door()} toast={() => {}} close={() => {}} made={() => {}} />, (el) => el)
  t.after(() => v.unmount())
  assert.match(dialog()!.textContent!, /Treat the file like a password until it has been used/)
  const boxes = [...dialog()!.querySelectorAll<HTMLInputElement>('input[type="checkbox"]')]
  assert.deepEqual(boxes.map((b) => b.checked), [true, false])
  await click(boxes[0]!)
  assert.ok(button(dialog()!, 'Create file')!.disabled, 'an invite to nothing is not made')
  await click(boxes[1]!)
  await click(button(dialog()!, 'Create file')!)
  assert.deepEqual(s.asked.find((a) => a.what === 'POST /api/remote-access/invites')!.body, { access: 'org', orgs: ['web'], valid: '1d' })
  assert.deepEqual(saved, ['pc1-8f0c12.org-invite'])
  assert.match(dialog()!.textContent!, /works once, for one computer/)
  assert.ok(!document.body.innerHTML.includes('oti1_'))
})

test('without an address other computers reach, the tunnel\'s is asked for', async (t) => {
  served(t, look())
  const v = await mountView(<CreateInviteDialog slug="shop" shared={shared} door={door({ local: true, addresses: [{ kind: 'local', ip: '127.0.0.1', port: 7431, url: 'http://127.0.0.1:7431', encrypted: false }] })} toast={() => {}} close={() => {}} made={() => {}} />, (el) => el)
  t.after(() => v.unmount())
  assert.match(dialog()!.textContent!, /listens only on itself/)
  assert.ok(button(dialog()!, 'Create file')!.disabled)
  assert.ok(dialog()!.querySelector('input[aria-label="Address of your tunnel or proxy"]'))
})

test('open invites are listed with their kind and are taken back after a question', async (t) => {
  const s = served(t, look())
  const open: OpenInvite[] = [{ id: 'i1', access: 'org', orgs: [{ slug: 'shop', name: 'Garden shop' }], note: null, created_at: '', expires_at: '2099-01-04T20:00:00Z' }]
  let left: OpenInvite[] | null = null
  const v = await mountView(<OpenInvites invites={open} busy={false} changed={(i) => { left = i }} fail={() => {}} />, (el) => el)
  t.after(() => v.unmount())
  assert.match(v.el.textContent!, /Org access Garden shop/)
  await click(button(v.el, 'Revoke')!)
  assert.equal(left, null, 'asked first')
  await click(button(dialog()!, 'Revoke')!)
  assert.deepEqual([s.whats().at(-1), left], ['DELETE /api/remote-access/invites/i1', []])
})

test('full access is the second choice, asks for a yes of its own, and switches itself on first', async (t) => {
  const s = served(t, look())
  Object.assign(window.URL, { createObjectURL: () => 'blob:x', revokeObjectURL: () => {} })
  const v = await mountView(<CreateInviteDialog slug="shop" shared={shared} door={door()} fullOn={false} toast={() => {}} close={() => {}} made={() => {}} />, (el) => el)
  t.after(() => v.unmount())
  const kinds = [...dialog()!.querySelectorAll<HTMLInputElement>('input[type="radio"]')]
  assert.deepEqual(kinds.map((k) => k.checked), [true, false], 'org access is chosen first')
  assert.doesNotMatch(dialog()!.textContent!, /provider sign-ins/)
  await click(kinds[1]!)
  assert.match(dialog()!.querySelector('.orgtree-full-warning')!.textContent!, /every organization, now and later, change the app settings and use the provider sign-ins/)
  assert.ok(button(dialog()!, 'Create file')!.disabled, 'not before the yes')
  const sure = dialog()!.querySelector<HTMLInputElement>('.access-sure input')!
  await click(sure)
  await click(button(dialog()!, 'Create file')!)
  const changes = s.asked.filter((a) => !a.what.startsWith('GET'))
  assert.deepEqual(changes, [{ what: 'PUT /api/remote-access/full', body: { on: true } }, { what: 'POST /api/remote-access/invites', body: { access: 'full', valid: '1d' } }])
})

test('a full invite from a desktop says what stays with its owner', async (t) => {
  const s = served(t, look({ access: 'full' }))
  const el = await card(t, s, 'pc1.orgtree-invite')
  await click(el.querySelector<HTMLElement>('.orgtree-invitecard button, button.orgtree-invitecard, .orgtree-invitecard')!)
  assert.match(dialog()!.textContent!, /can't invite others there or change its remote access/)
})

test('App settings asked for in another window are shown once, by the window that was asked', () => {
  askForSettings('shop')
  assert.equal(settingsAsked('web'), false)
  assert.equal(settingsAsked(null), false)
  assert.equal(settingsAsked('shop'), true)
  assert.equal(settingsAsked('shop'), false, 'used up')
  localStorage.setItem('orgtree-open-app-settings', JSON.stringify({ alias: 'shop', at: Date.now() - 120_000 }))
  assert.equal(settingsAsked('shop'), false, 'too old')
})

// A `.mailhub-invite` file in a chat or mail shows its hub and joins through the join dialog (USER 2026-12-28 me0871d357609,
// m7512c57d3a0d, m06b46de8f2b7).
import { flush, inAct, mountView } from './harness'
import test, { type TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { fileUrl } from '../src/api'
import { SentFileCard } from '../src/canvas/filecard'
import { AgentFilesView } from '../src/canvas/files'
import { InviteFileDialogHost } from '../src/canvas/invitefiledialog'
import { MailAttachments } from '../src/canvas/mail'
import { publishOrgHubs } from '../src/canvas/orghubs'
import { SegmentAttachments } from '../src/events/segments'
import type { NetHub } from '../src/types'

const CODE = 'mhi1_secret_never_shown_1234'
const invite = (extra: Record<string, unknown> = {}) => JSON.stringify({
  format: 'orgtree-mailhub-invite', version: 1, invite: CODE, hub_name: 'Garden hub', hubs: ['https://garden.example.com'],
  expires_at: '2099-01-04T20:00:00Z', ...extra,
})
const hub = (extra: Partial<NetHub> = {}): NetHub => ({
  id: 'h1', address: 'https://garden.example.com', enabled: true, name: 'My garden', version: '2.13.0', connected: true, queued: 0, roster: [], ...extra,
}) as NetHub
const json = (value: unknown, status = 200) => new Response(JSON.stringify(value), { status, headers: { 'Content-Type': 'application/json' } })

// node has a class of this name too, and the page's window takes only its own
Object.assign(globalThis, { CustomEvent: window.CustomEvent })

let n = 0
/** One file under an address of its own (the card remembers by address), served by a stub that lists every request. */
function served(t: TestContext, content: string | (() => Response), accept: () => Response = () => json({ ok: true, address: 'https://garden.example.com', hub_name: 'Garden hub' })) {
  const org = `org${++n}`, path = `out/garden.mailhub-invite`, href = fileUrl(org, 'maker', path), asked: string[] = []
  const before = globalThis.fetch
  globalThis.fetch = (async (input: unknown, init?: RequestInit) => {
    const url = String(input)
    // the app's own list of other computers, read by every page
    if (url !== '/api/app/records') asked.push(`${init?.method ?? 'GET'} ${url}`)
    if (url === href) return typeof content === 'string' ? new Response(content) : content()
    if (url === '/api/desktop/hub') return json({ status: { addresses: ['http://127.0.0.1:7370', 'http://192.0.2.7:7370', 'http://desk.tail.example:7371'] } })
    if (url === '/api/orgs') return json([{ slug: 'other', name: 'Other' }, { slug: org, name: 'Mine' }])
    if (url.endsWith('/net/accept-invite')) return accept()
    return json({})
  }) as typeof fetch
  t.after(() => { globalThis.fetch = before })
  return { org, path, href, asked }
}
type Served = ReturnType<typeof served>
async function card(t: TestContext, s: Served, name = 'garden.mailhub-invite', bytes = 300) {
  const v = await mountView(<><InviteFileDialogHost defaultOrg="other" />
    <SentFileCard slug={s.org} nid="maker" file={{ name, path: s.path, bytes, note: null }} /></>, el => el)
  t.after(() => v.unmount())
  await inAct(() => flush(8))
  return v.el
}
const button = (el: Element) => el.querySelector<HTMLButtonElement>('button.invitecard')!
const click = (el: HTMLElement) => inAct(async () => { el.click(); await flush(8) })
const dialog = () => document.body.querySelector<HTMLElement>('[role="dialog"]')
const inDialog = (label: string) => [...dialog()!.querySelectorAll('button')].find(b => b.textContent === label)!

test('IC1 the card shows the hub, its address, the encryption, the expiry and the state, asks only for the file, and never shows the code', async t => {
  const s = served(t, invite({ hubs: ['https://garden.example.com', 'http://192.0.2.7:7370'] }))
  publishOrgHubs(s.org, [])
  const el = await card(t, s), text = button(el).textContent!
  for (const part of ['Mail hub invite', 'Garden hub', 'https://garden.example.com Encrypted', 'http://192.0.2.7:7370 Not encrypted', 'Not joined']) assert.ok(text.includes(part), `${part} in ${text}`)
  assert.match(text, /Expires .*2099/)
  assert.ok(!el.innerHTML.includes('mhi1_'), 'the code is nowhere in the page')
  assert.deepEqual(s.asked, [`GET ${s.href}`], 'nothing but the file, from this engine')
  assert.ok([...button(el).querySelectorAll('.mono-sm')].every(x => x.getAttribute('data-streamer-field') === 'ip'), 'streamer mode hides the addresses')
})

test('IC2 a click opens the join dialog with the chat\'s organization chosen; only Join joins, and the card then says so', async t => {
  let answer: (r: Response) => void = () => {}
  const s = served(t, invite(), () => null as unknown as Response)
  const plain = globalThis.fetch
  globalThis.fetch = ((input: unknown, init?: RequestInit) => String(input).endsWith('/net/accept-invite')
    ? (s.asked.push(`POST ${input}`), new Promise<Response>(done => { answer = done })) : plain(input as string, init)) as typeof fetch
  publishOrgHubs(s.org, [])
  const el = await card(t, s)
  await click(button(el))
  assert.match(dialog()!.textContent!, /Join secure mail hub/)
  assert.equal(dialog()!.querySelector('select')!.value, s.org)
  assert.ok(!s.asked.some(a => a.startsWith('POST')), 'nothing is joined yet')
  await click(inDialog('Join'))
  assert.deepEqual(s.asked.filter(a => a.startsWith('POST')), [`POST /api/orgs/${s.org}/net/accept-invite`])
  assert.match(button(el).textContent!, /Joining…/)
  await inAct(async () => { answer(json({ ok: true, address: 'https://garden.example.com' })); await flush(8) })
  assert.equal(dialog(), null)
  await inAct(() => publishOrgHubs(s.org, [hub()]))
  assert.match(button(el).textContent!, /My garden.*Connected · hub version 2\.13\.0/)
})

test('IC3 a hub the organization has is found by address, never by the hub id in the file', async t => {
  const s = served(t, invite({ hubs: ['https://stranger.example.net'], hub_id: 'hub-mine' }))
  publishOrgHubs(s.org, [hub({ hub_id: 'hub-mine' } as Partial<NetHub>)])
  const el = await card(t, s)
  assert.match(button(el).textContent!, /Garden hub.*stranger.*Not joined/)
  await inAct(() => publishOrgHubs(s.org, [hub({ address: 'https://stranger.example.net/', connected: false, error: 'connection refused' })]))
  assert.match(button(el).textContent!, /My garden.*Retrying — connection refused/)
  assert.ok(button(el).querySelector('.oi-dot.mix'))
  await inAct(() => publishOrgHubs(s.org, [hub({ address: 'https://stranger.example.net', connected: false, token_error: 'hub_token_expired' } as Partial<NetHub>)]))
  assert.match(button(el).textContent!, /Access token expired/)
})

test('IC3b an invite for the hub hosted on this computer shows the organization\'s state with it, by the hub\'s own settings and never by the file', async t => {
  const local = hub({ id: 'local', address: 'http://127.0.0.1:7370', name: 'Desk hub' })
  // a file may claim anything: another address with this hub's name and id stays a stranger's
  const claims = served(t, invite({ hubs: ['https://stranger.example.net'], hub_name: 'Desk hub', hub_id: 'own-id' }))
  publishOrgHubs(claims.org, [local])
  assert.match(button(await card(t, claims)).textContent!, /Not joined/)
  assert.ok(claims.asked.includes('GET /api/desktop/hub'), 'the engine says where its own hub answers')
  const s = served(t, invite({ hubs: ['http://desk.tail.example:7371'], hub_name: 'x' }))
  publishOrgHubs(s.org, [local])
  const el = await card(t, s)
  assert.match(button(el).textContent!, /Desk hub.*http:\/\/desk\.tail\.example:7371.*Connected/)
  // an organization that does not use this computer's hub has not joined it
  await inAct(() => publishOrgHubs(s.org, [hub({ address: 'https://elsewhere.example' })]))
  assert.match(button(el).textContent!, /Not joined/)
})

test('IC4 a file without an address says so and gives no state, until it was joined from here', async t => {
  const s = served(t, invite({ hubs: undefined, hub_name: undefined }))
  publishOrgHubs(s.org, [hub({ connected: false })])
  const el = await card(t, s)
  assert.match(button(el).textContent!, /Mail hub.*No address in the file\. You enter it when you join\./)
  assert.doesNotMatch(button(el).textContent!, /Not joined/)
  await click(button(el))
  const input = dialog()!.querySelector<HTMLInputElement>('input[aria-label="Hub address"]')!
  await inAct(async () => {
    Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value')!.set!.call(input, 'garden.example.com')
    input.dispatchEvent(new Event('input', { bubbles: true })); await flush(2)
  })
  await click(inDialog('Continue'))
  await click(inDialog('Join'))
  await inAct(() => publishOrgHubs(s.org, [hub()]))
  assert.match(button(el).textContent!, /My garden.*https:\/\/garden\.example\.com.*Connected/)
  assert.doesNotMatch(button(el).textContent!, /No address/)
})

test('IC5 an error stays on the card until the hub is connected; a stranger\'s words cannot turn the text around', async t => {
  const s = served(t, invite({ hub_name: 'Gar\u202eden\u2066 hub' }), () => json({ detail: 'This invite \u202ehas already been used.' }, 400))
  publishOrgHubs(s.org, [])
  const el = await card(t, s)
  await click(button(el))
  await click(inDialog('Join'))
  assert.match(dialog()!.textContent!, /already been used/)
  await click(inDialog('Cancel'))
  assert.match(button(el).textContent!, /Garden hub.*Not joined.*This invite has already been used\./)
  assert.doesNotMatch(document.body.textContent!, /[\u202a-\u202e\u2066-\u2069]/)
  await inAct(() => publishOrgHubs(s.org, [hub()]))
  assert.doesNotMatch(button(el).textContent!, /already been used/)
})

test('IC6 an expired invite says so, and more than three addresses are counted', async t => {
  const s = served(t, invite({ expires_at: '2020-01-04T20:00:00Z', hubs: [1, 2, 3, 4, 5].map(i => `https://h${i}.example.com`) }))
  publishOrgHubs(s.org, [hub({ address: 'https://h5.example.com' })])
  const text = button(await card(t, s)).textContent!
  assert.match(text, /Expired \(.*2020/)
  assert.match(text, /h5\.example\.com.*h1\.example\.com.*h2\.example\.com.*2 more addresses/, 'the address in use comes first')
  assert.doesNotMatch(text, /h3\.example/)
})

for (const [what, name, bytes, content, note] of [
  ['a damaged file', 'x.mailhub-invite', 300, '{"format":"orgtree-mailhub-invite"', 'Not a valid invite file'],
  ['a file that is not text', 'x.mailhub-invite', 300, () => new Response(new Uint8Array([0xff, 0xfe, 0x7b, 0x00])), 'Not a valid invite file'],
  ['a newer format', 'x.mailhub-invite', 300, invite({ version: 2 }), 'Update Orgtree to join with this invite'],
  ['a file that says less than it holds', 'x.mailhub-invite', undefined, () => new Response(' '.repeat(17_000), { headers: { 'Content-Length': '17000' } }), 'Not a valid invite file'],
  ['a file over 16 KiB', 'x.mailhub-invite', 17_000, invite(), null],
  ['another JSON file', 'invite.json', 300, invite(), null],
] as const) test(`IC7 ${what} keeps the ordinary file card${note ? ' with a note' : ', and is not read'}`, async t => {
  const s = served(t, content)
  const el = await card(t, s, name, bytes as number)
  assert.equal(button(el), null)
  const plain = el.querySelector<HTMLAnchorElement>('a.filecard')!
  assert.equal(plain.getAttribute('href'), s.href)
  assert.ok(plain.textContent!.includes(name))
  if (note) assert.ok(plain.textContent!.includes(note), plain.textContent!)
  else assert.deepEqual(s.asked, [])
})

test('IC8 the name counts in any letter case, and a file that could not be fetched is asked for again by a click', async t => {
  let up = false
  const s = served(t, () => up ? new Response(invite()) : new Response('', { status: 503 }))
  publishOrgHubs(s.org, [])
  const el = await card(t, s, 'Garden.MailHub-Invite')
  assert.match(button(el).textContent!, /Garden\.MailHub-Invite.*Couldn't load this invite\. Click to try again/)
  up = true
  await click(button(el))
  assert.match(button(el).textContent!, /Garden hub/)
  assert.ok(dialog(), 'and the click opens the dialog')
  await click(inDialog('Cancel'))
})

test('IC9 the context menu joins or opens, and downloads the file', async t => {
  const s = served(t, invite())
  publishOrgHubs(s.org, [])
  const el = await card(t, s)
  const menu = async () => {
    await inAct(async () => { button(el).dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 5, clientY: 5 })); await flush(4) })
    return [...document.querySelectorAll<HTMLElement>('[role="menuitem"]')]
  }
  let items = await menu()
  assert.deepEqual(items.map(i => i.textContent), ['Join hub…', 'Download'])
  await click(items[1]!)
  assert.ok(s.asked.includes(`HEAD ${s.href}`), 'the ordinary download')
  await inAct(() => publishOrgHubs(s.org, [hub()]))
  items = await menu()
  assert.equal(items[0]!.textContent, 'Open invite…')
  await click(items[0]!)
  assert.ok(dialog())
  await click(inDialog('Cancel'))
})

test('IC10 mail, transcript mail and the Files tab show the same card', async t => {
  const s = served(t, invite())
  const file = { name: 'garden.mailhub-invite', path: s.path, bytes: 300 }
  const plain = globalThis.fetch
  globalThis.fetch = ((input: unknown, init?: RequestInit) => /\/files(\?|$)/.test(String(input))
    ? Promise.resolve(json({ node: 'maker', files: [{ ...file, delivery_id: 'd1', note: null, at: '2026-12-28T08:00:00Z' }], next_cursor: null }))
    : plain(input as string, init)) as typeof fetch
  publishOrgHubs(s.org, [])
  for (const view of [
    <MailAttachments m={{ id: 'm1', attachments: [file] } as never} fileHref={p => fileUrl(s.org, 'maker', p)} />,
    <SegmentAttachments values={[file]} slug={s.org} nid="maker" />,
    <AgentFilesView slug={s.org} nid="maker" />,
  ]) {
    const v = await mountView(view, el => el)
    await inAct(() => flush(6))
    assert.match(button(v.el)?.textContent ?? '', /Garden hub.*Not joined/)
    await v.unmount()
  }
})

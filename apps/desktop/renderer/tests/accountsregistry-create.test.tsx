import { flush, inAct, mountView } from './harness'
import test from 'node:test'
import type { TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import path from 'node:path'

declare const __SRC_DIR__: string
import { AccountsPanel } from '../src/canvas/accounts'
import { clearHostOs, noteHostOs } from '../src/hostos'

const account = (id: string, provider = 'claude', auth = 'authenticated') => ({
  id, provider, label: id, credential: { kind: 'managed', path: 'C:/fixture/' + id },
  identity: { email: id + '@example.test' }, auth, tint_ordinal: 1,
  standing: { auth, state: 'ready', marks: { fable: { until: 2000000000, provenance: 'observed' } } }, bound: [],
})
async function setup(t: TestContext, initial = [account('existing-claude'), account('existing-codex', 'openai')], opts?: { agyVersion?: string | null }) {
  const oldFetch = globalThis.fetch
  const calls: { url: string; method: string; body: string }[] = []
  const notices: string[][] = []
  const state = { rows: initial, alien: false, failPost: false, closed: false }
  globalThis.fetch = (async (url: string, init?: RequestInit) => {
    const method = init?.method || 'GET'
    calls.push({ url: String(url), method, body: String(init?.body || '') })
    let body: unknown = {}
    if (String(url).endsWith('/providers')) body = { providers: ['claude', 'openai', 'google'].map((id,i) => ({
      id, label: ['Claude', 'Codex', 'Antigravity'][i], cli: id,
      status: { installed: true, connected: true, ...(id === 'google' && opts?.agyVersion !== undefined ? { version: opts.agyVersion } : {}) },
      tiers: [], hire_enabled: true,
    })) }
    else if (String(url).endsWith('/identity')) body = { auth: 'unauthenticated' }
    else if (String(url) === '/api/host') body = { os: 'windows' }
    else if (String(url) === '/api/accounts' && method === 'POST') {
      if (state.failPost) return new Response(JSON.stringify({ detail: 'Folder does not exist' }), { status: 422 })
      const input = JSON.parse(String(init?.body))
      const row = account('new-' + input.provider, input.provider, 'unauthenticated')
      state.rows.push(row); body = row
    } else if (String(url) === '/api/accounts') body = state.alien ? {} : { accounts: state.rows }
    return new Response(JSON.stringify(body), { status: 200, headers: { 'Content-Type': 'application/json' } })
  }) as typeof fetch
  const desk = window as unknown as { orgtreeDesktop?: unknown }
  desk.orgtreeDesktop = { getProviderLoginStatus: async () => ({ phase: 'idle' }), getPreferences: async () => ({}), onEvent: () => () => {} }
  noteHostOs('windows')
  const view = await mountView(<AccountsPanel toast={lines => { notices.push(lines) }} close={() => { state.closed = true }} />, el => el)
  t.after(async () => { await view.unmount(); globalThis.fetch = oldFetch; delete desk.orgtreeDesktop; clearHostOs() })
  await inAct(async () => { await flush() })
  return { view, state, calls, notices }
}
const button = (root: ParentNode, label: string) => [...root.querySelectorAll('button')].find(b => (b.getAttribute('aria-label') ?? b.textContent) === label)!
const lane = (provider: string) => document.querySelector('.prov-' + provider)!.closest('.acct-provider-group')!
const dialog = () => document.querySelector<HTMLElement>('.add-account-dialog')!
async function open(provider: string) {
  await inAct(async () => { button(lane(provider), 'Add secondary account').click(); await flush() })
  assert.ok(dialog())
}
async function input(value: string) {
  const field = dialog().querySelector<HTMLInputElement>('input')!
  await inAct(() => {
    Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value')!.set!.call(field, value)
    field.dispatchEvent(new Event('input', { bubbles: true }))
  })
}

test('three provider headers own add controls and account rows, with one registry read and no usage', async t => {
  const { calls } = await setup(t)
  assert.equal(document.querySelectorAll('.acct-provider-head button:not(.set-toggle)').length >= 3, true)
  for (const provider of ['claude', 'openai', 'google']) assert.ok(button(lane(provider), 'Add secondary account'))
  assert.equal(lane('claude').querySelectorAll('.account-row').length, 2)  // the native sign-in (default) + the registry row — decision 41
  assert.match(lane('claude').textContent!, /existing-claude/)
  assert.doesNotMatch(lane('claude').textContent!, /existing-codex/)
  assert.match(lane('openai').textContent!, /existing-codex/)
  assert.equal(calls.filter(c => c.url === '/api/accounts').length, 1)
  assert.equal(calls.some(c => c.url.endsWith('/usage')), false)
  assert.equal(document.querySelector('.provider-accounts details'), null)
})

test('creating a managed Codex account renders in Codex with sign-in and closes only its dialog', async t => {
  const { state, calls } = await setup(t)
  await open('openai')
  await inAct(async () => { button(dialog(), 'Create managed account').click(); await flush() })
  assert.deepEqual(JSON.parse(calls.find(c => c.url === '/api/accounts' && c.method === 'POST')!.body), { provider: 'openai', kind: 'managed' })
  assert.equal(dialog(), null)
  assert.equal(state.closed, false)
  const row = [...lane('openai').querySelectorAll('.account-row')].find(r => r.textContent?.includes('new-openai'))!
  assert.ok(row)
  assert.ok(button(row, 'Sign in'))
  assert.doesNotMatch(lane('claude').textContent!, /new-openai/)
})

test('Antigravity replaces unsupported profile setup with an accessible upstream issue link', async t => {
  await setup(t)
  await open('google')
  const current = dialog()
  assert.deepEqual([...current.querySelectorAll('section.account-add-option h4')].map(h => h.textContent), [
    'A second Antigravity subscription is not possible yet', 'Use an API key',
  ])
  // the frame's own title-bar controls (its X) precede the body: its first action is the API-key one
  assert.equal([...current.querySelectorAll('button')].find(b => !b.closest('.modalpin-bar'))?.textContent,
    'Add API-key account', 'the supported API-key account control remains available')
  assert.equal(current.querySelector('input[aria-label="Profile folder"]'), null,
    'the unsupported profile-folder input is absent')
  assert.equal(button(current, 'Create managed account'), undefined,
    'the unsupported managed-account control is absent')
  assert.equal(button(current, 'Browse...'), undefined,
    'the unsupported folder picker is absent')
  assert.equal(button(current, 'Import folder'), undefined,
    'the unsupported folder import control is absent')

  const link = current.querySelector<HTMLAnchorElement>('.account-upstream-link')
  assert.ok(link, 'the upstream support link is present')
  assert.equal(link?.href, 'https://github.com/google-antigravity/antigravity-cli/issues/381')
  assert.equal(link?.target, '_blank')
  assert.equal(link?.rel, 'noopener noreferrer')
  assert.ok((link?.textContent ?? '').includes('issue #381'), 'the issue link is clearly labelled')
  assert.equal(link?.tabIndex, 0, 'the link is keyboard reachable')
  assert.equal(current.getAttribute('role'), 'dialog', 'the modal remains a dialog')
  assert.equal(current.getAttribute('aria-label'), 'Add secondary Antigravity account')
})

// docket antigravity-multi-account-support-via-isolated-p: two user-approved
// probes (Antigravity CLI 1.3.5, 2026-10-16) measured that a separate profile
// folder still reads the one Windows Credential Manager sign-in
test('Antigravity states the measured one-sign-in-per-Windows-user limit before any second sign-in', async t => {
  await setup(t)
  await open('google')
  const text = dialog().textContent!
  assert.match(text, /one Google sign-in per Windows user/)
  assert.match(text, /Windows Credential Manager/)
  assert.match(text, /would replace your default Antigravity sign-in/)
  assert.doesNotMatch(text, /waiting on upstream/, 'the old wording that blamed only missing upstream support is gone')
  assert.doesNotMatch(text, /Importing a folder/, 'no folder import is offered, so none is described')
  assert.equal(button(dialog(), 'Sign in'), undefined, 'no second Antigravity sign-in is offered')
})

test('an Antigravity subscription row says it runs only when its sign-in is its own; an API-key row does not', async t => {
  const keyRow = { ...account('google-4', 'google'), mode: 'apikey', credential: { kind: 'apikey', token_ref: 'google-4' } }
  await setup(t, [account('google-2', 'google'), keyRow])
  const rows = [...lane('google').querySelectorAll('.account-row')]
  const sub = rows.find(r => r.textContent?.includes('google-2'))!
  const key = rows.find(r => r.textContent?.includes('google-4'))!
  assert.match(sub.textContent!, /one Google sign-in per Windows user/)
  assert.match(sub.textContent!, /signed in separately from your default account/)
  assert.doesNotMatch(key.textContent!, /one Google sign-in per Windows user/)
  assert.doesNotMatch(lane('google').textContent!, /not supported yet/)
})

test('folder import retains input on failure and creates its row in the selected provider on retry', async t => {
  const { state, calls } = await setup(t)
  await open('claude')
  assert.equal(button(dialog(), 'Import folder').disabled, true)
  await input('  C:/existing-profile  ')
  state.failPost = true
  await inAct(async () => { button(dialog(), 'Import folder').click(); await flush() })
  assert.match(dialog().textContent!, /Folder does not exist/)
  assert.equal(dialog().querySelector('input')!.value, '  C:/existing-profile  ')
  state.failPost = false
  await inAct(async () => { button(dialog(), 'Import folder').click(); await flush() })
  assert.deepEqual(JSON.parse(calls.filter(c => c.url === '/api/accounts' && c.method === 'POST').at(-1)!.body), { provider: 'claude', kind: 'imported', path: 'C:/existing-profile' })
  assert.equal(dialog(), null)
  assert.match(lane('claude').textContent!, /new-claude/)
})

test('Escape closes the add dialog without closing settings; changing providers starts with an empty path', async t => {
  const { state } = await setup(t)
  await open('claude'); await input('C:/draft')
  await inAct(() => { window.dispatchEvent(new window.KeyboardEvent('keydown', { key: 'Escape' })) })
  assert.equal(dialog(), null)
  assert.equal(state.closed, false)
  await open('google')
  assert.equal(dialog().querySelector('input')!.value, '')
  assert.match(dialog().textContent!, /Antigravity/)
})

test('refresh queries stable account id but reports its displayed label', async t => {
  const { calls, notices } = await setup(t, [{ ...account('claude-4'), label: 'claude-0' }])
  await inAct(async () => { button(lane('claude'), 'Refresh').click(); await flush() })
  assert.ok(calls.some(c => c.url === '/api/accounts/claude-4/identity'))
  assert.deepEqual(notices, [['claude-4 · claude-4@example.test: unauthenticated']])
})

 test('an unreadable account registry stays visible as an error and retry restores the provider rows', async t => {
  const { state } = await setup(t)
  state.alien = true
  await inAct(async () => { button(lane('claude'), 'Refresh').click(); await flush() })
  assert.match(document.body.textContent!, /Could not load the account list/)
  assert.match(lane('claude').textContent!, /existing-claude/)
  state.alien = false
  await inAct(async () => { button(document.body, 'Retry').click(); await flush() })
  assert.doesNotMatch(document.body.textContent!, /Could not load the account list/)
  assert.equal(lane('claude').querySelectorAll('.account-row').length, 2)  // the native sign-in (default) + the registry row — decision 41
 })

test('Antigravity >= 1.5.30 offers Sign in with Google, profile import with copy-by-default, and API key', async t => {
  const { calls } = await setup(t, [account('existing-claude')], { agyVersion: '1.5.30' })
  await open('google')
  const current = dialog()
  assert.deepEqual([...current.querySelectorAll('section.account-add-option h4')].map(h => h.textContent), [
    'Sign in with Google', 'Import a profile folder', 'Use an API key',
  ])
  assert.equal(current.querySelector('.account-upstream-link'), null, 'issue #381 block is gone on >= 1.5.30')
  const copyBox = current.querySelector<HTMLInputElement>('input[type="checkbox"]')
  assert.ok(copyBox && copyBox.checked === true, 'copy credentials checkbox defaults to checked')

  // Sign in with Google creates a managed Antigravity profile and its row offers Sign in without the one-signin block note.
  await inAct(async () => { button(current, 'Sign in with Google').click(); await flush() })
  assert.deepEqual(JSON.parse(calls.find(c => c.url === '/api/accounts' && c.method === 'POST')!.body), { provider: 'google', kind: 'managed' })
  assert.equal(dialog(), null)
  const row = [...lane('google').querySelectorAll('.account-row')].find(r => r.textContent?.includes('new-google'))!
  assert.ok(row, 'new Antigravity row rendered')
  assert.ok(button(row, 'Sign in'), 'secondary Antigravity row offers Sign in on >= 1.5.30')
  assert.equal(row.querySelector('.agy-one-signin'), null, 'old one-sign-in-only block note is absent on >= 1.5.30')

  // Import a profile folder sends copy: true by default, and copy: false when unchecked.
  await open('google')
  await input('  C:/synthetic-probe/acct2-gemini  ')
  await inAct(async () => { button(dialog(), 'Import folder').click(); await flush() })
  assert.deepEqual(
    JSON.parse(calls.filter(c => c.url === '/api/accounts' && c.method === 'POST').at(-1)!.body),
    { provider: 'google', kind: 'imported', path: 'C:/synthetic-probe/acct2-gemini', copy: true },
  )

  await open('google')
  const box2 = dialog().querySelector<HTMLInputElement>('input[type="checkbox"]')!
  await inAct(async () => { box2.click(); await flush() })
  assert.equal(box2.checked, false)
  await input('C:/synthetic-probe/acct3-gemini')
  await inAct(async () => { button(dialog(), 'Import folder').click(); await flush() })
  assert.deepEqual(
    JSON.parse(calls.filter(c => c.url === '/api/accounts' && c.method === 'POST').at(-1)!.body),
    { provider: 'google', kind: 'imported', path: 'C:/synthetic-probe/acct3-gemini', copy: false },
  )
})

test('Antigravity < 1.5.30 keeps the old one-sign-in message and API key only', async t => {
  await setup(t, [account('google-2', 'google')], { agyVersion: '1.5.29' })
  const sub = [...lane('google').querySelectorAll('.account-row')].find(r => r.textContent?.includes('google-2'))!
  assert.ok(sub.querySelector('.agy-one-signin'), 'old CLI keeps the one-sign-in note on existing rows')
  assert.equal(button(sub, 'Sign in'), undefined, 'old CLI does not offer secondary Sign in')
  await open('google')
  const current = dialog()
  assert.deepEqual([...current.querySelectorAll('section.account-add-option h4')].map(h => h.textContent), [
    'A second Antigravity subscription is not possible yet', 'Use an API key',
  ])
  assert.ok(current.querySelector('.account-upstream-link'), 'issue #381 link stays on < 1.5.30')
})

// USER 2026-12-18 15:59:35Z m970c4d4ba6f5 "small ui bug btw": the Copy credentials checkbox sat centred on its
// own line above its label (@ticket:orgtree/add-secondary-antigravity-account-copy-credentia). It is the
// shared settings checkbox row (SetToggle, like "Fall back to Claude API-key accounts"), and the dialog's
// generic stacked-field rules (label grid, input width 100%) leave that row and checkboxes alone.
test('the Copy credentials checkbox is a settings checkbox row beside its label, untouched by the field rules', async t => {
  await setup(t, [account('existing-claude')], { agyVersion: '1.5.30' })
  await open('google')
  const box = dialog().querySelector<HTMLInputElement>('input[type="checkbox"]')!
  const row = box.closest('.set-row')
  assert.ok(row, 'checkbox sits in a shared .set-row')
  assert.equal(row!.querySelector('.set-label')?.textContent, "Copy credentials into Orgtree's profiles folder")
  assert.equal(box.getAttribute('aria-label'), "Copy credentials into Orgtree's profiles folder")
  assert.match(row!.querySelector('.set-state')?.textContent ?? '', /^on$/)
  const css = readFileSync(path.join(__SRC_DIR__, 'styles.css'), 'utf8')
  const rule = (sel: string) => css.split(/\r?\n/).some(l => l.startsWith(sel + '{') || l.startsWith(sel + ' {'))
  assert.equal(rule('.account-add-option label'), false, 'the stacked-field label rule must not match .set-row labels')
  assert.equal(rule('.account-add-option input'), false, 'the full-width input rule must not match checkboxes')
  assert.ok(rule('.account-add-option label:not(.set-row)'), 'stacked fields keep their grid label')
  assert.ok(rule('.account-add-option input:not([type="checkbox"])'), 'text fields keep full width')
})

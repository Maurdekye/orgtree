import { flush, inAct, mountView } from './harness'
import test from 'node:test'
import assert from 'node:assert/strict'
import { clearProviderDiscovery, getProviders, peekProviders, setProviderEnabled } from '../src/api'
import { AccountsPanel } from '../src/canvas/accounts'
import { ThemeSetting } from '../src/themes'
import { PROVIDER_THEME_PRESETS } from '../../../../packages/contracts/visual-theme'
import type { ProvidersPayload } from '../src/types'

const payload = (label: string): ProvidersPayload => ({ providers: [{
  id: 'claude', label, cli: 'Claude Code', tiers: [], hire_enabled: true,
  status: { installed: true, connected: true, version: label },
}] } as ProvidersPayload)
const response = (body: unknown) => ({ ok: true, headers: new Headers(), json: async () => body }) as Response

test('theme menu follows rendered Providers order with Custom last', async t => {
  clearProviderDiscovery()
  const old = globalThis.fetch
  localStorage.clear()
  t.after(() => { globalThis.fetch = old; clearProviderDiscovery(); localStorage.clear() })
  const ids = ['claude', 'openai', 'google', 'muse', 'openrouter', 'langserver']
  // Discovery arrival order cannot reorder the two settings surfaces.
  globalThis.fetch = async url => response(String(url) === '/api/providers'
    ? { providers: [...ids].reverse().map(id => ({ id, label: id, cli: id, tiers: [], hire_enabled: true,
        status: { installed: true, connected: true } })) }
    : String(url).includes('/accounts') ? { accounts: [], aliases: {} } : {})
  const view = await mountView(<><AccountsPanel close={() => {}} toast={() => {}} /><ThemeSetting /></>, el => el)
  t.after(() => view.unmount())
  await inAct(async () => { await flush(10) })
  const providers = [...view.el.querySelectorAll('#app-settings-panel-providers .acct-provider-head')]
    .map(el => [...el.classList].find(c => c.startsWith('prov-'))!.slice(5))
  assert.deepEqual(providers, ids)
  const options = [...view.el.querySelector<HTMLSelectElement>('[aria-label="Visual theme"]')!.options]
  assert.deepEqual(options.map(o => o.textContent), ['Claude Terracotta', 'Codex Teal',
    'Antigravity Navy', 'Muse Eggshell', 'OpenRouter Lavender', 'LMS Gold', 'Custom'])
  assert.deepEqual(options.slice(0, -1).map(o => o.value), providers.map(id =>
    PROVIDER_THEME_PRESETS.find(([provider]) => provider === id)![1]))
  assert.equal(options[0]!.value, 'claude')
  assert.equal(options.at(-1)!.value, 'custom')
})

test('provider headers name the model families with dim harness subtitles', async t => {
  clearProviderDiscovery()
  const old = globalThis.fetch
  t.after(() => { globalThis.fetch = old; clearProviderDiscovery() })
  const expected = [
    ['claude', 'Claude', 'claude', 'Claude', 'Claude Code'],
    ['openai', 'Codex', 'codex', 'ChatGPT', 'Codex'],
    ['google', 'Antigravity', 'agy', 'Gemini', 'Antigravity'],
    ['muse', 'Muse', 'muse', 'Muse', 'Muse Code'],
  ]
  globalThis.fetch = async url => response(String(url) === '/api/providers'
    ? { providers: expected.map(([id, label, cli]) => ({id, label, cli, tiers: [], hire_enabled: true,
        status: { installed: true, connected: true }})) }
    : String(url).includes('/accounts') ? { accounts: [], aliases: {} } : {})
  const view = await mountView(<AccountsPanel close={() => {}} toast={() => {}} />, el => el)
  t.after(() => view.unmount())
  await inAct(async () => { await flush(10) })
  for (const [id, , , family, harness] of expected) {
    const title = view.el.querySelector(`.acct-provider-head.prov-${id} > span:first-child`)
    assert.ok(title, `${id} header renders`)
    assert.equal(title.firstChild?.textContent, family, `${id} main family`)
    assert.equal(title.querySelector('.dim')?.textContent, ` · ${harness}`, `${id} dim harness`)
    assert.match(title.closest('.acct-provider-group')?.querySelector('.acct-provider-status')?.textContent ?? '', /Installed · connected/)
  }
})

test('discovery shares an in-flight read, retains its snapshot, and retries errors', async () => {
  clearProviderDiscovery()
  const old = globalThis.fetch
  let finish!: (value: Response) => void
  let calls = 0
  globalThis.fetch = () => { calls++; return new Promise(resolve => { finish = resolve }) }
  try {
    const first = getProviders(), second = getProviders()
    assert.equal(calls, 1)
    assert.equal(first, second)
    assert.equal(peekProviders(), null)
    finish(response(payload('First')))
    await first
    assert.equal(peekProviders()?.providers[0].label, 'First')
    globalThis.fetch = async () => { calls++; throw new Error('offline') }
    await assert.rejects(getProviders(), /offline/)
    assert.equal(peekProviders()?.providers[0].label, 'First')
    globalThis.fetch = async () => { calls++; return response(payload('Fresh')) }
    await getProviders()
    assert.equal(peekProviders()?.providers[0].label, 'Fresh')
    assert.equal(calls, 3)
  } finally { globalThis.fetch = old; clearProviderDiscovery() }
})

test('a preference write cannot be overwritten by an older discovery response', async () => {
  clearProviderDiscovery()
  const old = globalThis.fetch
  let finish!: (value: Response) => void
  globalThis.fetch = (_url, init) => init?.method === 'PUT'
    ? Promise.resolve(response(payload('Changed')))
    : new Promise(resolve => { finish = resolve })
  try {
    const stale = getProviders()
    await setProviderEnabled('claude', false)
    finish(response(payload('Old')))
    assert.equal((await stale).providers[0].label, 'Changed')
    assert.equal(peekProviders()?.providers[0].label, 'Changed')
  } finally { globalThis.fetch = old; clearProviderDiscovery() }
})

test('Settings displays the last discovery before its slow refresh completes', async () => {
  clearProviderDiscovery()
  const old = globalThis.fetch
  globalThis.fetch = async () => response(payload('Previously found'))
  await getProviders()
  let finish!: (value: Response) => void
  globalThis.fetch = url => String(url) === '/api/providers'
    ? new Promise(resolve => { finish = resolve })
    : Promise.resolve(response(String(url).includes('/accounts') ? { accounts: [], aliases: {} } : {}))
  const view = await mountView(<AccountsPanel close={() => {}} toast={() => {}} />, el => el)
  try {
    assert.match(view.el.textContent!, /Previously found/)
    assert.match(view.el.textContent!, /Showing the last result/)
    await inAct(async () => { finish(response(payload('New result'))); await flush(8) })
    assert.match(view.el.textContent!, /New result/)
    assert.doesNotMatch(view.el.textContent!, /Showing the last result/)
  } finally { await view.unmount(); globalThis.fetch = old; clearProviderDiscovery() }
})

// GitHub #12 (@ticket:orgtree/github-12-opencode-harness-vllm-linux-deb-gets-n): with only OpenCode installed and
// a vLLM server whose models it runs, Providers said "No supported harness was found" although agents run. A
// language model server or OpenRouter route the engine reports runnable (a model offered on an installed harness;
// a key with an installed harness) is a supported way to run agents; the warning names OpenCode when nothing runs.
test('no-harness warning: an OpenCode route to a language model server or OpenRouter counts, the warning names OpenCode', async t => {
  clearProviderDiscovery()
  const old = globalThis.fetch
  t.after(() => { globalThis.fetch = old; clearProviderDiscovery() })
  const absent = ['claude', 'openai', 'google', 'muse'].map(id => ({ id, label: id, cli: id, tiers: [], hire_enabled: false,
    status: { installed: false, connected: false } }))
  const lms = (connected: boolean) => ({ id: 'langserver', label: 'Language model servers', cli: 'language model server',
    hire_enabled: true, status: { installed: true, connected },
    tiers: connected ? [{ tier: 'ls-vllm-qwen', provider: 'langserver', seat: 1, model: 'qwen', name: 'qwen · vLLM' }] : [] })
  const router = { id: 'openrouter', label: 'OpenRouter', cli: 'openrouter', hire_enabled: true,
    status: { installed: true, connected: true }, tiers: [{ tier: 'or-x', provider: 'openrouter', seat: 1, model: 'x', name: 'x' }] }
  const warning = async (providers: unknown[]) => {
    clearProviderDiscovery()
    globalThis.fetch = async url => response(String(url) === '/api/providers' ? { providers }
      : String(url).includes('/accounts') ? { accounts: [], aliases: {} } : {})
    const view = await mountView(<AccountsPanel close={() => {}} toast={() => {}} />, el => el)
    await inAct(async () => { await flush(10) })
    const text = [...view.el.querySelectorAll('#app-settings-panel-providers .ask-warn')].map(el => el.textContent ?? '')
      .find(s => /No supported harness/.test(s))
    view.unmount()
    return text
  }
  assert.equal(await warning([...absent, lms(true)]), undefined, 'OpenCode running a vLLM model is a supported harness')
  assert.equal(await warning([...absent, router]), undefined, 'an OpenRouter key with an installed harness runs agents')
  const none = await warning([...absent, lms(false)])
  assert.ok(none, 'a server with no runnable model and no subscription harness still warns')
  assert.match(none!, /OpenCode/, 'the warning names OpenCode with the subscription harnesses')
})

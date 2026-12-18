// D-203 — the former Accounts panel is now machine-wide App settings.
//
// These checks drive the rendered controls. Reading a localStorage key or a
// JSON fixture alone would let a beautiful toggle that reaches no behavior
// pass. The browser probe separately covers full reload and canvas effects.

import { flush, inAct, mountView } from './harness'
import test from 'node:test'
import assert from 'node:assert/strict'
import { AccountsPanel } from '../src/canvas/accounts'
import { OPEN_APP_SETTINGS_EVENT } from '../src/canvas/settingskit'
import { AccountUsagePanel } from '../src/accountusage'
import { classicMailbox, setClassicMailbox } from '../src/mailboxpref'
import type { AccountsPayload, ProviderInfo, ProvidersPayload } from '../src/types'

const ACCOUNTS: AccountsPayload = {
  version: 2,
  primary: { id: 'primary', signed_in: true, email: 'me@example.test' },
  keys: [], assignments: {},
  // The registry also reads this route. An empty valid list keeps this
  // provider/usage fixture from raising an unrelated older-backend warning.
  accounts: [],
} as unknown as AccountsPayload

const provider = (id: 'claude' | 'openai' | 'google', on = true,
                  installed = true): ProviderInfo => ({
  id,
  label: id === 'openai' ? 'Codex' : id === 'google' ? 'Antigravity' : 'Claude',
  cli: id === 'openai' ? 'Codex CLI' : id === 'google' ? 'Antigravity CLI'
    : 'Claude Code',
  tiers: id === 'claude' ? [
    { tier: 'haiku', provider: id, seat: 1, model: 'haiku', letter: 'H', name: 'Haiku' },
    { tier: 'sonnet', provider: id, seat: 2, model: 'sonnet', letter: 'S', name: 'Sonnet' },
    { tier: 'opus', provider: id, seat: 5, model: 'opus', letter: 'O', name: 'Opus' },
  ] : id === 'openai' ? [
    { tier: 'luna', provider: id, seat: 0.2, model: 'gpt-5.6-luna', letter: 'L', name: 'Luna' },
    { tier: 'terra', provider: id, seat: 1, model: 'gpt-6.1-terra', letter: 'T', name: 'Terra' },
    { tier: 'sol', provider: id, seat: 5, model: 'gpt-5.6-sol', letter: 'S', name: 'Sol' },
  ] : [
    { tier: 'hydrogen', provider: id, seat: 1, model: 'antigravity-hydrogen', letter: 'H', name: 'Hydrogen' },
    { tier: 'pro', provider: id, seat: 2, model: 'antigravity-pro', letter: 'P', name: 'Pro' },
  ],
  status: { installed, connected: installed, source: 'path' },
  hire_enabled: installed && on,
  user_enabled: on,
  reason: on ? null : 'turned off in App settings → Providers',
})

const ON: ProvidersPayload = { providers: [
  provider('claude'), provider('openai'), provider('google'),
] }
const CLAUDE_OFF: ProvidersPayload = { providers: [
  provider('claude', false), provider('openai'), provider('google'),
] }
const CODEX_OFF_ABSENT: ProvidersPayload = { providers: [
  provider('claude'), provider('openai', false, false), provider('google'),
] }

type Seen = { method: string; path: string; body: unknown }
const g = globalThis as unknown as Record<string, unknown>

function stubFetch(seen: Seen[], initial = ON): void {
  let warmingEnabled = true
  let workingCheckupsEnabled = true
  let waitForMcpToolsEnabled = false
  // default OFF, exactly as the backend reports a record that has never been
  // written — the option only exists on an explicit true
  let blockedDocketRemindersEnabled = false
  g.fetch = (url: string, init?: RequestInit) => {
    const path = new URL(String(url), 'http://localhost').pathname
    const method = init?.method ?? 'GET'
    const body = init?.body ? JSON.parse(String(init.body)) : null
    seen.push({ method, path, body })
    if (path === '/api/app-settings/runtime' && method === 'PUT') {
      const runtime = body as {
        enabled?: boolean, working_checkups_enabled?: boolean,
        wait_for_mcp_tools_enabled?: boolean,
        blocked_docket_reminders_enabled?: boolean
      }
      if (runtime.enabled !== undefined) warmingEnabled = runtime.enabled
      if (runtime.working_checkups_enabled !== undefined)
        workingCheckupsEnabled = runtime.working_checkups_enabled
      if (runtime.wait_for_mcp_tools_enabled !== undefined)
        waitForMcpToolsEnabled = runtime.wait_for_mcp_tools_enabled
      if (runtime.blocked_docket_reminders_enabled !== undefined)
        blockedDocketRemindersEnabled = runtime.blocked_docket_reminders_enabled
    }
    const payload = path === '/api/accounts' ? ACCOUNTS
      : path === '/api/providers' ? initial
        : path === '/api/app-settings/runtime' && method === 'GET'
          ? { warming_enabled: warmingEnabled,
              working_checkups_enabled: workingCheckupsEnabled,
              wait_for_mcp_tools_enabled: waitForMcpToolsEnabled,
              blocked_docket_reminders_enabled: blockedDocketRemindersEnabled }
          : path === '/api/app-settings/runtime' && method === 'PUT'
            ? { warming_enabled: warmingEnabled,
                working_checkups_enabled: workingCheckupsEnabled,
                wait_for_mcp_tools_enabled: waitForMcpToolsEnabled,
                blocked_docket_reminders_enabled: blockedDocketRemindersEnabled }
        : path === '/api/providers/claude/enabled' && method === 'PUT'
          ? CLAUDE_OFF : null
    if (!payload) return Promise.reject(new Error(`unexpected ${method} ${path}`))
    return Promise.resolve({
      ok: true, status: 200, headers: new Headers(),
      json: () => Promise.resolve(payload),
    })
  }
}

async function mountSettings() {
  const view = await mountView(
    <AccountsPanel toast={() => {}} close={() => {}} />, (el) => el)
  await inAct(async () => { await flush(10) })
  return view
}

test('Accounts omits Codex reserve usage but preserves regular usage', async () => {
  localStorage.clear()
  const codex = provider('openai')
  codex.reserve = { percent: 82, reason: 'reserve fixture' } as ProviderInfo['reserve']
  stubFetch([], { providers: [codex] })
  const settings = await mountSettings()
  try {
    const header = settings.el.querySelector('.acct-provider-head.prov-openai')!
    assert.ok(header, 'the Codex provider section is present')
    assert.match(header.textContent ?? '', /ChatGPT.*Codex/)
    assert.equal(header.querySelector('.dim')?.textContent?.trim(), '· Codex',
      'user 2026-10-14: model family above the dim harness name')
    assert.doesNotMatch(settings.el.textContent ?? '', /Reserve capacity|reserve fixture/)
  } finally { await settings.unmount() }
  const payload = { account: 'a1', provider: 'Codex', available: true, limits: [
    { kind: 'weekly', group: 'all', percent: 37, model: null, label: 'Regular weekly', resets_at: null, severity: null },
    { kind: 'weekly', group: 'model', percent: 82, model: 'gpt-reserve', label: 'Reserve weekly', resets_at: null, severity: null },
  ] }
  g.fetch = () => Promise.resolve({ ok: true, status: 200, headers: new Headers(), json: () => Promise.resolve(payload) })
  const usage = await mountView(<AccountUsagePanel accountId="a1" />, el => el)
  try {
    await inAct(async () => { await flush(10) })
    assert.match(usage.el.textContent ?? '', /37%/)
    assert.doesNotMatch(usage.el.textContent ?? '', /82%|Reserve weekly/)
    assert.equal(payload.limits.length, 2, 'Display filtering must not mutate account data')
  } finally { await usage.unmount(); delete g.fetch }
})

test('§0 opens on Providers; a requested tab still opens; a fresh open starts on Providers again',
  async () => {
    localStorage.clear()
    stubFetch([])
    const selected = (el: HTMLElement) =>
      el.querySelector('[role="tab"][aria-selected="true"]')?.textContent?.trim()
    // the queued-for-a-turn-slot banner's "change in settings" link asks for Runtime
    const deep = await mountView(
      <AccountsPanel toast={() => {}} close={() => {}} initialTab="runtime" />, (el) => el)
    try {
      await inAct(async () => { await flush(10) })
      assert.equal(selected(deep.el), 'Runtime', 'a requested tab opens')
    } finally { await deep.unmount() }
    const view = await mountSettings()
    try {
      assert.equal(selected(view.el), 'Providers', 'no tab requested: Providers')
      // a later ask while the panel is open still moves it
      await inAct(async () => {
        window.dispatchEvent(new window.CustomEvent(OPEN_APP_SETTINGS_EVENT, { detail: { tab: 'runtime' } }))
      })
      assert.equal(selected(view.el), 'Runtime')
    } finally { await view.unmount() }
    // the last tab is not remembered across opens
    const again = await mountSettings()
    try {
      assert.equal(selected(again.el), 'Providers', 'a fresh open starts on Providers')
    } finally { await again.unmount() }
  })

test('§1 stable accessible tabs navigate by key without swapping identity',
  async () => {
    localStorage.clear()
    stubFetch([])
    const view = await mountSettings()
    try {
      const tabs = view.el.querySelectorAll<HTMLButtonElement>('[role="tab"]')
      // v3: the strip follows the user's own list (2026-09-29), and the
      // panel opens on its first tab, Providers (user 2026-09-30). Harnesses
      // follows Providers (coordinator ruling 2026-10-13); Keyboard shortcuts
      // (2026-10-14) sits before About.
      assert.deepEqual([...tabs].map((b) => b.textContent?.trim()),
        // Streaming joined after Display on 2026-11-04. Remote access shows only on a computer that can share
        // (accounts.tsx `sharing`), which this fixture is not.
        ['Providers', 'Harnesses', 'Runtime', 'Display', 'Streaming', 'Default org settings',
          // Keyboard shortcuts became Controls on 2026-11-17 (USER m0713cad4efde)
          'Mail hub', 'Developer', 'Controls', 'About'])
      assert.equal(tabs[3]!.querySelector('.app-settings-scope'), null,
        'Display has no device-label pill while retaining its tab identity')
      assert.equal(tabs[0]!.getAttribute('aria-selected'), 'true',
        'opens on Providers')
      assert.equal(tabs[9]!.getAttribute('aria-selected'), 'false')
      assert.equal(view.el.querySelector('#app-settings-panel-providers')!.hasAttribute('hidden'), false)
      await inAct(async () => {
        tabs[0]!.dispatchEvent(new KeyboardEvent('keydown', {
          key: 'ArrowRight', bubbles: true,
        }))
      })
      assert.equal(tabs[1]!.getAttribute('aria-selected'), 'true')
      await inAct(async () => {
        tabs[1]!.dispatchEvent(new KeyboardEvent('keydown', {
          key: 'Home', bubbles: true,
        }))
      })
      assert.equal(tabs[1]!.getAttribute('aria-selected'), 'false')
      assert.equal(tabs[0]!.getAttribute('aria-selected'), 'true')
      assert.equal(document.activeElement, tabs[0])
      await inAct(async () => {
        tabs[0]!.dispatchEvent(new KeyboardEvent('keydown', {
          key: 'End', bubbles: true,
        }))
      })
      assert.equal(tabs[9]!.getAttribute('aria-selected'), 'true')
      assert.equal(document.activeElement, tabs[9])
      // two steps back from About: Controls, then Developer
      for (const at of [9, 8]) {
        await inAct(async () => {
          tabs[at]!.dispatchEvent(new KeyboardEvent('keydown', {
            key: 'ArrowLeft', bubbles: true,
          }))
        })
        assert.equal(tabs[at - 1]!.getAttribute('aria-selected'), 'true')
        assert.equal(document.activeElement, tabs[at - 1])
      }
      assert.equal(tabs[7]!.getAttribute('aria-selected'), 'true')
      assert.equal(document.activeElement, tabs[7])
      const last = view.el.querySelector('#app-settings-panel-developer')!
      assert.equal(last.hasAttribute('hidden'), false)
      // the engine debug view's toggle lives here, and is off by default
      const dbg = last.querySelector<HTMLInputElement>(
        'input[role="switch"][aria-label="Show the engine debug view"]')
      assert.ok(dbg, 'Developer has no engine debug toggle')
      assert.equal(dbg!.checked, false)
    } finally { await view.unmount(); delete g.fetch }
  })

test('§2 an installed provider turns off, remains visible, and sends the '
  + 'machine-wide request', async () => {
  localStorage.clear()
  const seen: Seen[] = []
  stubFetch(seen)
  const view = await mountSettings()
  try {
    const sw = view.el.querySelector<HTMLInputElement>(
      'input[aria-label="Claude enabled for new agents"]')
    assert.ok(sw, 'configured Claude has a provider switch')
    assert.equal(sw.checked, true)
    await inAct(async () => { sw.click(); await flush(10) })
    const put = seen.find((r) => r.method === 'PUT')
    assert.deepEqual(put, {
      method: 'PUT', path: '/api/providers/claude/enabled',
      body: { enabled: false },
    })
    const after = view.el.querySelector<HTMLInputElement>(
      'input[aria-label="Claude enabled for new agents"]')
    assert.ok(after, 'off provider must keep the control that turns it on')
    assert.equal(after.checked, false)
    assert.match(view.el.textContent ?? '', /Claude/)
    assert.match(view.el.textContent ?? '', /off/)
  } finally { await view.unmount(); delete g.fetch }
})

test('§2b an off provider does not repeat "turned off in App settings → '
  + 'Providers" beside its own switch; an on provider keeps its reason line',
  async () => {
    localStorage.clear()
    const NOT_SIGNED_IN = { ...provider('openai'),
      reason: 'not signed in — run `codex login` on this machine' }
    stubFetch([], { providers: [
      provider('claude', false), NOT_SIGNED_IN, provider('google', false),
    ] })
    const view = await mountSettings()
    try {
      const panel = view.el.querySelector<HTMLElement>('#app-settings-panel-providers')!
      assert.ok(panel.querySelector('input[aria-label="Claude enabled for new agents"]'),
        'the off provider still shows its switch')
      assert.doesNotMatch(panel.textContent ?? '', /turned off in App settings/)
      assert.match(panel.textContent ?? '', /not signed in — run `codex login`/,
        'a real reason on an enabled provider still shows')
    } finally { await view.unmount(); delete g.fetch }
  })

test('§3 provider rows present status and model-tier detail', async () => {
  localStorage.clear()
  stubFetch([])
  const view = await mountSettings()
  try {
    const panel = view.el.querySelector<HTMLElement>('#app-settings-panel-providers')!
    assert.equal(panel.querySelectorAll('.acct-provider-group').length, 3)
    // 8 in the fixture; Gemini Pro is left out while "show legacy models" is
    // off, and Terra (GPT-6.1 Terra) is current again (user 2026-10-26)
    assert.equal(panel.querySelectorAll('.acct-provider-tier').length, 7)
    assert.match(panel.textContent ?? '', /gpt-6\.1-terra/)
    assert.doesNotMatch(panel.textContent ?? '', /antigravity-pro/)
    assert.match(panel.textContent ?? '', /Installed · connected/)
    // the compact layout dropped the visible "Model tiers" caption (user
    // 2026-10-12 20:22Z); each provider's tier list keeps its accessible name
    assert.deepEqual([...panel.querySelectorAll('.acct-provider-tiers')].map((e) => e.getAttribute('aria-label')),
      ['Claude model tiers', 'Codex model tiers', 'Antigravity model tiers'])
    assert.match(panel.textContent ?? '', /Haiku/)
    assert.match(panel.textContent ?? '', /Luna/)
    assert.match(panel.textContent ?? '', /Hydrogen/)
    assert.match(panel.textContent ?? '', /gpt-5\.6/)
    assert.match(panel.textContent ?? '', /seat 2/)
  } finally { await view.unmount(); delete g.fetch }
})

test('§3a Antigravity settings group Claude tiers before Gemini tiers', async () => {
  localStorage.clear()
  const tiers = [
    { tier: 'hydrogen', provider: 'google', seat: 1, model: 'antigravity-hydrogen', letter: 'H', name: 'Hydrogen' },
    { tier: 'agy-sonnet', provider: 'google', seat: 2, model: 'antigravity-sonnet', letter: 'S', name: 'Sonnet' },
    { tier: 'argon', provider: 'google', seat: 2, model: 'antigravity-argon', letter: 'A', name: 'Argon' },
    { tier: 'agy-opus', provider: 'google', seat: 4, model: 'antigravity-opus', letter: 'O', name: 'Opus' },
    { tier: 'krypton', provider: 'google', seat: 2, model: 'antigravity-krypton', letter: 'K', name: 'Krypton' },
    { tier: 'neon', provider: 'google', seat: 3, model: 'antigravity-neon', letter: 'N', name: 'Neon' },
    { tier: 'carbon', provider: 'google', seat: 4, model: 'antigravity-carbon', letter: 'C', name: 'Carbon' },
  ]
  stubFetch([], { providers: [
    provider('claude'), provider('openai'), { ...provider('google'), tiers },
  ] })
  const view = await mountSettings()
  try {
    const panel = view.el.querySelector<HTMLElement>('#app-settings-panel-providers')!
    const rendered = [...panel.querySelectorAll<HTMLElement>(
      '[aria-label="Antigravity model tiers"] .acct-provider-tier .tier')]
      .map(el => el.className.split(/\s+/).find(name => name.startsWith('t-'))!.slice(2))
    assert.deepEqual(rendered, [
      // by seat within each group: Neon (3, USER 2026-11-25 meb8ff6987262) before Krypton (2); legacy Argon and
      // Carbon (USER 2026-12-18 m4d51625d1e65) are left out with "Show legacy models" off
      'agy-opus', 'agy-sonnet', 'neon', 'krypton', 'hydrogen',
    ], 'Claude-backed tiers stay together before Gemini-backed tiers')
  } finally { await view.unmount(); delete g.fetch }
})

test('§3 Display owns both browser-local controls, with durable values and no '
  + 'explanatory blurb', async () => {
  localStorage.clear()
  stubFetch([])
  let view = await mountSettings()
  try {
    const displayTab = [...view.el.querySelectorAll<HTMLButtonElement>('[role="tab"]')]
      .find((b) => b.textContent?.includes('Display'))!
    await inAct(async () => { displayTab.click() })
    const panel = view.el.querySelector<HTMLElement>('#app-settings-panel-display')!
    assert.equal(panel.querySelectorAll('.hint').length, 0)
    assert.match(panel.textContent ?? '', /Desk text size/)
    // D-222 renamed the crowd toggle: the LABEL is now the short imperative
    // and the 8-agent threshold moved into the row's hint, where the rest of
    // the settings surface puts its qualifying prose.
    assert.match(panel.textContent ?? '', /Collapse crowded teams into one stack/)
    assert.match(panel.textContent ?? '',
      /more than 8 active agents draws as a single stack/)
    const plus = [...panel.querySelectorAll<HTMLButtonElement>('button')]
      .find((b) => b.textContent === '+')!
    await inAct(async () => { plus.click() })
    const crowd = panel.querySelector<HTMLInputElement>('input[aria-label="Collapse crowded teams into one stack"]')!
    await inAct(async () => { crowd.click() })
    assert.equal(localStorage.getItem('orgtree-desk-dpi'), '1.25')
    assert.equal(document.documentElement.style.getPropertyValue('--desk-dpi'), '1.25')
    assert.equal(localStorage.getItem('orgtree-crowd-piles'), '1')
  } finally { await view.unmount() }

  // A fresh mount is the control's reload boundary: no component state from
  // the first panel survives, only the two established browser-local keys.
  view = await mountSettings()
  try {
    const displayTab = [...view.el.querySelectorAll<HTMLButtonElement>('[role="tab"]')]
      .find((b) => b.textContent?.includes('Display'))!
    await inAct(async () => { displayTab.click() })
    const panel = view.el.querySelector<HTMLElement>('#app-settings-panel-display')!
    assert.match(panel.textContent ?? '', /125%/)
    assert.equal(panel.querySelector<HTMLInputElement>('input[aria-label="Collapse crowded teams into one stack"]')!.checked,
      true)
  } finally {
    await view.unmount(); delete g.fetch; localStorage.clear()
  }
})

test('§3b Display: "snap pinned panels to edges" is on by default and stays '
  + 'off across a reload once turned off', async () => {
  localStorage.clear()
  stubFetch([])
  const open = async () => {
    const view = await mountSettings()
    const displayTab = [...view.el.querySelectorAll<HTMLButtonElement>('[role="tab"]')]
      .find((b) => b.textContent?.includes('Display'))!
    await inAct(async () => { displayTab.click() })
    const panel = view.el.querySelector<HTMLElement>('#app-settings-panel-display')!
    const sw = panel.querySelector<HTMLInputElement>(
      'input[aria-label="Snap pinned panels to edges"]')!
    return { view, panel, sw }
  }
  let v = await open()
  try {
    assert.ok(v.sw, 'the toggle is an ordinary Display row')
    assert.ok(v.sw.closest('.set-row'))
    assert.equal(v.sw.checked, true, 'unset means on')
    await inAct(async () => { v.sw.click() })
    assert.equal(v.sw.checked, false)
    assert.equal(localStorage.getItem('orgtree-pin-snap'), '0')
  } finally { await v.view.unmount() }
  v = await open()
  try {
    assert.equal(v.sw.checked, false, 'off survives a reload')
  } finally {
    await v.view.unmount(); delete g.fetch; localStorage.clear()
  }
})

test('§3c Display: "Collapse many jump cards on desks" is on by default and stays '
  + 'off across a reload once turned off', async () => {
  localStorage.clear()
  stubFetch([])
  const open = async () => {
    const view = await mountSettings()
    const displayTab = [...view.el.querySelectorAll<HTMLButtonElement>('[role="tab"]')]
      .find((b) => b.textContent?.includes('Display'))!
    await inAct(async () => { displayTab.click() })
    const panel = view.el.querySelector<HTMLElement>('#app-settings-panel-display')!
    const sw = panel.querySelector<HTMLInputElement>(
      'input[aria-label="Collapse many jump cards on desks"]')!
    return { view, sw }
  }
  let v = await open()
  try {
    assert.ok(v.sw, 'the toggle is a Display row')
    assert.ok(v.sw.closest('.set-row'))
    assert.equal(v.sw.checked, true, 'unset means on')
    await inAct(async () => { v.sw.click() })
    assert.equal(v.sw.checked, false)
    assert.equal(localStorage.getItem('orgtree-jump-fold'), '0')
  } finally { await v.view.unmount() }
  v = await open()
  try {
    assert.equal(v.sw.checked, false, 'off survives a reload')
  } finally {
    await v.view.unmount(); delete g.fetch; localStorage.clear()
  }
})

test('§4 Runtime reads and writes both machine-wide lifecycle controls', async () => {
  const seen: Seen[] = []
  stubFetch(seen)
  const view = await mountSettings()
  try {
    const runtime = [...view.el.querySelectorAll<HTMLButtonElement>('[role="tab"]')]
      .find((b) => b.textContent?.includes('Runtime'))!
    await inAct(async () => { runtime.click() })
    const sw = view.el.querySelector<HTMLInputElement>(
      'input[aria-label="Keep agent processes warm"]')!
    assert.equal(sw.checked, true, 'missing warm.flag defaults on')
    await inAct(async () => { sw.click(); await flush(10) })
    assert.equal(sw.checked, false)
    assert.deepEqual(seen.find((r) => r.method === 'PUT'), {
      method: 'PUT', path: '/api/app-settings/runtime',
      body: { enabled: false },
    })
    const checkup = view.el.querySelector<HTMLInputElement>(
      'input[aria-label="Check on working agents after 20 minutes"]')!
    assert.equal(checkup.checked, true, 'checkups default on')
    await inAct(async () => { checkup.click(); await flush(10) })
    assert.equal(checkup.checked, false)
    assert.deepEqual(seen.find((r) =>
      (r.body as { working_checkups_enabled?: boolean } | null)
        ?.working_checkups_enabled === false), {
      method: 'PUT', path: '/api/app-settings/runtime',
      body: { working_checkups_enabled: false },
    })
    const readiness = view.el.querySelector<HTMLInputElement>(
      'input[aria-label="Wait until the MCP tool surface is ready"]')!
    assert.equal(readiness.checked, false, 'MCP readiness defaults off')
    await inAct(async () => { readiness.click(); await flush(10) })
    assert.equal(readiness.checked, true)
    assert.deepEqual(seen.find((r) =>
      (r.body as { wait_for_mcp_tools_enabled?: boolean } | null)
        ?.wait_for_mcp_tools_enabled === true), {
      method: 'PUT', path: '/api/app-settings/runtime',
      body: { wait_for_mcp_tools_enabled: true },
    })
  } finally { await view.unmount(); delete g.fetch }
})

test('§4b the blocked-docket-reminder option is present, defaults off, and '
  + 'writes only its own key', async () => {
  const seen: Seen[] = []
  stubFetch(seen)
  const view = await mountSettings()
  try {
    const runtime = [...view.el.querySelectorAll<HTMLButtonElement>('[role="tab"]')]
      .find((b) => b.textContent?.includes('Runtime'))!
    await inAct(async () => { runtime.click() })
    const blocked = view.el.querySelector<HTMLInputElement>(
      'input[aria-label="Also remind about blocked items when every ticket is blocked"]')
    assert.ok(blocked, 'the option has no control the user can reach')
    // DEFAULT OFF is the whole point of shipping it behind a toggle: the user
    // asked for it off until its long-term implications are known.
    assert.equal(blocked.checked, false, 'the option defaults off')
    await inAct(async () => { blocked.click(); await flush(10) })
    assert.equal(blocked.checked, true, 'the choice is reflected back')
    // ⚠ the PUT carries THIS KEY ALONE. The runtime endpoint updates one
    // choice without disturbing the others, so a body that also carried a
    // neighbouring switch would silently rewrite a durable value the user
    // never touched.
    assert.deepEqual(seen.find((r) =>
      (r.body as { blocked_docket_reminders_enabled?: boolean } | null)
        ?.blocked_docket_reminders_enabled !== undefined), {
      method: 'PUT', path: '/api/app-settings/runtime',
      body: { blocked_docket_reminders_enabled: true },
    })
    // and turning it back off round-trips rather than sticking on
    await inAct(async () => { blocked.click(); await flush(10) })
    assert.equal(blocked.checked, false)
    assert.deepEqual(seen.filter((r) =>
      (r.body as { blocked_docket_reminders_enabled?: boolean } | null)
        ?.blocked_docket_reminders_enabled === false).length, 1)
  } finally { await view.unmount(); delete g.fetch }
})

test('§5 a durable off choice keeps its recovery switch after uninstall, but '
  + 'does not restore absent-provider details', async () => {
  stubFetch([], CODEX_OFF_ABSENT)
  const view = await mountSettings()
  try {
    const sw = view.el.querySelector<HTMLInputElement>(
      'input[aria-label="Codex enabled for new agents"]')
    assert.ok(sw, 'the off choice must retain the control that reverses it')
    assert.equal(sw.checked, false)
    assert.match(view.el.textContent ?? '', /Codex/)
    assert.doesNotMatch(view.el.textContent ?? '', /Codex CLI not installed/)
  } finally { await view.unmount(); delete g.fetch }
})

// 4.7.0: the user's mailbox panel is their chats; the classic mailbox and the
// reply-opens-chat behaviour are Display settings of this computer (USER
// 2026-11-22 m1454e651500e "have the check aslo in app display settings";
// 2026-11-23 me0241bccf7b4 "custom setting enabled by default"; group and
// names accepted m034b5c83b8f2).
test('§3c Display has a Mailbox group: Classic mailbox is off and Open the chat on a reply is on by default, '
  + 'both saved on this computer, and the first is the switch the mailbox panel carries', async () => {
  localStorage.clear()
  stubFetch([])
  const open = async () => {
    const view = await mountSettings()
    const displayTab = [...view.el.querySelectorAll<HTMLButtonElement>('[role="tab"]')]
      .find((b) => b.textContent?.includes('Display'))!
    await inAct(async () => { displayTab.click() })
    const panel = view.el.querySelector<HTMLElement>('#app-settings-panel-display')!
    const classic = panel.querySelector<HTMLInputElement>('input[aria-label="Classic mailbox"]')!
    const onReply = panel.querySelector<HTMLInputElement>(
      'input[aria-label="Open the chat when replying to a presentation or ticket"]')!
    return { view, panel, classic, onReply }
  }
  let v = await open()
  try {
    assert.ok(v.classic && v.onReply, 'both are ordinary Display rows')
    const group = v.classic.closest('.set-group')
    assert.equal(group?.querySelector('.set-group-head')?.textContent?.trim(), 'Mailbox')
    assert.ok(v.onReply.closest('.set-group') === group, 'one group holds both')
    assert.ok(v.classic.closest('.set-row') && v.onReply.closest('.set-row'))
    assert.equal(v.classic.checked, false, 'unset means the chats')
    assert.equal(v.onReply.checked, true, 'unset means on')
    await inAct(async () => { v.classic.click() })
    await inAct(async () => { v.onReply.click() })
    assert.equal(localStorage.getItem('orgtree-classic-mailbox'), '1')
    assert.equal(localStorage.getItem('orgtree-chat-on-object-reply'), '0')
    assert.equal(classicMailbox(), true, 'the store the mailbox panel and the header icon read')
  } finally { await v.view.unmount() }

  // a fresh mount is the reload boundary: only the two saved keys carry over
  v = await open()
  try {
    assert.equal(v.classic.checked, true)
    assert.equal(v.onReply.checked, false)
    // the mailbox panel's own title-bar checkbox writes the same store: it shows here at once
    await inAct(async () => { setClassicMailbox(false) })
    assert.equal(v.classic.checked, false, 'one switch in two places')
  } finally {
    await v.view.unmount(); delete g.fetch; localStorage.clear()
  }
})

/** Frozen-agent account switching in Agent settings (USER 2026-12-13 m6bbb06244062):
 *  changing the account of a usage-limit frozen agent stays enabled, discloses
 *  freeze release + resume + new prompt-cache namespace, and reports continue_on
 *  semantics on Save (gesture, legacy assignAccount, and combined switch_model),
 *  while leaving non-frozen and auth-frozen controls unchanged.
 *
 *  Run:  cd apps/desktop/renderer && node tests/run.mjs frozen-account-switch
 */
import { flush, inAct, mountView } from './harness'
import test from 'node:test'
import assert from 'node:assert/strict'
import { NodeConfig } from '../src/canvas/modals'
import type { CanvasNode } from '../src/canvas/shared'
import type { TreeFrozen, TreePayload } from '../src/types'

const ACCOUNTS_PAYLOAD = {
  accounts: [
    { id: 'claude-5', provider: 'claude', label: 'claude-5',
      identity: { email: 'five@example.test' }, standing: { state: 'ready', auth: 'authenticated' } },
  ],
  host_identity: { claude: { email: 'primary@example.test' } },
}

function makeNode(extra: Partial<CanvasNode> = {}): CanvasNode {
  return {
    id: 'worker', title: 'worker', tier: 'opus', model_id: 'opus', state: 'live',
    parent: 'USER', seat: 5, grant: 10, free: 10, ui_order: 0, cost_usd: 0,
    occupancy: null, context_window: null, charter: '', team_charter: '',
    mail_pending: 0, limit_locked: false, last_status: null, prev_status: null,
    inflight_at: null, last_denials: [], turns: [], frozen: null,
    audiences_held: [], bearer_state: null, generation: 0, children: [],
    lineage: [], account: 'claude-5',
    scope: { permission_mode: 'default', add_dirs: [], tools: {}, org_visibility: 'team' },
    ...extra,
  } as unknown as CanvasNode
}

function makeTree(root: CanvasNode, withHistory = true): TreePayload {
  return {
    slug: 'frozen-ui-org', name: 'fixture', workspace: null, dirs: [],
    max_top_grant: 1000, default_top_grant: 50, compact_at: 0,
    default_tools: null, default_visibility: 'team', default_effort: '',
    tiers: { haiku: 1, sonnet: 3, opus: 5, fable: 10 }, audiences: [],
    roots: [root], cost_usd_total: 0, credit_requests: [], audience_requests: [],
    audit: { live_nodes: 1, top_level_holds: 0, no_overdraft: true, problems: [] },
    user_inbox_count: 0, user_inbox_newest: null, fable_lock: null, auto_resume: false,
    fable_limit_policy: 'freeze', fable_filter_policy: 'halt', cascade_hire: false,
    cascade_alloc: true, org_inbox: null, net: null,
    undo_history: withHistory ? { rev: 1, undo: null, redo: null } : null,
  } as unknown as TreePayload
}

const USAGE_LIMIT_FREEZE: TreeFrozen = {
  at: '2026-12-13T20:55:10Z',
  until: '2026-12-14T20:00:00Z',
  until_ts: 1797278400,
  error: 'usage limit reached',
  account: 'claude-5',
  limit: true,
  cause: null,
}

test('usage-limit frozen agent: Account picker is enabled, discloses freeze release + cache cost, and gesture Save reports continuation', async (t) => {
  const original = globalThis.fetch
  const posts: { path: string; body: Record<string, unknown> }[] = []
  const messages: string[] = []
  let closed = 0
  t.after(() => { globalThis.fetch = original })
  globalThis.fetch = (async (url, init) => {
    const path = new URL(String(url), 'http://localhost').pathname
    if (init?.method === 'POST') posts.push({ path, body: JSON.parse(String(init.body)) })
    return new Response(JSON.stringify(
      path === '/api/accounts' ? ACCOUNTS_PAYLOAD
      : path.endsWith('/gesture') ? {
          results: [
            { switched: true, resumed: true, state: 'continued', account: 'claude/primary', status: 'resumed', cache_namespace_changed: true },
            { warnings: [] },
          ],
          history_entry: { id: 42, kind: 'retool', label: 'Settings: worker' },
        }
      : { servers: [], turns: [], warnings: [] },
    ))
  }) as typeof fetch

  const worker = makeNode({ frozen: USAGE_LIMIT_FREEZE, limit_locked: true })
  const view = await mountView(
    <NodeConfig node={worker} map={new Map([['worker', worker]])} tree={makeTree(worker, true)}
      slug="frozen-ui-org" op={async () => ({})}
      toast={(lines) => { messages.push(...(lines ?? [])) }}
      close={() => { closed++ }} />,
    el => el,
  )
  t.after(() => view.unmount())
  await inAct(async () => { await flush(6) })

  const account = view.el.querySelector<HTMLSelectElement>('select[aria-label="Account"]')!
  assert.ok(account, 'Account select must be rendered')
  assert.equal(account.disabled, false, 'Account picker on a frozen agent must stay enabled')
  const hint = account.closest('.set-row')?.querySelector('.set-hint')?.textContent ?? ''
  assert.match(hint, /releases the freeze/i, `Account hint must disclose freeze release: ${hint}`)
  assert.match(hint, /prompt-cache namespace/i, `Account hint must disclose new prompt-cache namespace: ${hint}`)

  await inAct(() => {
    account.value = 'claude/primary'
    account.dispatchEvent(new Event('change', { bubbles: true }))
  })
  const save = [...view.el.querySelectorAll<HTMLButtonElement>('button')].find(b => b.textContent?.trim() === 'Save')!
  await inAct(async () => { save.click(); await flush(6) })

  assert.equal(posts.length, 1)
  assert.equal(posts[0]?.path, '/api/orgs/frozen-ui-org/gesture')
  const steps = posts[0]!.body.steps as Record<string, unknown>[]
  assert.deepEqual(steps[0], { op: 'account', node: 'worker', account: 'claude/primary' })
  assert.equal(closed, 1)
  assert.ok(messages.some(l => /continues on claude\/primary/i.test(l) && /freeze released/i.test(l) && /new prompt-cache namespace/i.test(l)),
    `continuation toast must report continue_on release and cache cost, got: ${JSON.stringify(messages)}`)
})

test('usage-limit frozen agent: legacy assignAccount path reports continuation and cache namespace cost', async (t) => {
  const original = globalThis.fetch
  const posts: { path: string; body: Record<string, unknown> }[] = []
  const messages: string[] = []
  let closed = 0
  t.after(() => { globalThis.fetch = original })
  globalThis.fetch = (async (url, init) => {
    const path = new URL(String(url), 'http://localhost').pathname
    if (init?.method === 'POST') posts.push({ path, body: JSON.parse(String(init.body)) })
    return new Response(JSON.stringify(
      path === '/api/accounts' ? ACCOUNTS_PAYLOAD
      : path.endsWith('/nodes/worker/account') ? {
          switched: true, resumed: true, state: 'continued', account: 'claude/primary',
          status: 'resumed', cache_namespace_changed: true,
        }
      : { servers: [], turns: [], warnings: [] },
    ))
  }) as typeof fetch

  const worker = makeNode({ frozen: USAGE_LIMIT_FREEZE, limit_locked: true })
  const view = await mountView(
    <NodeConfig node={worker} map={new Map([['worker', worker]])} tree={makeTree(worker, false)}
      slug="frozen-ui-org" op={async () => ({})}
      toast={(lines) => { messages.push(...(lines ?? [])) }}
      close={() => { closed++ }} />,
    el => el,
  )
  t.after(() => view.unmount())
  await inAct(async () => { await flush(6) })

  const account = view.el.querySelector<HTMLSelectElement>('select[aria-label="Account"]')!
  await inAct(() => {
    account.value = 'claude/primary'
    account.dispatchEvent(new Event('change', { bubbles: true }))
  })
  const save = [...view.el.querySelectorAll<HTMLButtonElement>('button')].find(b => b.textContent?.trim() === 'Save')!
  await inAct(async () => { save.click(); await flush(6) })

  assert.ok(posts.some(p => p.path === '/api/orgs/frozen-ui-org/nodes/worker/account' && p.body.account === 'claude/primary'))
  assert.equal(closed, 1)
  assert.ok(messages.some(l => /continues on claude\/primary/i.test(l) && /freeze released/i.test(l) && /new prompt-cache namespace/i.test(l)),
    `legacy assignAccount toast must report continuation and cache cost, got: ${JSON.stringify(messages)}`)
})

test('usage-limit frozen agent: combined model + account switch reports continuation toast on Save', async (t) => {
  const original = globalThis.fetch
  const posts: { path: string; body: Record<string, unknown> }[] = []
  const messages: string[] = []
  t.after(() => { globalThis.fetch = original })
  globalThis.fetch = (async (url, init) => {
    const path = new URL(String(url), 'http://localhost').pathname
    if (init?.method === 'POST') posts.push({ path, body: JSON.parse(String(init.body)) })
    return new Response(JSON.stringify(
      path === '/api/accounts' ? ACCOUNTS_PAYLOAD
      : path.endsWith('/gesture') ? {
          results: [
            {
              node: 'worker', previous_tier: 'opus', tier: 'sonnet', warnings: [],
              switched: true, resumed: true, state: 'continued', account: 'claude/primary',
              status: 'resumed', cache_namespace_changed: true,
            },
            { warnings: [] },
          ],
          history_entry: { id: 43, kind: 'retool', label: 'Settings: worker' },
        }
      : { servers: [], turns: [], warnings: [] },
    ))
  }) as typeof fetch

  const worker = makeNode({ frozen: USAGE_LIMIT_FREEZE, limit_locked: true })
  const view = await mountView(
    <NodeConfig node={worker} map={new Map([['worker', worker]])} tree={makeTree(worker, true)}
      slug="frozen-ui-org" op={async () => ({})}
      toast={(lines) => { messages.push(...(lines ?? [])) }}
      close={() => {}} />,
    el => el,
  )
  t.after(() => view.unmount())
  await inAct(async () => { await flush(6) })

  const model = view.el.querySelector<HTMLSelectElement>('select[aria-label="Model tier"]')!
  const account = view.el.querySelector<HTMLSelectElement>('select[aria-label="Account"]')!
  await inAct(() => {
    model.value = 'sonnet'
    model.dispatchEvent(new Event('change', { bubbles: true }))
  })
  await inAct(() => {
    account.value = 'claude/primary'
    account.dispatchEvent(new Event('change', { bubbles: true }))
  })
  const save = [...view.el.querySelectorAll<HTMLButtonElement>('button')].find(b => b.textContent?.trim() === 'Save')!
  await inAct(async () => { save.click(); await flush(6) })

  const steps = posts[0]!.body.steps as Record<string, unknown>[]
  assert.deepEqual(steps[0], { op: 'switch_model', node: 'worker', tier: 'sonnet', account: 'claude/primary' })
  assert.ok(messages.some(l => /continues on claude\/primary/i.test(l) && /freeze released/i.test(l) && /new prompt-cache namespace/i.test(l)),
    `combined switch_model continuation toast must report release + cache cost, got: ${JSON.stringify(messages)}`)
})

test('usage-limit frozen agent: ineligible target refusal shows continue_on reason and keeps modal open', async (t) => {
  const original = globalThis.fetch
  const messages: string[] = []
  let closed = 0
  t.after(() => { globalThis.fetch = original })
  globalThis.fetch = (async (url) => {
    const path = new URL(String(url), 'http://localhost').pathname
    if (path.endsWith('/gesture')) {
      return new Response(JSON.stringify({ detail: 'claude/primary is at its limit for opus right now: 7 d is at 100%; nothing changed' }),
        { status: 409, headers: { 'Content-Type': 'application/json' } })
    }
    return new Response(JSON.stringify(path === '/api/accounts' ? ACCOUNTS_PAYLOAD : { servers: [], turns: [], warnings: [] }))
  }) as typeof fetch

  const worker = makeNode({ frozen: USAGE_LIMIT_FREEZE, limit_locked: true })
  const view = await mountView(
    <NodeConfig node={worker} map={new Map([['worker', worker]])} tree={makeTree(worker, true)}
      slug="frozen-ui-org" op={async () => ({})}
      toast={(lines) => { messages.push(...(lines ?? [])) }}
      close={() => { closed++ }} />,
    el => el,
  )
  t.after(() => view.unmount())
  await inAct(async () => { await flush(6) })

  const account = view.el.querySelector<HTMLSelectElement>('select[aria-label="Account"]')!
  await inAct(() => {
    account.value = 'claude/primary'
    account.dispatchEvent(new Event('change', { bubbles: true }))
  })
  const save = [...view.el.querySelectorAll<HTMLButtonElement>('button')].find(b => b.textContent?.trim() === 'Save')!
  await inAct(async () => { save.click(); await flush(6) })

  assert.equal(closed, 0, 'refused save must keep settings modal open')
  assert.ok(messages.some(l => /at its limit for opus right now/i.test(l)),
    `refusal toast must surface continue_on reason, got: ${JSON.stringify(messages)}`)
})

test('controls: non-frozen and auth-frozen agents keep existing Account hint and toast unchanged', async (t) => {
  const original = globalThis.fetch
  const messages: string[] = []
  t.after(() => { globalThis.fetch = original })
  globalThis.fetch = (async (url) => {
    const path = new URL(String(url), 'http://localhost').pathname
    return new Response(JSON.stringify(
      path === '/api/accounts' ? ACCOUNTS_PAYLOAD
      : path.endsWith('/gesture') ? {
          results: [
            { account: 'claude/primary', label: 'default', billing_mode: 'subscription', standing: { state: 'ready' }, session_boundary: false },
            { warnings: [] },
          ],
          history_entry: { id: 44, kind: 'retool', label: 'Settings: worker' },
        }
      : { servers: [], turns: [], warnings: [] },
    ))
  }) as typeof fetch

  // Non-frozen control
  const idle = makeNode({ frozen: null })
  const view1 = await mountView(
    <NodeConfig node={idle} map={new Map([['worker', idle]])} tree={makeTree(idle, true)}
      slug="frozen-ui-org" op={async () => ({})}
      toast={(lines) => { messages.push(...(lines ?? [])) }}
      close={() => {}} />,
    el => el,
  )
  try {
    await inAct(async () => { await flush(6) })
    const account = view1.el.querySelector<HTMLSelectElement>('select[aria-label="Account"]')!
    const hint = account.closest('.set-row')?.querySelector('.set-hint')?.textContent ?? ''
    assert.equal(hint, 'Choose the account this agent uses.')
    await inAct(() => {
      account.value = 'claude/primary'
      account.dispatchEvent(new Event('change', { bubbles: true }))
    })
    const save = [...view1.el.querySelectorAll<HTMLButtonElement>('button')].find(b => b.textContent?.trim() === 'Save')!
    await inAct(async () => { save.click(); await flush(6) })
    assert.ok(messages.includes('worker → account claude/primary (subscription)'),
      `non-frozen toast must stay unchanged, got: ${JSON.stringify(messages)}`)
  } finally { await view1.unmount() }

  // Auth-frozen control
  const authFrozen = makeNode({ frozen: { ...USAGE_LIMIT_FREEZE, limit: false, cause: 'auth' } })
  const view2 = await mountView(
    <NodeConfig node={authFrozen} map={new Map([['worker', authFrozen]])} tree={makeTree(authFrozen, true)}
      slug="frozen-ui-org" op={async () => ({})} toast={() => {}} close={() => {}} />,
    el => el,
  )
  try {
    await inAct(async () => { await flush(6) })
    const account = view2.el.querySelector<HTMLSelectElement>('select[aria-label="Account"]')!
    const hint = account.closest('.set-row')?.querySelector('.set-hint')?.textContent ?? ''
    assert.equal(hint, 'Choose the account this agent uses.')
  } finally { await view2.unmount() }
})

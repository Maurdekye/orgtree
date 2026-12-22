// The agent-settings save sends the capability fields only when they were
// EDITED (ticket `v3-saving-agent-settings-still-takes-a-couple-of`).
//
// Any of add_dirs / tools / org_visibility / permission_mode in the scope
// POST makes the backend lock and re-clamp the node's whole subtree
// (lifecycle_tx._scope_plan, ledger._sweep_dirs). The panel used to re-send all
// four on every save, so an effort-only save on a large manager measured about
// 2 s on a copy of the live org. Omitted means unchanged on the wire, so an
// untouched field is now left out.
//
// §2 and §3 are the controls: the same mount and the same save, with the field
// edited, DO send it — without them §1 would pass on a panel that never sent
// capabilities at all.

import {
  FakeServer, flush, installFetch, mountView, realClock, useFakeClock,
} from './harness'
import test from 'node:test'
import type { TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { NodeConfig } from '../src/canvas/modals'
import { USER } from '../src/canvas/shared'
import type { CanvasNode } from '../src/canvas/shared'
import type { OpResult, ProviderInfo, TreePayload } from '../src/types'

const CAPS = ['add_dirs', 'tools', 'org_visibility', 'permission_mode'] as const

function node(): CanvasNode {
  return {
    id: 'agent', title: 'agent', state: 'live', tier: 'haiku', model_id: 'haiku',
    parent: USER, children: [], seat: 1, grant: 10, free: 10,
    scope: {
      permission_mode: 'acceptEdits', add_dirs: [{ path: 'C:/work', mode: 'rw' }],
      tools: { bash: true, web: true, edit: true, subagents: true, mcp: [] },
      org_visibility: 'team', effort: 'medium',
    },
    charter: 'the role', team_charter: '', turns: [], audiences_held: [],
  }
}

function tree(): TreePayload {
  return {
    slug: 'org', dirs: [], tiers: {
      haiku: 1, sonnet: 2, opus: 5, fable: 10,
      'gpt-reserve': 0.2, luna: 0.2, terra: 2, sol: 5, flash: 1, pro: 2,
    }, max_top_grant: 100, default_effort: '', effort_default: 'high',
    cascade_hire: true,
  } as TreePayload
}

function codexProvider(): ProviderInfo {
  return {
    id: 'openai', label: 'Codex', cli: 'Codex CLI', tiers: [],
    status: { installed: true, connected: true, kind: 'chatgpt' },
    hire_enabled: true, reason: null,
  }
}

/** the scope POST bodies; everything else goes to the harness stub */
function scopeBodies() {
  const sent: Record<string, unknown>[] = []
  const real = globalThis.fetch as unknown as
    (url: string, init?: { body?: string }) => Promise<unknown>
  const headers = new Headers({ 'X-Orgtree-Instance': 'inst-0' })
  ;(globalThis as unknown as { fetch: unknown }).fetch =
    (url: string, init?: { body?: string }) => {
      if (!/\/scope$/.test(String(url))) return real(url, init)
      if (init?.body) sent.push(JSON.parse(init.body))
      return Promise.resolve({
        ok: true, status: 200, headers,
        json: () => Promise.resolve({ scope: {}, warnings: [] }),
      })
    }
  return sent
}

async function mount(n: CanvasNode = node(), others: CanvasNode[] = []): Promise<HTMLElement> {
  const view = await mountView(
    <NodeConfig node={n} map={new Map<string, CanvasNode>([n, ...others].map(row => [row.id, row]))} tree={tree()} slug="org"
      op={() => Promise.resolve({} as OpResult)}
      toast={() => {}} codexProvider={codexProvider()} close={() => {}} />,
    (el) => el,
  )
  await flush()
  return view.el
}

/** the <select> offering `value` among its options */
function selectWith(el: HTMLElement, value: string): HTMLSelectElement {
  const s = [...el.querySelectorAll<HTMLSelectElement>('select')]
    .find((x) => [...x.options].some((o) => o.value === value))
  assert.ok(s, `no select offers ${value}`)
  return s!
}

/** press and release the effort bar at its `level`-th stop (the bar replaced the effort dropdown) */
async function pickEffort(el: HTMLElement, level: number) {
  const { act } = await import('react')
  const t = el.querySelector('.effort-bar-track') as HTMLElement
  assert.ok(t, 'no effort bar')
  t.getBoundingClientRect = () => ({ left: 0, top: 0, right: 140, bottom: 24, width: 140, height: 24, x: 0, y: 0, toJSON() {} }) as DOMRect
  const x = 10 + 120 * (level / 4)
  const fire = (type: string) => act(async () => {
    t.dispatchEvent(new (t.ownerDocument.defaultView as unknown as { MouseEvent: typeof MouseEvent }).MouseEvent(
      type, { bubbles: true, cancelable: true, clientX: x, button: 0 }))
  })
  await fire('pointerdown'); await fire('pointerup')
}

async function choose(s: HTMLSelectElement, value: string) {
  const { act } = await import('react')
  await act(async () => {
    s.value = value
    s.dispatchEvent(new Event('change', { bubbles: true }))
  })
}

async function save(el: HTMLElement) {
  const { act } = await import('react')
  const b = [...el.querySelectorAll<HTMLButtonElement>('button')]
    .find((x) => x.textContent?.trim() === 'Save')!
  await act(async () => { b.click() })
  await flush()
}

test('settings retain configured rights while the current chain narrows the display', async (t: TestContext) => {
  useFakeClock(); installFetch(new FakeServer())
  t.after(async () => { realClock() })
  const sent = scopeBodies()
  const n = node()
  n.configured_scope = structuredClone(n.scope!)
  n.scope = { ...n.scope!, permission_mode: 'plan', org_visibility: 'self', add_dirs: [],
    tools: { bash: false, web: false, edit: false, subagents: false, mcp: [] } }
  const el = await mount(n)
  assert.equal(selectWith(el, 'bypassPermissions').value, 'acceptEdits')
  assert.equal(selectWith(el, 'full').value, 'team')
  assert.equal([...el.querySelectorAll<HTMLInputElement>('[role="tabpanel"][id$="-tools"] .set-row input[type="checkbox"]')]
    .filter((box) => box.checked).length, 12)
  await pickEffort(el, 2)
  await save(el)
  assert.equal(sent.length, 1, 'the configured panel must reach the actual scope POST')
  assert.equal(sent[0]!.effort, 'high')
  for (const k of CAPS) assert.equal(k in sent[0]!, false, `${k} was rewritten without an edit`)
})

test('§1 an effort-only save sends no capability field', async (t: TestContext) => {
  useFakeClock(); installFetch(new FakeServer())
  t.after(async () => { realClock() })
  const sent = scopeBodies()
  const el = await mount()
  await pickEffort(el, 2)
  await save(el)
  assert.equal(sent.length, 1, 'the save must reach the backend')
  assert.equal(sent[0]!.effort, 'high')
  // the instructions and the cold-turn reset ride only when edited, like the capability fields (decision 103)
  for (const k of ['charter', 'team_charter', 'auto_cheap_compact', ...CAPS]) assert.equal(k in sent[0]!, false, `${k} was re-sent untouched`)
})

test('§2 CONTROL: an edited visibility is sent, and only it', async (t: TestContext) => {
  useFakeClock(); installFetch(new FakeServer())
  t.after(async () => { realClock() })
  const sent = scopeBodies()
  const el = await mount()
  await choose(selectWith(el, 'full'), 'full')
  await save(el)
  assert.equal(sent.length, 1)
  assert.equal(sent[0]!.org_visibility, 'full')
  for (const k of CAPS.filter((c) => c !== 'org_visibility')) {
    assert.equal(k in sent[0]!, false, `${k} rode along`)
  }
})

test('§3 CONTROL: an edited tool and permission mode are sent whole', async (t: TestContext) => {
  useFakeClock(); installFetch(new FakeServer())
  t.after(async () => { realClock() })
  const sent = scopeBodies()
  const el = await mount()
  const { act } = await import('react')
  const box = el.querySelector<HTMLInputElement>('input[aria-label="Run commands"]')
  assert.ok(box?.checked, 'Run commands is enabled before the edit')
  await act(async () => { box!.click() })
  await choose(selectWith(el, 'bypassPermissions'), 'default')
  await save(el)
  assert.equal(sent.length, 1)
  const tools = sent[0]!.tools as Record<string, unknown>
  assert.ok(tools, 'the edited tool set was not sent')
  assert.equal(tools.bash, false, 'the named Run commands control edits the bash grant')
  assert.equal(Object.values(tools).filter((v) => v === false).length, 1)
  assert.equal(sent[0]!.permission_mode, 'default')
  assert.equal('add_dirs' in sent[0]!, false)
})

// USER 2026-10-25 (custom apps, DECISIONS.md): "org-modifying tools including Logo". The Organization logo switch became
// Org-modifying tools (tools.orgtree.orgmod; docs/rust-engine/custom-apps.md): Logo moves into the category, and an
// explicit old logo denial still denies it until the category is set (ea32a6a).
test('Org-modifying tools (with Logo) defaults on and an explicit off is saved in the inherited tool grant', async (t: TestContext) => {
  useFakeClock(); installFetch(new FakeServer())
  t.after(async () => { realClock() })
  const sent = scopeBodies()
  const el = await mount()
  const box = el.querySelector<HTMLInputElement>('input[aria-label="Org-modifying tools"]')
  assert.equal(box?.checked === true, true, 'Org-modifying tools must exist and default on')
  assert.equal(box?.disabled === false, true)
  const { act } = await import('react')
  await act(async () => { box!.click() })
  await save(el)
  assert.equal(sent.length, 1)
  const tools = sent[0]!.tools as { orgtree?: { orgmod?: boolean } }
  assert.equal(tools.orgtree?.orgmod, false)
})

// USER 2026-12-22 (canvas/toolswitches.ts): a tool the superior lacks shows off, and turning it on gives it to the superior too.
test('Org-modifying tools the superior lacks, an old Logo denial included, show off and can be granted to both', async (t: TestContext) => {
  useFakeClock(); installFetch(new FakeServer())
  t.after(async () => { realClock() })
  const sent = scopeBodies()
  const child = node(), parent = node()
  parent.id = 'manager'
  parent.scope!.tools.orgtree = { logo: false }
  child.parent = parent.id
  child.scope!.tools.orgtree = { logo: true }
  const el = await mount(child, [parent])
  const box = el.querySelector<HTMLInputElement>('input[aria-label="Org-modifying tools"]')
  assert.equal(box?.checked === false, true, 'Org-modifying tools must reflect the inherited (old Logo) denial')
  assert.equal(box?.disabled === false, true, 'the user can still turn it on')
  const { act } = await import('react')
  await act(async () => { box!.click() })
  assert.equal(box!.checked, true)
  await save(el)
  assert.deepEqual(sent.map(s => s.raise_tools), [{ orgtree: { orgmod: true } }], 'the superior gets the group itself, which outranks its old Logo denial')
})

// effortheader.test.tsx — SHOW THE THINKING EFFORT ON THE CANVAS CARD
// WHENEVER IT IS SET ON THE AGENT (dockets
// `show-non-default-effort-level-on-agent-headers`, then
// `v3-show-the-effort-tag-whenever-effort-is-set-on`).
//
// THE RULE (user ruling 2026-10-02): the compact effort card shows whenever the
// agent's OWN `scope.effort` is a supported level — even when it equals the org
// default — and not at all when none is set (the agent inherits). The full desk
// header carries no effort tag (user ruling 2026-10-01), asserted in §3.
//
// The org default is still resolved (`resolveOrgDefault`, §1x) the way
// `ledger.Org
// .effective_effort` does, but it no longer gates the card; §1d pins that the
// answer is the same whatever the org default is.
//
//   §1  the rule, as a table — the whole appear/disappear decision, plus the org-default resolver
//   §2  the canvas card
//   §3  the desk header
//   §4  the card follows live changes to the agent's effort
//   §5  the far-scale presentations, which this card must not erode

import './harness'
import { FakeServer, flush, installFetch, mountView } from './harness'
import test from 'node:test'
import type { TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import path from 'node:path'
import { DeskChat } from '../src/canvas/desk'
import { NodeSquare } from '../src/canvas/cards'
import { EFFORT_LEVELS, EffortLevelBadge, OrgDefaultEffort, explicitEffort, resolveOrgDefault } from '../src/canvas/effort'
import { DEFAULT_EFFORT_LEVELS } from '../src/canvas/effortlevels'
import type { CanvasNode } from '../src/canvas/shared'
import type { OpResult } from '../src/types'

declare const __SRC_DIR__: string

const noop = () => {}
const op = () => Promise.resolve({} as OpResult)
const seats = { haiku: 1, sonnet: 2, opus: 5 }

/** what `Org.DEFAULT_EFFORT` resolves to today — used ONLY as a fixture value,
 *  never as a fallback inside the renderer (that is the point of §1d) */
const ORG_DEFAULT = 'high'

/** An agent card/desk node. `effort_effective` is the server-derived
 *  `Org.effective_effort` — the field the renderer displays — and `scope
 *  .effort` is the agent's own setting, the field that answers "was this
 *  pinned by a human at all". The two are set together here exactly as the
 *  backend composes them. */
function agent(own: string, effective: string, extra: Partial<CanvasNode> = {}): CanvasNode {
  return {
    id: 'worker', state: 'live', tier: 'opus', model_id: 'opus',
    children: [], parent: 'superior', seat: 5, grant: 0, free: 0,
    scope: { tools: { mcp: [] }, add_dirs: [], ...(own ? { effort: own } : {}) },
    effort_effective: effective,
    audiences_held: [],
    ...extra,
  } as unknown as CanvasNode
}

/* ─── §1 the rule ────────────────────────────────────────────────────────── */

test('§1a an agent with NO effort of its own reports nothing', () => {
  // it follows the org default live (user ruling 2026-08-01, visible inherit),
  // so there is no configured level to show — whatever the default happens to
  // be, and even though `effort_effective` is never empty.
  assert.equal(explicitEffort(agent('', ORG_DEFAULT), ORG_DEFAULT), null)
  assert.equal(explicitEffort(agent('', 'low'), 'low'), null)
})

test('§1b an agent explicitly set AT the org default still reports its level', () => {
  // ⚠ USER RULING 2026-10-02: "there's a difference between it inheriting the
  // default effort and having its effort explicitly specified but still be the
  // same as the default; should only not show if no effort specified."
  assert.equal(explicitEffort(agent(ORG_DEFAULT, ORG_DEFAULT), ORG_DEFAULT), ORG_DEFAULT)
})

test('§1c a pinned agent reports its level, above, below or at the default', () => {
  assert.equal(explicitEffort(agent('xhigh', 'xhigh'), ORG_DEFAULT), 'xhigh')
  assert.equal(explicitEffort(agent('max', 'max'), ORG_DEFAULT), 'max')
  assert.equal(explicitEffort(agent('low', 'low'), ORG_DEFAULT), 'low')
  assert.equal(explicitEffort(agent('medium', 'medium'), ORG_DEFAULT), 'medium')
})

test('§1d THE ORG DEFAULT IS THE ORG\'S, not a constant in the renderer',
  () => {
    // ⚠ THE TEST A HARDCODED "high" FAILS, and it fails INVERTED rather than
    // merely missing a card: in an org whose `default_effort` is `low`, every
    // untouched agent runs at low and the one interesting agent is the one
    // pinned at high. A renderer that believed the default were always high
    // would badge every ordinary agent and stay silent about the unusual one.
    assert.equal(explicitEffort(agent('high', 'high'), 'low'), 'high')
    assert.equal(explicitEffort(agent('low', 'low'), 'low'), 'low')
    // …and the org default no longer changes the answer
    assert.equal(explicitEffort(agent('low', 'low'), 'high'), 'low')
  })

test('§1e an UNSUPPORTED stored level is not a configuration and is not shown',
  () => {
    // the easy half: in an org at the plain default, a junk `scope.effort`
    // clamps to that same default and there is nothing to say
    assert.equal(explicitEffort(agent('ludicrous', ORG_DEFAULT), ORG_DEFAULT), null)

    // ⚠ THE HALF THAT IS NOT THE SAME STATEMENT (multi-window-design,
    // 2026-09-21). `effective_effort` clamps an unsupported value to
    // `Org.DEFAULT_EFFORT` — NOT to `org.default_effort`. So in an org whose
    // default is `low`, an agent carrying junk really does run at `high`, and
    // a card that read only the effective value would badge it "Effort high,
    // set on this agent" for a level nobody chose. The configured value is
    // validated against the supported list FIRST, so this is silent.
    assert.equal(explicitEffort(agent('ludicrous', 'high'), 'low'), null,
      'a junk stored level was advertised as a deliberate configuration')
    // and the control that proves the fixture is not simply inert: the same
    // org, the same clamped-to level, but genuinely configured, DOES show
    assert.equal(explicitEffort(agent('high', 'high'), 'low'), 'high')

    // the org default no longer gates the tag, so even an unresolved or junk
    // one leaves a configured agent visible
    assert.equal(explicitEffort(agent('xhigh', 'xhigh'), 'ludicrous'), 'xhigh')
  })

test('§1f with no org default in hand, a configured agent still reports', () => {
  assert.equal(explicitEffort(agent('xhigh', 'xhigh'), ''), 'xhigh')
  assert.equal(explicitEffort(agent('xhigh', 'xhigh'), null), 'xhigh')
  assert.equal(explicitEffort(agent('xhigh', 'xhigh'), undefined), 'xhigh')
  assert.equal(explicitEffort(agent('', 'xhigh'), undefined), null)
})

/* ─── §1x the org-default resolver ───────────────────────────────────────── */
//
// ⚠ THIS SECTION EXISTS BECAUSE THE FIRST CANDIDATE (0dbede2) GOT IT WRONG.
// The provider read `tree.default_effort || tree.effort_default || ''`, and
// `||` cannot tell "unset" from "unsupported": a truthy junk override
// short-circuited it and took the authoritative fallback with it, so the
// resolver had nothing left and EVERY agent in the org went silent — including
// validly configured ones. The backend does the opposite there, clamping to
// DEFAULT_EFFORT, which is exactly the fallback that was discarded.

test('§1x1 resolveOrgDefault mirrors effective_effort\'s chain', () => {
  // a supported override wins outright
  assert.equal(resolveOrgDefault('low', 'high'), 'low')
  // no override at all falls through to what "" resolves to
  assert.equal(resolveOrgDefault('', 'high'), 'high')
  assert.equal(resolveOrgDefault(null, 'high'), 'high')
  assert.equal(resolveOrgDefault(undefined, 'high'), 'high')
  // ⚠ THE REGRESSION: an UNSUPPORTED override must fall through too, exactly
  // as the backend clamps it, and must NOT swallow the fallback
  assert.equal(resolveOrgDefault('ludicrous', 'high'), 'high',
    'an unsupported org override swallowed the authoritative fallback')
  // only when NEITHER field names a level is there nothing to compare against
  assert.equal(resolveOrgDefault('ludicrous', 'nonsense'), '')
  assert.equal(resolveOrgDefault('ludicrous', ''), '')
  assert.equal(resolveOrgDefault(null, null), '')
})

test('§1x2 an unsupported ORG override is NOT the same rule as an unsupported '
  + 'AGENT setting', () => {
  // the distinction the fix must preserve. On the ORG it means "fall through",
  // because the default is a fact about what everyone else runs at. On the
  // AGENT it means "no configured level to report", and the silence is
  // deliberate — the backend clamps that agent to DEFAULT_EFFORT, so there is
  // no chosen level for a card to name.
  const org = resolveOrgDefault('ludicrous', 'high')
  assert.equal(org, 'high', 'the org override did not fall through')
  assert.equal(explicitEffort(agent('xhigh', 'xhigh'), org), 'xhigh',
    'a validly configured agent went silent under a junk ORG override')
  assert.equal(explicitEffort(agent('ludicrous', 'high'), org), null,
    'a junk AGENT setting was advertised as a deliberate configuration')
})

test('§1x3 an agent at the resolved default still shows when set explicitly', () => {
  const org = resolveOrgDefault('ludicrous', 'high')
  assert.equal(explicitEffort(agent('high', 'high'), org), 'high',
    'an explicitly set agent at the resolved default was hidden')
  assert.equal(explicitEffort(agent('', 'high'), org), null)
})

test('§1g the level list is the composer control\'s list, in order', () => {
  // one list, so the card and the effort switch can never order or describe
  // levels differently. Since the harness-native names (user 2026-10-12
  // 20:01Z) it is every name any harness exposes, lowest first, as the
  // engine's catalog::EFFORT_ORDER; each tier offers its own subset, and a
  // bar that does not know its tier's levels yet offers Claude Code's five.
  // Persistent (Astra 6.3, user 2026-12-12) is Codex's level above max.
  assert.deepEqual([...EFFORT_LEVELS], ['none', 'minimal', 'low', 'medium', 'high', 'xhigh', 'max', 'persistent'])
  assert.deepEqual([...DEFAULT_EFFORT_LEVELS], ['low', 'medium', 'high', 'xhigh', 'max'])
})

/* ─── §2 the canvas card ─────────────────────────────────────────────────── */

function card(n: CanvasNode, lod: 'mini' | 'norm', orgDefault = ORG_DEFAULT, mapMode = false) {
  return mountView(
    <OrgDefaultEffort.Provider value={orgDefault}>
      <NodeSquare node={n} pos={{ x: 0, y: 0 }} lod={lod} focused={false}
        dragging={false} isDrop={false} seats={seats}
        map={new Map([[n.id, n]])} op={op} slug="org" toast={noop}
        pxc={1} zoom={lod === 'mini' ? 0.4 : 1} compactAt={0.8}
        maxTop={0} cascadeAlloc mapMode={mapMode}
        onSpawn={noop} onSpawnSide={noop} onSpawnTop={noop} onConfig={noop}
        onInbox={noop} onLineage={noop} onOpenDoc={noop}
        onRecenter={noop} onJump={noop} onMailLink={noop} onWorkLink={noop}
        onDragStart={noop} onDragMove={noop} onDragEnd={noop} onDragCancel={noop} />
    </OrgDefaultEffort.Provider>,
    (el) => el)
}

const onCard = (el: HTMLElement) =>
  el.querySelector<HTMLElement>('.sq-badges .badge.effort-level')

test('§2a the zoomed-out card shows the configured level',
  async (t: TestContext) => {
    const view = await card(agent('xhigh', 'xhigh'), 'norm')
    t.after(() => view.unmount())
    await flush()
    const badge = onCard(view.el)
    assert.ok(badge, 'no effort card on the zoomed-out node')
    // the LEVEL is legible, and legible enough to tell the five apart
    assert.equal(badge!.getAttribute('data-effort-level'), 'xhigh')
    // just the level, no "Effort" prefix (user 2026-09-29, image-14)
    assert.equal(badge!.textContent, 'xhigh')
  })

test('§2b an agent at the default shows the card; an unset agent gets NO card and NO placeholder',
  async (t: TestContext) => {
    const pinned = await card(agent(ORG_DEFAULT, ORG_DEFAULT), 'norm')
    await flush()
    assert.equal(onCard(pinned.el)?.getAttribute('data-effort-level'), ORG_DEFAULT,
      'an agent explicitly set to the org default showed no effort card')
    await pinned.unmount()
    for (const [label, n] of [
      ['never configured', agent('', ORG_DEFAULT)],
    ] as const) {
      const view = await card(n, 'norm')
      await flush()
      assert.equal(onCard(view.el), null, `an effort card appeared (${label})`)
      // ⚠ "no placeholder" IS A SEPARATE ASSERTION from "no card". An empty
      // chip, or a chip whose text is blank, would satisfy the first and
      // break the requirement — so nothing bearing the class or the data
      // attribute may exist anywhere in the card at all.
      assert.equal(view.el.querySelector('.effort-level'), null,
        `an empty effort element was left behind (${label})`)
      assert.equal(view.el.querySelector('[data-effort-level]'), null,
        `an effort placeholder was left behind (${label})`)
      await view.unmount()
    }
  })

test('§2c it wears the compact header-card language of its neighbours',
  async (t: TestContext) => {
    // the ticket asks for the styling the MCP, cache, cost and account
    // indicators already use. On the card that vocabulary is `.badge` inside
    // `.sq-badges` — the row that sizes every chip in it to 9.5px — so the
    // assertion is that this card is one of them rather than a bespoke
    // element placed near them.
    const view = await card(agent('max', 'max'), 'norm')
    t.after(() => view.unmount())
    await flush()
    const badge = onCard(view.el)!
    assert.ok(badge.classList.contains('badge'),
      'the effort card is not a .badge and so does not share the chip styling')
    assert.equal(badge.closest('.sq-badges')?.tagName, 'DIV',
      'the effort card is not in the badge row')
    // a SIGN, not an action — a zoomed-out card is a thing you aim at to open
    // a desk, and a control here would swallow the press that focuses it
    assert.equal(badge.tagName, 'SPAN')

    // …and the stylesheet actually carries the rule, so the class is not
    // decorative. jsdom does not cascade the app's stylesheet, so the shipped
    // file is the only place this can be proven.
    const css = readFileSync(path.join(__SRC_DIR__, 'styles.css'), 'utf8')
    assert.match(css, /^\.badge\.effort-level\b/m,
      'no .badge.effort-level rule in the shipped stylesheet')
  })

/* ─── §3 the desk header ─────────────────────────────────────────────────── */

function desk(n: CanvasNode, orgDefault = ORG_DEFAULT) {
  const superior: CanvasNode = {
    id: 'superior', state: 'live', tier: 'sonnet', model_id: 'sonnet',
    children: [n], seat: 2, grant: 0, free: 0, scope: { tools: {}, add_dirs: [] },
  } as unknown as CanvasNode
  return (
    <OrgDefaultEffort.Provider value={orgDefault}>
      <DeskChat node={n} map={new Map([[n.id, n], ['superior', superior]])}
        op={op} slug="org" toast={noop} bare onJump={noop} />
    </OrgDefaultEffort.Provider>
  )
}

const onDesk = (el: HTMLElement) =>
  el.querySelector<HTMLElement>('.cc-head .badge.effort-level')

test('§3a the desk header does NOT show the effort card, even when set',
  async (t: TestContext) => {
    // user ruling 2026-10-01: the full desk header drops it; only the zoomed
    // canvas card keeps it. The control: the card for the same agent shows it.
    installFetch(new FakeServer())
    const n = agent('xhigh', 'xhigh')
    const c = await card(n, 'norm')
    t.after(() => c.unmount())
    const view = await mountView(desk(n), (el) => el)
    t.after(() => view.unmount())
    await flush()
    assert.ok(onCard(c.el), 'control failed: the canvas card lost its effort card')
    assert.equal(onDesk(view.el), null, 'the desk header shows an effort card')
    assert.equal(view.el.querySelector('.cc-head [data-effort-level]'), null)
  })

test('§3b the desk shows no card and no placeholder, set at default or unset',
  async (t: TestContext) => {
    installFetch(new FakeServer())
    for (const [label, n] of [
      ['pinned at the default', agent(ORG_DEFAULT, ORG_DEFAULT)],
      ['never configured', agent('', ORG_DEFAULT)],
    ] as const) {
      const view = await mountView(desk(n), (el) => el)
      await flush()
      assert.equal(onDesk(view.el), null, `an effort card appeared (${label})`)
      assert.equal(view.el.querySelector('[data-effort-level]'), null,
        `an effort placeholder was left behind (${label})`)
      await view.unmount()
    }
  })

/* ─── §4 one source of truth, and it stays live ──────────────────────────── */

test('§4a the card carries the level and the exact detail; the desk carries none',
  async (t: TestContext) => {
    // the parity that matters is not "both show something" but "both show the
    // same level and the same detail", which is what a shared component buys.
    const n = agent('low', 'low')
    installFetch(new FakeServer())
    const c = await card(n, 'norm')
    t.after(() => c.unmount())
    const d = await mountView(desk(n), (el) => el)
    t.after(() => d.unmount())
    await flush()
    const onC = onCard(c.el)!
    assert.equal(onDesk(d.el), null, 'the desk header shows an effort card')
    assert.equal(onC.getAttribute('data-effort-level'), 'low')
    // the detail names the level and stops. It used to also say which side of
    // the org default this was and what that default was; the user removed
    // that on 2026-09-21 ("no just the effort name no need for extra info"),
    // so this is an EXACT equality rather than a match — an assertion that
    // fails if anything at all creeps back into the detail.
    assert.equal(onC.getAttribute('title'), 'thinking effort — low')
  })

test('§4b changing the agent\'s effort changes BOTH surfaces, live',
  async (t: TestContext) => {
    // ⚠ THE ACCEPTANCE CONDITION ABOUT UPDATING. The org default is unchanged
    // throughout; only the agent moves — default → non-default → a different
    // non-default → back to default — and each surface must follow on the
    // SAME root rather than only being right when freshly mounted.
    installFetch(new FakeServer())
    const c = await card(agent(ORG_DEFAULT, ORG_DEFAULT), 'norm')
    t.after(() => c.unmount())
    const d = await mountView(desk(agent(ORG_DEFAULT, ORG_DEFAULT)), (el) => el)
    t.after(() => d.unmount())
    await flush()
    assert.equal(onCard(c.el)?.getAttribute('data-effort-level'), ORG_DEFAULT,
      'the card hid an agent explicitly set to the default')
    assert.equal(onDesk(d.el), null, 'the desk shows an effort card')

    const bumped = agent('max', 'max')
    await c.render(
      <OrgDefaultEffort.Provider value={ORG_DEFAULT}>
        <NodeSquare node={bumped} pos={{ x: 0, y: 0 }} lod="norm" focused={false}
          dragging={false} isDrop={false} seats={seats}
          map={new Map([[bumped.id, bumped]])} op={op} slug="org" toast={noop}
          pxc={1} zoom={1} compactAt={0.8}
          maxTop={0} cascadeAlloc
          onSpawn={noop} onSpawnSide={noop} onSpawnTop={noop} onConfig={noop}
          onInbox={noop} onLineage={noop} onOpenDoc={noop}
          onRecenter={noop} onJump={noop} onMailLink={noop} onWorkLink={noop}
          onDragStart={noop} onDragMove={noop} onDragEnd={noop} onDragCancel={noop} />
      </OrgDefaultEffort.Provider>)
    await d.render(desk(bumped))
    await flush()
    assert.equal(onCard(c.el)?.getAttribute('data-effort-level'), 'max',
      'the card kept describing the old effort')
    assert.equal(onDesk(d.el), null, 'the desk header shows an effort card')

    // …and back to the default: the card must GO, not linger describing a
    // configuration that no longer exists
    await d.render(desk(agent('', ORG_DEFAULT)))
    await flush()
    assert.equal(onDesk(d.el), null, 'the effort card outlived the setting it described')
    assert.equal(d.el.querySelector('[data-effort-level]'), null)
    // …and the card follows too once the setting is cleared (inherit)
    await c.render(
      <OrgDefaultEffort.Provider value={ORG_DEFAULT}>
        <NodeSquare node={agent('', ORG_DEFAULT)} pos={{ x: 0, y: 0 }} lod="norm" focused={false}
          dragging={false} isDrop={false} seats={seats}
          map={new Map([[bumped.id, agent('', ORG_DEFAULT)]])} op={op} slug="org" toast={noop}
          pxc={1} zoom={1} compactAt={0.8}
          maxTop={0} cascadeAlloc
          onSpawn={noop} onSpawnSide={noop} onSpawnTop={noop} onConfig={noop}
          onInbox={noop} onLineage={noop} onOpenDoc={noop}
          onRecenter={noop} onJump={noop} onMailLink={noop} onWorkLink={noop}
          onDragStart={noop} onDragMove={noop} onDragEnd={noop} onDragCancel={noop} />
      </OrgDefaultEffort.Provider>)
    await flush()
    assert.equal(onCard(c.el), null, 'the card outlived the setting it described')
  })

test('§4c the org default moving does not change the card',
  async (t: TestContext) => {
    // the org default is no longer an input to the card: the agent is
    // untouched at `high` throughout, and the card says `high` both while the
    // org default is high and after it moves to xhigh.
    installFetch(new FakeServer())
    const n = agent('high', 'high')
    const d = await mountView(desk(n, 'high'), (el) => el)
    t.after(() => d.unmount())
    const c = await card(n, 'norm', 'high')
    t.after(() => c.unmount())
    await flush()
    assert.equal(onDesk(d.el), null, 'the desk shows an effort card')
    assert.equal(onCard(c.el)?.getAttribute('data-effort-level'), 'high',
      'the card hid an agent explicitly set to the org default')

    await d.render(desk(n, 'xhigh'))
    await c.render(
      <OrgDefaultEffort.Provider value="xhigh">
        <NodeSquare node={n} pos={{ x: 0, y: 0 }} lod="norm" focused={false}
          dragging={false} isDrop={false} seats={seats}
          map={new Map([[n.id, n]])} op={op} slug="org" toast={noop}
          pxc={1} zoom={1} compactAt={0.8}
          maxTop={0} cascadeAlloc
          onSpawn={noop} onSpawnSide={noop} onSpawnTop={noop} onConfig={noop}
          onInbox={noop} onLineage={noop} onOpenDoc={noop}
          onRecenter={noop} onJump={noop} onMailLink={noop} onWorkLink={noop}
          onDragStart={noop} onDragMove={noop} onDragEnd={noop} onDragCancel={noop} />
      </OrgDefaultEffort.Provider>)
    await flush()
    const onC = onCard(c.el)
    assert.equal(onDesk(d.el), null, 'the desk header shows an effort card')
    assert.ok(onC, 'the org default moved and the card disappeared')
    assert.equal(onC!.getAttribute('data-effort-level'), 'high')
    assert.equal(onC!.getAttribute('title'), 'thinking effort — high')
  })

test('§4d an unsupported ORG override blanks neither the card nor the desk — the regression, '
  + 'rendered', async (t: TestContext) => {
    // ⚠ THE BEHAVIOURAL FORM OF §1x, through the real components rather than
    // the rule alone. In candidate 0dbede2 both of these rendered nothing at
    // all: the provider's `||` discarded `effort_default`, so the context
    // carried an unsupported value and every card in the org disappeared.
    // Here the org's own field is junk and only `effort_default` names the
    // real ordinary default (high), and a validly configured xhigh agent must
    // still be described — on the card AND in the desk header.
    const orgDefault = resolveOrgDefault('ludicrous', 'high')
    installFetch(new FakeServer())
    const n = agent('xhigh', 'xhigh')
    const c = await card(n, 'norm', orgDefault)
    t.after(() => c.unmount())
    const d = await mountView(desk(n, orgDefault), (el) => el)
    t.after(() => d.unmount())
    await flush()
    const onC = onCard(c.el)
    assert.ok(onC, 'the canvas card went blank under a junk org override')
    assert.equal(onDesk(d.el), null, 'the desk header shows an effort card')
    assert.equal(onC!.getAttribute('data-effort-level'), 'xhigh')
    // Both measure against the RESOLVED default — which is what the f4
    // regression was about — and the evidence for that is that they RENDER
    // here at all: an unresolved '' default makes explicitEffort return null
    // and both surfaces go silent, which is exactly what 0dbede2 did. The
    // detail itself names only the level (user ruling 2026-09-21).
    assert.equal(onC!.getAttribute('title'), 'thinking effort — xhigh')
  })

test('§4e …and an agent set AT the resolved default shows on the card',
  async (t: TestContext) => {
    // the control for §4d: falling through to the fallback, an explicitly set
    // agent at the real ordinary default still shows (user ruling 2026-10-02);
    // the desk header never shows the tag.
    const orgDefault = resolveOrgDefault('ludicrous', 'high')
    installFetch(new FakeServer())
    const n = agent('high', 'high')
    const c = await card(n, 'norm', orgDefault)
    t.after(() => c.unmount())
    const d = await mountView(desk(n, orgDefault), (el) => el)
    t.after(() => d.unmount())
    await flush()
    assert.equal(onCard(c.el)?.getAttribute('data-effort-level'), 'high',
      'the card hid an agent explicitly set to the real default')
    assert.equal(onDesk(d.el), null, 'the desk shows an effort card')
    assert.equal(d.el.querySelector('[data-effort-level]'), null)
  })

test('§4f the provider RESOLVES rather than falling back with ||', () => {
  // ⚠ A SOURCE GUARD, and it earns its keep: the defect lived in OrgCanvas.tsx
  // — a file this ticket may only touch for the import and the provider — and
  // it was invisible to every component test, because those mount the context
  // directly and never exercise the expression that fills it. jsdom cannot
  // reach it either, so the shipped source is the only place it can be pinned.
  const src = readFileSync(
    path.join(__SRC_DIR__, 'canvas', 'OrgCanvas.tsx'), 'utf8')
  assert.match(src,
    /value=\{resolveOrgDefault\(tree\.default_effort,\s*tree\.effort_default\)\}/,
    'the org-default provider no longer calls resolveOrgDefault with both fields')
  assert.doesNotMatch(src, /OrgDefaultEffort\.Provider[\s\S]{0,120}\|\|/,
    'a || fallback chain crept back into the org-default provider')
})

/* ─── §5 the far-scale presentations ─────────────────────────────────────── */

test('§5a far zoom renders no effort card', async (t: TestContext) => {
  // a separate standing user rule this additive card must not erode: at far
  // zoom the node is a model token and one enlarged state icon, and there is
  // no badge row at all. Asserted here rather than left to the `lod !== 'mini'`
  // gate happening to stay where it is.
  const view = await card(agent('xhigh', 'xhigh'), 'mini')
  t.after(() => view.unmount())
  await flush()
  assert.equal(view.el.querySelector('[data-effort-level]'), null,
    'the effort card leaked into far zoom')
  assert.equal(view.el.querySelector('.sq-badges'), null,
    'the badge row reappeared at far zoom')
})

test('§5b the compact map locator renders no effort card', async (t: TestContext) => {
  const view = await card(agent('xhigh', 'xhigh'), 'norm', ORG_DEFAULT, true)
  t.after(() => view.unmount())
  await flush()
  assert.equal(view.el.querySelector('[data-effort-level]'), null,
    'the effort card leaked into the compact map locator')
})

test('§5c the same fixture DOES badge at norm — so §5a/§5b prove exclusion',
  async (t: TestContext) => {
    // without this control the two above would pass on a fixture that renders
    // no card at any zoom, which is how an exclusion test proves nothing
    const view = await card(agent('xhigh', 'xhigh'), 'norm')
    t.after(() => view.unmount())
    await flush()
    assert.ok(onCard(view.el), 'the shared fixture renders no card at ANY zoom')
  })

/* ─── the component in isolation ─────────────────────────────────────────── */

test('the badge renders nothing at all — not an empty span — when silent',
  async (t: TestContext) => {
    const view = await mountView(
      <OrgDefaultEffort.Provider value={ORG_DEFAULT}>
        <EffortLevelBadge node={agent('', ORG_DEFAULT)} />
      </OrgDefaultEffort.Provider>, (el) => el)
    t.after(() => view.unmount())
    await flush()
    assert.equal(view.el.innerHTML, '', 'the silent badge still emitted markup')
  })

test('an agent with no offered effort levels has no effort badge', async (t: TestContext) => {
  const view = await mountView(
    <OrgDefaultEffort.Provider value={ORG_DEFAULT}>
      <EffortLevelBadge node={agent('high', 'high')} effortLevels={[]} />
    </OrgDefaultEffort.Provider>, (el) => el)
  t.after(() => view.unmount())
  await flush()
  assert.equal(view.el.querySelector('.effort-level') !== null, false,
    'a default effort was displayed despite this model offering no levels')
})


test('THE NAME AND NOTHING ELSE: no direction cue, whatever the default',
  async (t: TestContext) => {
    // ⚠ THIS TEST USED TO ASSERT THE OPPOSITE. The first landed candidate
    // carried the DIRECTION as well as the level — an `above`/`below` class
    // colouring the chip, and "(above the org default, medium)" in the detail
    // — reasoning from the ticket's problem statement, "difficult to tell when
    // an agent is running above or below the default". The user ruled it out
    // directly on the item (2026-09-21): "no just the effort name no need for
    // extra info". So the assertion is inverted rather than deleted: the cue's
    // ABSENCE is now the requirement, and a well-meaning future reader who
    // re-derives the old reasoning from the problem statement fails here.
    //
    // `max` is above ORG_DEFAULT and `low` is below it, so if any direction
    // signal existed in the class list, the text, or the detail, these two
    // would differ in it. They must differ ONLY in the level they name.
    const hi = await mountView(
      <OrgDefaultEffort.Provider value={ORG_DEFAULT}>
        <EffortLevelBadge node={agent('max', 'max')} />
      </OrgDefaultEffort.Provider>, (el) => el)
    t.after(() => hi.unmount())
    const lo = await mountView(
      <OrgDefaultEffort.Provider value={ORG_DEFAULT}>
        <EffortLevelBadge node={agent('low', 'low')} />
      </OrgDefaultEffort.Provider>, (el) => el)
    t.after(() => lo.unmount())
    await flush()
    const above = hi.el.querySelector('.badge.effort-level')!
    const below = lo.el.querySelector('.badge.effort-level')!
    assert.ok(above, 'the above-default agent lost its card entirely')
    assert.ok(below, 'the below-default agent lost its card entirely')
    // identical class lists: no `.above`, no `.below`, and no replacement
    assert.equal(above.className, below.className)
    assert.equal(above.className, 'badge effort-level')
    // the visible text and the detail name the level and stop. In particular
    // the detail no longer names the org default — the card reports what this
    // agent is, not what it is measured against.
    assert.equal(above.textContent, 'max')
    assert.equal(below.textContent, 'low')
    assert.equal(above.getAttribute('title'), 'thinking effort — max')
    assert.equal(below.getAttribute('title'), 'thinking effort — low')
    assert.equal(above.getAttribute('aria-label'), 'thinking effort — max')
    assert.equal(below.getAttribute('aria-label'), 'thinking effort — low')
    for (const el of [above, below]) {
      const all = el.outerHTML
      for (const word of ['above', 'below', ORG_DEFAULT]) {
        assert.equal(all.includes(word), false,
          `the card still leaks "${word}" somewhere in its markup`)
      }
    }
  })

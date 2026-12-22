// Proof: a tool the user grants to an agent goes to every superior that lacks it (USER 2026-12-22 medf4b2b4b619), in
// a settings save and in a hire, and only what the user turned on. Real engine and database, no renderer.
// Run: node tools/rig/rig.mjs run tools/rig/proofs/tool-grants.mjs
import { Proof } from '../proof.mjs'

const OFF = { bash: true, web: false, edit: true, subagents: true, mcp: [], orgtree: { docket: true, team: false } }
export async function setup() {
  return { fixture: { org: { name: 'Tool grants' }, agents: [{ name: 'boss', tier: 'haiku', grant: 20 }, { name: 'lead', tier: 'haiku', parent: 'boss', grant: 12 },
    { name: 'dev', tier: 'haiku', parent: 'lead', grant: 4 }], scenario: { default: { turns: [{ steps: [{ text: 'OK.' }] }] } } } }
}
export default async function (rig) {
  const p = new Proof('tool-grants')
  const q = s => String(s).replace(/'/g, "''")
  const tools = name => { const s = rig.one(`SELECT scope FROM ot.agents WHERE name='${name}'`).scope; return (typeof s === 'string' ? JSON.parse(s) : s).tools }
  const store = (name, t) => rig.exec(`UPDATE ot.agents SET scope = jsonb_set(scope,'{tools}','${q(JSON.stringify(t))}') WHERE name='${name}'`)
  const has = name => { const t = tools(name); return { web: t.web, mcp: t.mcp, team: t.orgtree?.team ?? true, replaced: t.orgtree_disabled === true } }
  const same = (a, b) => JSON.stringify(a) === JSON.stringify(b)
  const save = (name, body) => rig.api('POST', `/api/orgs/${rig.org}/nodes/${name}/scope`, body)
  const reset = () => { for (const n of ['boss', 'lead', 'dev']) store(n, OFF) }
  const off = { web: false, mcp: [], team: false, replaced: false }, on = { web: true, mcp: ['voice'], team: true, replaced: true }
  const all = { web: true, mcp: ['voice'], orgtree: { team: true }, orgtree_disabled: true }
  const defaults = () => JSON.stringify(rig.sql(`SELECT settings->'default_tools' AS t FROM ot.orgs WHERE slug='${q(rig.org)}'`))

  reset()
  const before = defaults()
  await save('dev', { tools: { ...OFF, ...all }, raise_tools: all })
  p.check('a settings save gives every kind of tool to both superiors', ['dev', 'lead', 'boss'].every(n => same(has(n), on)), { dev: has('dev'), lead: has('lead'), boss: has('boss') })

  reset(); store('dev', { ...OFF, web: true, mcp: ['voice'], orgtree: { docket: true, team: true } })
  await save('dev', { effort: 'low' })
  await save('dev', { tools: { ...tools('dev'), edit: false } })
  p.check('saving something else does not pass up a stored tool without effect', same(has('lead'), off) && same(has('boss'), off), { lead: has('lead'), boss: has('boss') })
  await save('dev', { raise_tools: { mcp: ['voice'] } })
  p.check('turning that stored tool on passes up only it', ['lead', 'boss'].every(n => same(has(n), { ...off, mcp: ['voice'] })), { lead: has('lead'), boss: has('boss') })
  await save('boss', { tools: { ...tools('boss'), mcp: [] } })
  p.check('turning it off on a superior still works', same(has('boss'), off), has('boss'))

  reset()
  const hired = await rig.op({ op: 'hire', name: 'scout', parent: 'lead', tier: 'haiku', grant: 0, tools: { ...OFF, ...all }, raise_tools: all })
  p.check('a hire gives the tools turned on in its draft to both superiors', same(has('scout'), on) && same(has('lead'), on) && same(has('boss'), on), { hired, scout: has('scout'), lead: has('lead') })
  reset()
  const clamped = await rig.op({ op: 'hire', name: 'plain', parent: 'lead', tier: 'haiku', grant: 0, tools: { ...OFF, web: true, mcp: ['voice'] } })
  p.check('a hire that turned nothing on is clamped with a warning, as before', !tools('plain').web && tools('plain').mcp.length === 0 && same(has('lead'), off) && /clamped/.test(JSON.stringify(clamped)), clamped)
  p.check("the organization's defaults for later hires are unchanged", defaults() === before, { before, after: defaults() })

  // lead may manage its team, but has no web itself
  store('boss', { ...OFF, orgtree: { docket: true, team: true } }); store('lead', { ...OFF, orgtree: { docket: true, team: true } })
  const refused = await rig.tool('lead', 'orgtree_retool', { node: 'dev', tools: { web: true } })
  p.check("an agent still can't grant what it doesn't hold", !refused.ok && /nobody grants above themselves/.test(refused.text) && has('lead').web === false, refused)
  p.keep(rig, { grep: /ERROR/ })
  return p.summary()
}

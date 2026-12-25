// Proof: a top-level agent changes a setting of its own that only a superior may change, through a temporary
// superior (glossary: orgtree-change-your-own-settings). Fake Claude Code, two synthetic accounts.
//   1  sol: his turn hires a superior above him; its first turn changes his account, puts him back on top and
//      writes to him; his next turn retires it, on the new account. Credits, place and team as before
//   2  lea, step by step: refused on herself; too few free credits; what she can't do while she is below (the user,
//      outside mail, her superior); what the superior can't give her; what comes back when she is on top again
//   3  while her turn runs the change waits for its end. Put back on top before that, the change is dropped; the
//      superior that waits until the change has applied steps back safely
//      A dearer model needs credits from the superior; the account is changed after it
//   4  it stops halfway: the superior is at its limit. She can't undo it; the user moves her up and retires it
//   5  the user and the org mailbox: an audience of her own holds while she is below; without a mailbox holder, outside
//      mail that comes in meanwhile makes the temporary superior the holder
//   6  a swap and a promoted project: rights go with the place, an agent's other settings stay its own
// Run: node tools/rig/rig.mjs run tools/rig/proofs/self-change.mjs

import fs from 'node:fs'
import path from 'node:path'

import { SEED_SETTLE_TIMEOUT } from '../seed-settle.mjs'
import { Proof } from '../proof.mjs'

const near = (a, b) => Math.abs(a - b) < 1e-6
const short = r => r.ok ? 'ok' : String(r.text ?? '').slice(0, 260)

export default async function (rig) {
  const p = new Proof('self-change')
  const home = path.join(rig.data, 'rig-home', 'claude-b')
  fs.mkdirSync(home, { recursive: true })
  fs.writeFileSync(path.join(home, '.credentials.json'), '{}')
  fs.writeFileSync(path.join(home, '.claude.json'), JSON.stringify({ oauthAccount: { emailAddress: 'rig-b@example.invalid' } }))
  const B = (await rig.api('POST', '/api/accounts', { provider: 'claude', kind: 'imported', path: home })).id

  const resetsAt = Math.floor(Date.now() / 1000) + 7200
  const call = (tool, args) => ({ tool: `orgtree_${tool}`, args })
  const superior = (name, extra = {}) => ({ name, tier: 'haiku', grant: 0, index: 0, hire_type: 'superior', account: 'primary',
    charter: 'Temporary superior: make the one change in your first message, step back, then do nothing more.', ...extra })
  rig.scenario({
    agents: {
      sol: { turns: [
        { match: ['PROOF-CHANGE'], once: true, steps: [call('hire', superior('sol-helper', { kickoff: 'PROOF-HELP' })), { text: 'Waiting for sol-helper.' }] },
        { match: ['PROOF-BACK'], once: true, steps: [call('retire', { node: 'sol-helper' }), { text: 'Done.' }] },
      ] },
      'sol-helper': { turns: [{ match: ['PROOF-HELP'], once: true, steps: [
        call('retool', { node: 'sol', account: B }), call('self_subjugate', { target: 'sol' }),
        call('message', { metadata: { to: 'sol' }, body: 'PROOF-BACK: your account is changed and you are on top again.' }), { text: 'Done.' }] }] },
      lea: { turns: [{ match: ['PROOF-LONG'], once: true, steps: [{ text: 'Working.' }, { sleep: 9000 }, { text: 'Done.' }] }] },
      stuck: { turns: [{ match: ['PROOF-STUCK'], steps: [
        { rate_limit: { status: 'rejected', resetsAt, rateLimitType: 'five_hour', overageStatus: 'rejected' } },
        { result: { is_error: true, text: "You've hit your limit · resets 7am" } }] }] },
    },
    default: { turns: [{ name: 'default', steps: [{ text: 'OK.' }] }] },
  })
  await rig.waitFor(() => rig.sql('SELECT 1 FROM ot.turns WHERE ended_at IS NULL').length === 0, { timeout: SEED_SETTLE_TIMEOUT, what: 'seed turns' })
  const ORG = `(SELECT id FROM ot.orgs WHERE slug='${rig.org}' AND state='active')`
  const seat = name => rig.one(`SELECT a.id, a.state, a.tier, a.account, a.pending_account, a.frozen, a.charter, a.team_charter, a.seat::float8 AS seat, a.grant_credits::float8 AS grant, a.scope,
    (SELECT s.name FROM ot.agents s WHERE s.id = a.parent_id) AS above FROM ot.agents a WHERE a.org_id = ${ORG} AND a.name = '${name}' ORDER BY a.id DESC LIMIT 1`)
  const wait = async (what, fn, timeout = 60000) => { try { return await rig.waitFor(fn, { what, timeout }) } catch (e) { p.note(e.message); return null } }
  const hire = (name, grant, extra = {}) => rig.op({ op: 'hire', name, tier: 'sonnet', grant, charter: 'Synthetic fixture only', account: 'primary', ...extra })

  // ---------------------------------------------------------------- 1: the agents do it in their own turns
  await hire('sol', 6)
  await hire('sol-report', 1, { parent: 'sol', tier: 'haiku' })
  const sol = seat('sol')
  await rig.userMail('sol', 'PROOF-CHANGE: move to the other account.')
  await wait('sol to retire his helper', () => seat('sol-helper')?.state === 'archived' || null, 90000)
  const solNow = seat('sol')
  p.check('1: in their own turns: sol hires a superior, it changes his account and steps back, he retires it', seat('sol-helper')?.state === 'archived' && solNow.account === B && solNow.above === null, solNow)
  p.check('1: his credits and his report are as before', near(solNow.grant, sol.grant) && seat('sol-report').above === 'sol' && seat('sol-report').state === 'live', { before: sol.grant, after: solNow.grant })
  p.check('1: the turn that retires it already runs on the new account', rig.fakeLog('sol').filter(l => l.kind === 'start').some(l => /claude-b/.test(l.config_dir ?? '')), rig.fakeLog('sol').filter(l => l.kind === 'start').map(l => l.config_dir))

  // ---------------------------------------------------------------- 2: step by step
  await hire('lea', 3, { effort: 'high', model_version: '5', peer_mail: false, account_fallback: true, session: 'session0' })
  await hire('lea-report', 1, { parent: 'lea', tier: 'haiku' })
  const own = seat('lea')
  const self = await rig.tool('lea', 'orgtree_retool', { node: 'lea', account: B })
  const low = await rig.tool('lea-report', 'orgtree_retool', { node: 'lea-report', account: B })
  p.check('2: refused on herself, with the page named; an agent that has a superior is sent to it', !self.ok && /on yourself only team_charter/.test(self.text) && /orgtree-change-your-own-settings/.test(self.text)
    && !low.ok && /ask your superior/.test(low.text) && !/orgtree-change/.test(low.text), [short(self), short(low)])
  const reach = async () => ({
    user: short(await rig.tool('lea', 'orgtree_message', { to: 'user', body: 'reach', notice: true })),
    ask: await rig.tool('lea', 'orgtree_ask', { question: 'Which one?', options: [{ label: 'a' }, { label: 'b' }] }).then(r => /user's desk/.test(r.text ?? '') ? 'user' : /went to your superior/.test(r.text ?? '') ? 'superior' : short(r)),
  })
  const top = await reach()
  const big = await rig.tool('lea', 'orgtree_hire', superior('lea-helper', { tier: 'opus' }))
  p.check('2: too few free credits: the hire is refused and nothing changes', !big.ok && !seat('lea-helper') && near(seat('lea').grant, own.grant), short(big))
  const freed = await rig.tool('lea', 'orgtree_retire', { node: 'lea-report' })
  const lent = await rig.tool('lea', 'orgtree_hire', superior('lea-helper', { model_version: '4.5' }))
  const below = seat('lea')
  p.check('2: with room it goes in above her and she pays its seat', freed.ok && lent.ok && below.above === 'lea-helper' && near(below.grant, own.grant - seat('lea-helper').seat), { lent: short(lent), below: below.grant, own: own.grant })
  const under = await reach()
  p.check('2: below it she can\'t write to the user, and her question goes to it', top.user === 'ok' && top.ask === 'user' && /only top-level agents/.test(under.user) && under.ask === 'superior', { top, under })
  const undo = [await rig.tool('lea', 'orgtree_retire', { node: 'lea-helper' }), await rig.tool('lea', 'orgtree_self_subjugate', { target: 'lea-helper' }), await rig.tool('lea', 'orgtree_move', { node: 'lea', new_parent: 'user' })]
  p.check('2: below it she can neither retire it, nor swap places, nor move up', undo.every(r => !r.ok), undo.map(short))
  const dir = path.join(rig.data, 'not-hers')
  fs.mkdirSync(dir, { recursive: true })
  const wide = [await rig.tool('lea-helper', 'orgtree_retool', { node: 'lea', add_dirs: [{ path: dir, mode: 'rw' }] }),
    await rig.tool('lea-helper', 'orgtree_retool', { node: 'lea', permission_mode: 'bypassPermissions' }),
    await rig.tool('lea-helper', 'orgtree_reallocate', { node: 'lea', delta: 5 })]
  p.check('2: it can give her no folder, permission mode or credits it doesn\'t have', wide.every(r => !r.ok), wide.map(short))
  const change = await rig.tool('lea-helper', 'orgtree_retool', { node: 'lea', account: B, effort: 'low', charter: 'Changed charter.' })
  const changed = seat('lea')
  p.check('2: it changes her account, effort and charter', change.ok && changed.account === B && changed.scope.effort === 'low' && changed.charter === 'Changed charter.', short(change))
  const back = await rig.tool('lea-helper', 'orgtree_self_subjugate', { target: 'lea' })
  const again = seat('lea')
  p.check('2: it puts her back on top with all her credits', back.ok && again.above === null && near(again.grant, own.grant) && seat('lea-helper').above === 'lea', { back: short(back), grant: again.grant })
  p.check('2: account and charter stay changed', again.account === B && again.charter === 'Changed charter.')
  p.check('2: the new effort stays, and so do her own other settings', again.scope.effort === 'low' && again.scope.model_version === '5' && again.scope.peer_mail === own.scope.peer_mail && again.scope.account_fallback === own.scope.account_fallback && again.scope.session === own.scope.session,
    { before: own.scope, after: again.scope })
  p.check('2: the superior keeps its own model version too', seat('lea-helper').scope.model_version === '4.5', seat('lea-helper').scope)
  const gone = await rig.tool('lea', 'orgtree_retire', { node: 'lea-helper' })
  const after = await reach()
  p.check('2: she retires it, and reaches the user as before', gone.ok && after.user === 'ok' && after.ask === 'user', { gone: short(gone), after })

  // ---------------------------------------------------------------- 3: while her turn runs
  const busy = async () => {
    await rig.userMail('lea', 'PROOF-LONG')
    await wait('her long turn', () => rig.sql(`SELECT 1 FROM ot.turns WHERE agent_id = ${seat('lea').id} AND ended_at IS NULL`).length || null, 20000)
  }
  await busy()
  const h2 = await rig.tool('lea', 'orgtree_hire', superior('early'))
  const q = await rig.tool('early', 'orgtree_retool', { node: 'lea', account: 'primary' })
  const b2 = await rig.tool('early', 'orgtree_self_subjugate', { target: 'lea' })
  p.check('3: during her turn the change waits, and the answer says so', h2.ok && q.ok && b2.ok && /"queued": true/.test(q.text) && !!seat('lea').pending_account && seat('lea').account === B, q.text?.slice(0, 200))
  await wait('the end of her turn', () => seat('lea').pending_account === null || null, 30000)
  const why = rig.sql(`SELECT detail FROM ot.events WHERE org_id = ${ORG} AND op = 'account_queue_dropped' ORDER BY id DESC LIMIT 1`)[0]?.detail
  p.check('3: put back on top before it applied, the change is dropped', seat('lea').account === B && !!why, why)
  await rig.tool('lea', 'orgtree_retire', { node: 'early' })
  await busy()
  const h3 = await rig.tool('lea', 'orgtree_hire', superior('patient'))
  const seen = async () => { const r = await rig.tool('patient', 'orgtree_state_inspect', { node: 'lea' }); return r.text ?? '' }
  const q3 = await rig.tool('patient', 'orgtree_retool', { node: 'lea', account: 'primary' })
  const before = await seen()
  const done = await wait('the superior to see the change', async () => { const r = await rig.tool('patient', 'orgtree_retool', { node: 'lea', account: 'primary' }); return r.ok && !/"queued": true/.test(r.text) ? r.text : null }, 30000)
  p.note(JSON.stringify({ inspect: (before.match(/[^\n]*account[^\n]*/g) ?? []).slice(0, 8), done }))
  const b3 = await rig.tool('patient', 'orgtree_self_subjugate', { target: 'lea' })
  p.check('3: asking again until it no longer waits, then stepping back, keeps the change', h3.ok && q3.ok && !!done && b3.ok && seat('lea').account === null && seat('lea').above === null, { account: seat('lea').account })

  const seats = Object.fromEntries(rig.sql(`SELECT DISTINCT tier, seat::float8 AS seat FROM ot.agents WHERE org_id = ${ORG} AND kind = 'agent'`).map(t => [t.tier, t.seat]))
  const more = seats.opus - seats.sonnet
  await rig.op({ op: 'reallocate', node: 'lea', delta: 4 })
  const purse = seat('lea')
  await busy()
  const until = (who, tool, args) => wait(`${tool} by ${who} to have applied`, async () => { const r = await rig.tool(who, `orgtree_${tool}`, args); return !/"queued": true/.test(r.text ?? '') ? r : null }, 30000)
  const dearer = { node: 'lea', tier: 'opus' }
  const poor = await rig.tool('lea', 'orgtree_hire', superior('poor'))
  const asked = await rig.tool('poor', 'orgtree_switch_model', dearer)
  const no = await until('poor', 'switch_model', dearer)
  const out = await rig.tool('poor', 'orgtree_self_subjugate', { target: 'lea' })
  p.check('3: a superior without credits: the dearer model is refused when asked for again after the turn; it steps back and nothing is lost', poor.ok && asked.ok && no && !no.ok && /credit/.test(no.text)
    && out.ok && seat('lea').tier === 'sonnet' && seat('lea').above === null && near(seat('lea').grant, purse.grant), { no: no && short(no), more })
  await rig.tool('lea', 'orgtree_retire', { node: 'poor' })
  await busy()
  const rich = await rig.tool('lea', 'orgtree_hire', superior('rich', { grant: more }))
  const sw = await rig.tool('rich', 'orgtree_switch_model', dearer)
  const model = await until('rich', 'switch_model', dearer)
  const named = await rig.tool('rich', 'orgtree_switch_model', { ...dearer, account: B })
  const acct = await until('rich', 'retool', { node: 'lea', account: B })
  const b4 = await rig.tool('rich', 'orgtree_self_subjugate', { target: 'lea' })
  p.check('3: with the difference in its grant: the switch waits for the turn, then applies; then the account; both stay', rich.ok && /"queued": true/.test(sw.text) && model?.ok && acct?.ok && b4.ok
    && seat('lea').tier === 'opus' && seat('lea').account === B && seat('lea').above === null, { model: model?.text, account: seat('lea').account })
  p.check('3: once the model is changed, the same call with an account is refused', !named.ok && /orgtree_retool/.test(named.text), short(named))
  await rig.tool('lea', 'orgtree_retire', { node: 'rich' })
  p.check('3: afterwards she has paid just the difference', near(seat('lea').grant, purse.grant - more), { before: purse.grant, after: seat('lea').grant, more })

  // ---------------------------------------------------------------- 4: it stops halfway
  await hire('mia', 4)
  const mia = seat('mia')
  const s = await rig.tool('mia', 'orgtree_hire', superior('stuck', { kickoff: 'PROOF-STUCK' }))
  await wait('stuck to freeze', () => seat('stuck').frozen || null, 40000)
  p.check('4: the superior is at its limit and mia sits below it', s.ok && !!seat('stuck').frozen && seat('mia').above === 'stuck', seat('stuck').frozen)
  const up = await rig.op({ op: 'move', node: 'mia', new_parent: null }).then(r => ({ ok: true, r }), e => ({ ok: false, text: e.message }))
  const off = await rig.op({ op: 'retire', node: 'stuck' }).then(r => ({ ok: true, r }), e => ({ ok: false, text: e.message }))
  const free = seat('mia')
  p.check('4: the user moves her to the top and retires it; she is still there', up.ok && off.ok && free.state === 'live' && free.above === null && seat('stuck').state === 'archived', { up, off, free: free.grant, before: mia.grant })

  // ---------------------------------------------------------------- 5: audiences
  const O = (await rig.api('POST', '/api/orgs', { name: 'Rig Other Org', dirs: [], net_autoconnect: false })).slug
  await rig.op({ op: 'hire', name: 'zoe', tier: 'sonnet', grant: 5, charter: 'Synthetic fixture only' }, { org: O })
  const inO = `(SELECT id FROM ot.orgs WHERE slug='${O}' AND state='active')`
  const holder = () => rig.sql(`SELECT grantee FROM ot.audiences WHERE org_id = ${inO} AND grantor = '@extern' AND revoked_at IS NULL ORDER BY id`).map(r => r.grantee).join()
  const got = (name, text) => rig.sql(`SELECT 1 FROM ot.mail m JOIN ot.agents a ON a.id = m.recipient_agent_id WHERE a.org_id = ${inO} AND a.name = '${name}' AND m.body LIKE '%${text}%'`).length
  const zoe = (tool, args, who = 'zoe') => rig.tool(who, `orgtree_${tool}`, args, { org: O })
  await zoe('hire', superior('zoe-helper'))
  const out0 = await zoe('message', { to: `@org:${rig.org}`, body: 'from below' })
  await rig.tool('boss', 'orgtree_message', { to: `@org:${O}`, body: 'IN-1' })
  p.check('5: without a holder she can\'t write outside from below, and mail that comes in makes the superior the holder', !out0.ok && holder() === 'zoe-helper' && got('zoe-helper', 'IN-1') === 1, { out: short(out0), holder: holder() })
  await zoe('self_subjugate', { target: 'zoe' }, 'zoe-helper')
  await zoe('retire', { node: 'zoe-helper' })
  await rig.tool('boss', 'orgtree_message', { to: `@org:${O}`, body: 'IN-2' })
  const top2 = await zoe('message', { to: `@org:${rig.org}`, body: 'from the top' })
  p.note(JSON.stringify({ afterRetire: holder(), zoeGot: got('zoe', 'IN-2'), helperGot: got('zoe-helper', 'IN-2'), top2: short(top2), rows: rig.sql(`SELECT grantee, grantor, revoked_at FROM ot.audiences WHERE org_id = ${inO}`) }))
  await rig.api('POST', `/api/orgs/${O}/audiences`, { action: 'grant', node: 'zoe', target: 'extern', reason: 'proof' })
  await rig.api('POST', `/api/orgs/${O}/audiences`, { action: 'grant', node: 'zoe', reason: 'proof' })
  await zoe('hire', superior('zoe-second'))
  const out1 = await zoe('message', { to: `@org:${rig.org}`, body: 'from below, holding it' }), user1 = await zoe('message', { to: 'user', body: 'reach', notice: true })
  await rig.tool('boss', 'orgtree_message', { to: `@org:${O}`, body: 'IN-3' })
  p.check('5: with audiences of her own she keeps the org mailbox and the user while below', out1.ok && user1.ok && holder() === 'zoe' && got('zoe', 'IN-3') === 1, { out: short(out1), user: short(user1), holder: holder() })

  // ---------------------------------------------------------------- 6: swap, and a promoted project
  await hire('x', 0, { parent: 'boss', tier: 'haiku', model_version: '4.5', org_visibility: 'self', peer_mail: false })
  await hire('y', 0, { parent: 'boss', effort: 'high', model_version: '5', org_visibility: 'team' })
  const swapped = await rig.tool('boss', 'orgtree_swap', { a: 'x', b: 'y' })
  const [x, y] = [seat('x').scope, seat('y').scope]
  p.check('6: a swap exchanges the rights and leaves effort, model version and peer mail with each agent', swapped.ok && x.org_visibility === 'team' && y.org_visibility === 'self'
    && x.model_version === '4.5' && x.effort === undefined && x.peer_mail === false && y.model_version === '5' && y.effort === 'high' && y.peer_mail !== false, { x, y, swapped: short(swapped) })
  await hire('pam', 2, { effort: 'high', model_version: '5' })
  const box = await rig.tool('pam', 'orgtree_project', { action: 'create', name: 'box', index: 0 })
  const was = seat('box').scope
  const promoted = await rig.tool('pam', 'orgtree_self_subjugate', { target: 'box' })
  p.check('6: a promoted project keeps its own settings, and so does the agent below it', box.ok && promoted.ok && seat('pam').above === 'box' && JSON.stringify(seat('box').scope) === JSON.stringify(was)
    && seat('pam').scope.effort === 'high' && seat('pam').scope.model_version === '5', { promoted: short(promoted), box: seat('box').scope })

  p.keep(rig, { agents: ['sol', 'sol-helper', 'lea'], grep: /hire|subjugat|account|retool/i })
  return p.summary()
}

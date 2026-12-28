// Proof: a `.mailhub-invite` file an agent sent shows as a card in the real app, and joins a real secure Mail hub through
// the join dialog (docs/agents/mail-and-hub.md, the invite card). Loopback only, synthetic data, offscreen in Session 0.
//   1  the hub's own command writes the files; rhea sends them with orgtree_send_file
//   2  the card shows the hub and "Not joined", and nothing has connected to the hub's address
//   3  a click opens the dialog, still nothing has connected; Join joins, and the card says "Connected"
//   4  the desk in a window of its own: the dialog opens in that window, not in the main one
// Run: node tools/rig/rig.mjs run tools/rig/proofs/invite-card.mjs --ui <renderer bundle>
//   --hub <orgtree-mailhub.exe 2.10.1 or newer> --hub-pg <HUB_TEST_PG folder>
import { spawnSync } from 'node:child_process'
import fs from 'node:fs'
import net from 'node:net'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

import { runDesktop } from '../desktop.mjs'
import { cleanEnv } from '../lib.mjs'
import { Proof } from '../proof.mjs'
import { HubWorld } from '../realhubs.mjs'
import { SEED_SETTLE_TIMEOUT } from '../seed-settle.mjs'

let world, hub, door, connections = 0

export async function setup(flags) {
  for (const k of ['hub', 'hub-pg']) if (typeof flags[k] !== 'string') throw new Error(`--${k} <path> is needed; see the top of this file`)
  world = await new HubWorld(flags['hub-pg'], 'invite').start()
  hub = await world.hub(flags.hub, 'garden', { multihub: true, env: { HUB_SECURE: '1' } })
  // the address the invites name: a door in front of the hub that counts who comes
  door = net.createServer(c => {
    connections++
    const to = net.connect(hub.port, '127.0.0.1')
    c.pipe(to).pipe(c)
    for (const s of [c, to]) s.on('error', () => { c.destroy(); to.destroy() })
  })
  await new Promise(r => door.listen(0, '127.0.0.1', r))
  door.unref()
  return { hub: flags.hub, reachHubs: [`http://127.0.0.1:${door.address().port}`],
    fixture: { org: { name: 'Invites' }, agents: [{ name: 'rhea', tier: 'haiku', grant: 4 }], scenario: { default: { turns: [{ steps: [{ text: 'OK.' }] }] } } } }
}

export default async function (rig) {
  const p = new Proof('invite-card'), url = `http://127.0.0.1:${door.address().port}`
  try {
    await rig.waitFor(() => rig.sql('SELECT 1 FROM ot.turns WHERE ended_at IS NULL').length === 0, { what: 'the seed turn settles', timeout: SEED_SETTLE_TIMEOUT })
    const folder = path.join(rig.data, 'scratch', rig.org, 'rhea')
    for (const name of ['first', 'second']) {
      const made = spawnSync(hub.exe, ['invite', 'create', '--label', name, '--hub', url, '--uses', '1', '--expires', '1h', '--out', path.join(folder, `${name}.mailhub-invite`)],
        { encoding: 'utf8', windowsHide: true, env: { ...cleanEnv(), HUB_DATABASE_URL: hub.db, HUB_DATA: path.join(hub.dir, 'data'), HUB_NAME: 'Garden hub' } })
      p.check(`the hub writes ${name}.mailhub-invite and does not print the code`, made.status === 0 && !/mhi1_/.test(made.stdout + made.stderr), made.stderr.slice(-300))
    }
    rig.scenario({ default: { turns: [{ steps: [...['first', 'second'].map(name => ({ tool: 'orgtree_send_file', id: `toolu_${name}`, args: { path: `${name}.mailhub-invite`, note: 'Your invite' } })), { text: 'Both sent.' }] }] } })
    await rig.userMail('rhea', 'Send me the two invites.')
    await rig.waitTurns('rhea', rig.turns('rhea').filter(t => t.ended_at).length + 1)
    const seen = () => connections
    const counter = path.join(p.dir, 'connections.txt')
    const beat = setInterval(() => fs.writeFileSync(counter, String(seen())), 50)
    const result = await runDesktop(rig, fileURLToPath(new URL('../desktop/invite-card.cjs', import.meta.url)),
      { preset: 'wide', out: path.join(p.dir, 'desktop'), timeout: 240000, args: { counter, org: rig.org } })
    clearInterval(beat)
    p.file('desktop.json', result)
    const v = result.value ?? {}
    p.check('the window script ran to its end', result.ok, result.error ?? result.electronOutput)
    p.check('Session 0, muted, clipboard stubbed', result.session?.electron === 0 && result.guards?.muted === true && result.guards?.clipboardStub === true, { session: result.session, guards: result.guards })
    p.check('the card shows the hub, its address and that it is not joined', /Garden hub/.test(v.before ?? '') && v.before.includes(`${url} Not encrypted`) && /Not joined/.test(v.before), v.before)
    p.check('the invite code is nowhere in the page', v.code === false)
    p.check('nothing connected to the hub before Join', v.connectionsBefore === 0, v.connectionsBefore)
    p.check('the dialog starts on this organization', v.org === rig.org, v.org)
    p.check('after Join the card says Connected', /Connected · hub version/.test(v.after ?? ''), v.after)
    p.check('and the organization has the hub', ((await rig.api('GET', `/api/orgs/${rig.org}`)).net?.hubs ?? []).some(h => h.address === url && h.connected))
    p.check('from a desk in its own window, the dialog opens in that window and nowhere else', v.popout?.there === true && v.popout?.here === false, v.popout)
    p.keep(rig, { agents: ['rhea'], grep: /invite|hub/i })
    const log = rig.engineLog()
    p.check('the engine log tells of the join and never holds the invite code', log.includes('accept-invite') && !log.includes('mhi1_'), { bytes: log.length })
    return p.summary()
  } finally { door.close(); world.stop() }
}

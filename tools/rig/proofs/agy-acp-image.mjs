// Proof: Antigravity ACP inline image blocks (Q5 / Handoff §6.2), capability
// gate, 5 MiB size cap, and -32602 path-only fallback.
//   imgok:  imageCapability=true + small PNG -> prompt carries 1 image/png block after text.
//   imgrej: rejectImage=true -> first prompt rejected with -32602, driver retries text-only
//           (image_count=0) and completes turn cleanly without error.
//   imgcap: imageCapability=false -> sends text-only (image_count=0) directly.
//   imgmid: a PNG that arrives during the turn goes into it as an image block.
//   imgbig: > 5 MiB PNG exceeds inline cap -> sends text-only (image_count=0) directly.
// Run: node tools/rig/rig.mjs run tools/rig/proofs/agy-acp-image.mjs

import fs from 'node:fs'
import path from 'node:path'
import { SEED_SETTLE_TIMEOUT } from '../seed-settle.mjs'
import { Proof } from '../proof.mjs'

const AGENTS = ['imgok', 'imgrej', 'imgcap', 'imgbig', 'imgmid']

export async function setup() {
  return {
    fixture: {
      org: { name: 'Antigravity ACP image proof' },
      agents: [
        { name: 'boss', tier: 'opus', grant: 24, title: 'Rig lead', charter: 'You lead the rig org. You exist only in test runs.' },
      ],
    },
  }
}

// Minimal valid 1x1 red PNG (68 bytes).
const SMALL_PNG = Buffer.from(
  'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==',
  'base64'
)

export default async function (rig) {
  const p = new Proof('agy-acp-image')
  rig.scenario({
    agents: {
      imgok: { turns: [{ name: 'ok', match: 'IMG-OK', steps: [{ text: 'Saw red PNG inline.' }] }] },
      imgrej: { turns: [{ name: 'rej', match: 'IMG-REJ', steps: [{ text: 'Fell back to attachment path.' }] }] },
      imgcap: { turns: [{ name: 'nocap', match: 'IMG-NOCAP', steps: [{ text: 'No image capability.' }] }] },
      imgmid: { turns: [{ name: 'wait', match: 'IMG-WAIT', steps: [{ wait_steer_ms: 30000 }, { text: 'Done.' }] }, { name: 'mid', match: 'IMG-MID', steps: [{ text: 'Saw it.' }] }] },
      imgbig: { turns: [{ name: 'big', match: 'IMG-BIG', steps: [{ text: 'Oversized image sent by path.' }] }] },
    },
    default: { turns: [{ name: 'default', steps: [{ text: 'OK.' }] }] },
  })

  await rig.waitFor(() => rig.sql('SELECT 1 FROM ot.turns WHERE ended_at IS NULL').length === 0, {
    what: 'seed turns to settle',
    timeout: SEED_SETTLE_TIMEOUT,
  })
  await rig.api('PUT', '/api/app-settings/runtime', { antigravity_transport: 'acp' })

  for (const name of AGENTS) {
    await rig.op({ op: 'hire', name, parent: 'boss', tier: 'flash', title: `ACP image ${name}` })
  }
  const ids = Object.fromEntries(AGENTS.map(a => [a, rig.agentRow(a).id]))
  const setFixture = (name, obj) => {
    const dir = rig.one(`SELECT scratch_dir FROM ot.agents WHERE id = ${ids[name]}`).scratch_dir
    fs.mkdirSync(dir, { recursive: true })
    fs.writeFileSync(path.join(dir, 'agy-acp-fixture.json'), JSON.stringify(obj))
  }
  setFixture('imgrej', { rejectImage: true })
  setFixture('imgcap', { imageCapability: false })

  // Place test PNGs inside the run's throwaway directory.
  const imgDir = path.join(rig.data, 'test-images')
  fs.mkdirSync(imgDir, { recursive: true })
  const smallPng = path.join(imgDir, 'red-1x1.png')
  const hugePng = path.join(imgDir, 'oversized.png')
  fs.writeFileSync(smallPng, SMALL_PNG)
  // 5.2 MiB (> 5 MiB inline cap)
  const hugeBuf = Buffer.alloc(5 * 1024 * 1024 + 200 * 1024, 0)
  SMALL_PNG.copy(hugeBuf, 0)
  fs.writeFileSync(hugePng, hugeBuf)

  const log = (agent, kind) => rig.fakeLog(agent).filter(l => !kind || l.kind === kind)
  const sendWith = (agent, text, file) =>
    rig.api('POST', `/api/orgs/${rig.org}/nodes/${agent}/message`, { text, attachments: [file] })

  await Promise.all([
    sendWith('imgok', 'IMG-OK: inspect red pixel.', smallPng),
    sendWith('imgrej', 'IMG-REJ: test -32602 fallback.', smallPng),
    sendWith('imgcap', 'IMG-NOCAP: image capability off.', smallPng),
    sendWith('imgbig', 'IMG-BIG: image above 5 MiB cap.', hugePng),
  ])
  const [[ok1], [rej1], [cap1], [big1]] = await Promise.all([
    rig.waitTurns('imgok', 1, { timeout: SEED_SETTLE_TIMEOUT }),
    rig.waitTurns('imgrej', 1, { timeout: SEED_SETTLE_TIMEOUT }),
    rig.waitTurns('imgcap', 1, { timeout: SEED_SETTLE_TIMEOUT }),
    rig.waitTurns('imgbig', 1, { timeout: SEED_SETTLE_TIMEOUT }),
  ])

  const okPrompts = log('imgok', 'prompt_received')
  p.check('imgok: turn-starting prompt sends inline image/png base64 block when promptCapabilities.image is true',
    !ok1.error && okPrompts.length === 1 && okPrompts[0].image_count === 1
    && okPrompts[0].image_mimes?.[0] === 'image/png' && okPrompts[0].image_bytes?.[0] > 0,
    { error: ok1.error, prompts: okPrompts.map(x => ({ count: x.image_count, mimes: x.image_mimes, bytes: x.image_bytes })) })

  const rejPrompts = log('imgrej', 'prompt_received')
  p.check('imgrej: -32602 image rejection falls back cleanly to path-only text prompt without failing the turn',
    !rej1.error && rejPrompts.length === 2
    && rejPrompts[0].rejected_image === true && rejPrompts[0].image_count === 1
    && !rejPrompts[1].rejected_image && rejPrompts[1].image_count === 0
    && /red-1x1\.png/.test(rejPrompts[1].text ?? ''),
    { error: rej1.error, prompts: rejPrompts.map(x => ({ count: x.image_count, rejected: x.rejected_image })) })

  const capPrompts = log('imgcap', 'prompt_received')
  p.check('imgcap: promptCapabilities.image=false sends path-only text without inline image block',
    !cap1.error && capPrompts.length === 1 && capPrompts[0].image_count === 0
    && /red-1x1\.png/.test(capPrompts[0].text ?? ''),
    { error: cap1.error, prompts: capPrompts.map(x => ({ count: x.image_count })) })

  const bigPrompts = log('imgbig', 'prompt_received')
  p.check('imgbig: > 5 MiB PNG skips inline base64 and sends attachment path cleanly',
    !big1.error && bigPrompts.length === 1 && bigPrompts[0].image_count === 0
    && /oversized\.png/.test(bigPrompts[0].text ?? ''),
    { error: big1.error, prompts: bigPrompts.map(x => ({ count: x.image_count })) })

  await rig.userMail('imgmid', 'IMG-WAIT: wait for a picture.')
  await rig.waitFor(() => log('imgmid', 'step').some(l => l.step?.wait_steer_ms), { what: 'imgmid waiting', timeout: SEED_SETTLE_TIMEOUT })
  await sendWith('imgmid', 'IMG-MID: here it is.', smallPng)
  const mid = await rig.waitFor(() => log('imgmid', 'prompt_received').find(l => (l.text ?? '').includes('IMG-MID')), { what: 'the picture', timeout: SEED_SETTLE_TIMEOUT })
  p.check('imgmid: a picture that arrives during the turn goes into it', mid.active_turn === true && mid.image_count === 1 && /an IMAGE, sent along/.test(mid.text), mid)

  // Remove the 5.2 MiB temp file once done so evidence/runs stay small.
  fs.rmSync(hugePng, { force: true })

  p.keep(rig, { agents: AGENTS, grep: /agy|acp|image|-32602/ })
  return p.summary()
}

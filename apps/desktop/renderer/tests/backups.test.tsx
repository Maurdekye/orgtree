// backups.test.tsx — App settings → Backups (docs/rust-engine/backups.md).
// Every request is recorded and answered here; the desktop's bridge is a
// recorder. Run:  node tests/run.mjs backups
import { flush, inAct, mountView } from './harness'
import test from 'node:test'
import type { TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { BackupsSettings, jobWords, whole } from '../src/canvas/backups'
import type { Backup, BackupJob, BackupStatus } from '../src/backups'

const status = (patch: Partial<BackupStatus> = {}): BackupStatus => ({
  set_up: true, running: null, failures: 0, error: null, warning: false, tested: null, last_act: null,
  last_good: { at: '2026-12-29T02:00:00Z', run: 'r2', stored: 6 * 1024 ** 3, bytes: 390 * 1024 ** 3, problem_count: 0, by: 'schedule' },
  place: { path: 'H:\\Orgtree backups', reachable: true, free: 3 * 1024 ** 4, total: 4 * 1024 ** 4, same_disk: false }, suggested: null,
  nightly_on: true, at: '04:00', keep_daily: 7, keep_weekly: 4, left_out: [], last_choice: ['u2'], has_key: true,
  orgs: [{ uuid: 'u1', slug: 'acme', name: 'Acme', bytes: 5 * 1024 ** 3 }, { uuid: 'u2', slug: 'beta', name: 'Beta', bytes: null }],
  copy_before_update: true, copies_before_update: [], copy_failed: null, ...patch,
})
const backup: Backup = { run: 'r2', finished: '2026-12-29T02:20:00Z', info: { started: '2026-12-29T02:00:00Z', by: 'acme/dana', version: '4.20.0',
  files: 1200, bytes: 390 * 1024 ** 3, stored: 6 * 1024 ** 3, orgs: ['acme'], left_out: ['beta'], problem_count: 1, problems: [{ path: 'data/profiles/x', why: 'locked' }] } }

type Call = { what: string; body?: unknown }
async function tab(t: TestContext, now: { status: BackupStatus }, answer: (call: Call) => unknown = () => undefined) {
  const globals = globalThis as unknown as Record<string, unknown>
  const host = window as unknown as Record<string, unknown>
  const saved = { fetch: globals.fetch, bridge: host.orgtreeDesktop }
  const calls: Call[] = []
  globals.fetch = async (input: unknown, init?: RequestInit) => {
    const call: Call = { what: `${init?.method ?? 'GET'} ${String(input).replace('/api/desktop/backups', '')}`, body: init?.body ? JSON.parse(String(init.body)) : undefined }
    calls.push(call)
    const said = answer(call)
    if (said instanceof Response) return said
    return new Response(JSON.stringify(said ?? (call.what === 'GET /list' ? { backups: [backup] } : now.status)))
  }
  host.orgtreeDesktop = {
    pickFolder: async () => { calls.push({ what: 'pick' }); return 'E:\\Back' },
    prepareRestoreFolder: async (picked: string) => { calls.push({ what: `prepare ${picked}` }); return { ok: true, folder: picked } },
    moveDataLocation: async (body: unknown) => { calls.push({ what: 'move', body }); return { ok: true } },
    quit: async () => { calls.push({ what: 'quit' }) },
  }
  const view = await mountView(<BackupsSettings toast={() => {}} active />, (el) => el)
  t.after(async () => { await view.unmount(); globals.fetch = saved.fetch; host.orgtreeDesktop = saved.bridge })
  await inAct(() => flush(10))
  const doc = view.el.ownerDocument
  return {
    calls, text: () => doc.body.textContent ?? '',
    sent: (what: string) => calls.filter((c) => c.what === what),
    async click(name: RegExp) {
      const all = [...doc.querySelectorAll('button')].filter((b) => name.test(b.getAttribute('aria-label') ?? b.textContent ?? ''))
      assert.ok(all.length > 0, `no button ${name} in: ${doc.body.textContent}`)
      await inAct(async () => { all.at(-1)!.click(); await flush(10) })
    },
    boxes: () => [...doc.querySelectorAll<HTMLInputElement>('.backup-orgs input')],
    doc,
  }
}

test('the words of a running job and of a result', () => {
  const job = (kind: BackupJob['kind'], now: BackupJob['now']): BackupJob => ({ kind, run: 'r', by: 'user', started: '', now })
  assert.equal(jobWords(job('backup', { part: 'org acme', files: 1200, bytes: 2048 })), 'Saving acme · 1,200 files, 2.0 KB')
  assert.equal(jobWords(job('backup', { part: 'database-log' })), 'Saving the database')
  assert.equal(jobWords(job('backup', null)), 'Saving your data')
  assert.equal(jobWords(job('restore', { part: 'check' })), 'Checking what was saved')
  assert.equal(whole(0), 'complete')
  assert.equal(whole(1), 'complete except for 1 file')
})

test('without a place: the suggested disk is one click, and the new key is shown once', async (t) => {
  const now = { status: status({ set_up: false, place: null, suggested: 'H:\\Orgtree backups', last_good: null }) }
  const v = await tab(t, now, (c) => c.what === 'PUT /place' ? { recovery_key: 'AAAAA-BBBBB' } : undefined)
  assert.ok(!v.text().includes('Back up now'))
  await v.click(/^Use/)
  assert.deepEqual(v.sent('PUT /place')[0]!.body, { folder: 'H:\\Orgtree backups' })
  assert.match(v.text(), /AAAAA-BBBBB/)
})

test('a folder that already has backups asks for their key', async (t) => {
  const v = await tab(t, { status: status({ place: null, suggested: null }) }, (c) => c.what !== 'PUT /place' ? undefined
    : (c.body as { key?: string }).key ? { recovery_key: null } : new Response(JSON.stringify({ detail: 'this folder already holds backups: enter their recovery key' }), { status: 422 }))
  await v.click(/^Choose a folder/)
  assert.match(v.text(), /already has backups/)
})

test('back up now offers every organization with the last choice', async (t) => {
  const v = await tab(t, { status: status() }, (c) => c.what === 'POST /run' ? { started: 'r3' } : undefined)
  await v.click(/^Back up now…/)
  assert.deepEqual(v.boxes().map((b) => b.checked), [true, false])
  assert.match(v.text(), /measuring/)
  await v.click(/^Back up now$/)
  assert.deepEqual(v.sent('POST /run')[0]!.body, { left_out: ['u2'] })
})

test('restore everything: the folder is checked first, then asked, then sent', async (t) => {
  const v = await tab(t, { status: status() })
  await v.click(/^Open the backup/)
  assert.match(v.text(), /complete except for 1 file/)
  assert.match(v.text(), /Without the files of beta/)
  await v.click(/^Restore everything/)
  assert.equal(v.sent('POST /list/r2').length, 0, 'nothing starts before the user has confirmed')
  await v.click(/^Restore$/)
  assert.deepEqual(v.calls.map((c) => c.what).filter((w) => /pick|prepare|POST/.test(w)), ['pick', 'prepare E:\\Back', 'POST /list/r2'])
  assert.deepEqual(v.sent('POST /list/r2')[0]!.body, { do: 'restore', to: 'E:\\Back' })
})

test('a finished restore waits for the user, and the switch copies nothing', async (t) => {
  const v = await tab(t, { status: status({ last_act: { do: 'restore', run: 'r2', at: '', to: 'E:\\Back', result: { files: 3, problems: [{ path: 'data/a', why: 'damaged' }] } } }) })
  assert.match(v.text(), /still uses the data it had/)
  assert.match(v.text(), /damaged/)
  await v.click(/^Switch to it/)
  await v.click(/^Switch$/)
  assert.deepEqual(v.sent('move')[0]!.body, { targetPath: 'E:\\Back', deletePrevious: false, restored: true })
})

test('files are picked by their name in the data folder', async (t) => {
  const v = await tab(t, { status: status() }, (c) => c.what.startsWith('GET /list/r2') ? { entries: c.what.endsWith('path=')
    ? [{ name: 'scratch', dir: true, size: 0, modified: null }] : [{ name: 'acme', dir: true, size: 0, modified: null }] } : undefined)
  await v.click(/^Open the backup/)
  await v.click(/^Copy files out/)
  await v.click(/^scratch\/$/)
  await inAct(async () => { v.doc.querySelector<HTMLInputElement>('.backup-files input')!.click(); await flush(4) })
  await v.click(/^Copy 1 to a folder/)
  assert.deepEqual(v.sent('POST /list/r2')[0]!.body, { do: 'files', paths: ['scratch/acme'], to: 'E:\\Back' })
})

test('going back names the version, then quits', async (t) => {
  const v = await tab(t, { status: status({ copies_before_update: [{ version: '4.19.0', at: '2026-12-28T10:00:00Z', bytes: 1024 }] }) })
  await v.click(/^Go back…/)
  assert.ok(v.doc.querySelector('a[href$="/releases/tag/v4.19.0"]'))
  await v.click(/^Go back and quit/)
  assert.deepEqual(v.calls.map((c) => c.what).filter((w) => /go-back|quit/.test(w)), ['POST /go-back', 'quit'])
})

test('no good backup for days is said plainly', async (t) => {
  const v = await tab(t, { status: status({ warning: true, failures: 3, error: 'the backup disk is full' }) })
  assert.match(v.text(), /last good backup is from/)
  assert.match(v.text(), /the backup disk is full/)
})

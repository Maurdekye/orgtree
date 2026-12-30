// Going back to the version before an update waits for one quit alone (main/go-back.ts).
import assert from 'node:assert/strict'
import fs from 'node:fs'
import path from 'node:path'
import test from 'node:test'
import { fileURLToPath } from 'node:url'

const root = path.join(path.dirname(fileURLToPath(import.meta.url)), '..')
const { GoBack, goBackCommand } = await import(new URL('../apps/desktop/main/go-back.ts', import.meta.url))

const rig = answers => {
  const did = []
  return { did, does: { swap: async () => { did.push('swap'); const a = answers.shift(); if (a instanceof Error) throw a; return a ?? null },
    say: async (version, why) => { did.push(['say', version, why]) }, wait: async () => { did.push('wait') } } }
}

test('the quit it was asked with swaps the database once', async () => {
  const g = new GoBack(), { did, does } = rig([])
  await g.finish(does)
  assert.deepEqual(did, [], 'an ordinary quit changes nothing')
  g.ask('4.20.0')
  await g.finish(does)
  await g.finish(does)
  assert.deepEqual(did, ['swap'])
})

test('a declined quit forgets it: the next ordinary quit takes nobody back', async () => {
  const g = new GoBack(), { did, does } = rig([])
  g.ask('4.20.0')
  g.forget()
  await g.finish(does)
  assert.deepEqual(did, [])
})

test('it tries again while the database still ends, and says when it could not', async () => {
  const slow = rig(['the database is still running'])
  const g = new GoBack()
  g.ask('4.20.0')
  await g.finish(slow.does)
  assert.deepEqual(slow.did, ['swap', 'wait', 'swap'])
  const no = rig([new Error('gone'), 'no', 'no', 'no', 'an engine is using it'])
  g.ask('not a version!')
  await g.finish(no.does)
  assert.deepEqual(no.did.at(-1), ['say', null, 'an engine is using it'])
})

test('the command names the data folder and hands back what the engine said', async () => {
  let seen
  const run = (binary, args, options, done) => { seen = { binary, args, root: options.env.ORGTREE_DATA }; done(new Error('exit 1'), 'out', 'why not\n') }
  assert.deepEqual(await goBackCommand(run, 'engine', 'D:/data', ['--ready']), { failed: 'why not', told: 'out' })
  assert.deepEqual(seen, { binary: 'engine', args: ['backup', 'go-back', '--ready'], root: 'D:/data' })
})

test('main forgets it on every way a quit can end early, and swaps only after the engine was stopped', () => {
  const main = fs.readFileSync(path.join(root, 'apps/desktop/main/index.ts'), 'utf8').replaceAll('\r\n', '\n')
  const quit = main.slice(main.indexOf("app.on('before-quit', event"), main.indexOf('app.whenReady().then(async'))
  assert.match(quit, /if \(!proceed\) \{ goBack\.forget\(\); return \}/)
  assert.match(quit, /catch\(\(\) => \{ quitPrompting = false; goBack\.forget\(\) \}\)/)
  assert.match(quit, /allowLaunches\(\); quitPrompting = false; goBack\.forget\(\)/)
  assert.ok(quit.indexOf('engine.stopForQuit(') < quit.indexOf('goBack.finish('))
  assert.equal(main.match(/goBack\.finish\(/g).length, 1)
})

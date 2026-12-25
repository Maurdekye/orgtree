// Runs window-priority-native.probe.ts: node tests/window-priority-native.run.mjs <out> <node_modules>. Windows, Session 0.
import { spawnSync } from 'node:child_process'
import { mkdirSync, writeFileSync } from 'node:fs'
import { createRequire } from 'node:module'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
const repo = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..'), out = path.resolve(process.argv[2]), deps = path.resolve(process.argv[3])
mkdirSync(out, { recursive: true })
const esbuild = createRequire(path.join(deps, '../package.json'))('esbuild')
const common = { bundle: true, platform: 'node', format: 'cjs', external: ['electron'], nodePaths: [deps] }
await esbuild.build({ ...common, entryPoints: [path.join(repo, 'tests/window-priority-native.probe.ts')], outfile: path.join(out, 'probe.cjs') })
await esbuild.build({ ...common, entryPoints: [path.join(repo, 'apps/desktop/preload/index.ts')], outfile: path.join(out, 'preload.cjs') })
const env = { ...process.env, PROBE_OUT: out, PROBE_PRELOAD: path.join(out, 'preload.cjs') }; delete env.ELECTRON_RUN_AS_NODE
const r = spawnSync(path.join(deps, 'electron/dist/electron.exe'), [path.join(out, 'probe.cjs')], { env, encoding: 'utf8', timeout: 120_000 })
const line = r.stdout.split('\n').find(l => l.startsWith('{'))
if (!line) { console.log('no result', r.status, r.stdout.slice(-800), r.stderr.slice(-1500)); process.exit(1) }
writeFileSync(path.join(out, 'result.json'), line)
const v = JSON.parse(line)
for (const s of v.steps) console.log(`${s.ok ? 'ok  ' : 'FAIL'} ${s.step}: ${s.got}${s.ok ? '' : `, expected ${s.want}`}`)
console.log(JSON.stringify({ ok: v.ok, reports: v.reports, error: v.error })); process.exit(v.ok ? 0 : 1)

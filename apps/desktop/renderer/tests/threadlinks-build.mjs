// threadlinks-build.mjs — bundles threadlinks.visual.tsx (the real desk, transcript and mention list from ../src)
// into probe.js, probe.css and index.html for threadlinks.capture.cjs.
//
//   node threadlinks-build.mjs <checkout root> <outdir>
//
// <outdir> is below S:/orgtree/build. A checkout without node_modules reads the dependencies in place:
// BATCH_NODE_MODULES=<abs node_modules dir> (esbuild and React resolve from there; nothing is copied or linked).
import { createRequire } from 'node:module'
import { createHash } from 'node:crypto'
import { mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import path from 'node:path'

const [root, outdir] = process.argv.slice(2).map((p) => (p ? path.resolve(p) : p))
const buildRoot = path.resolve('S:/orgtree/build')
if (!root || !outdir) throw new Error('usage: node threadlinks-build.mjs <checkout root> <outdir>')
if (!outdir.startsWith(buildRoot + path.sep)) throw new Error(`refusing to write outside S:/orgtree/build: ${outdir}`)
const deps = process.env.BATCH_NODE_MODULES ? path.resolve(process.env.BATCH_NODE_MODULES) : null
const esbuild = deps ? createRequire(path.join(deps, 'noop.js'))('esbuild') : await import('esbuild')
const fixture = path.join(root, 'apps', 'desktop', 'renderer', 'tests', 'threadlinks.visual.tsx')
rmSync(outdir, { recursive: true, force: true })
mkdirSync(outdir, { recursive: true })
const result = await esbuild.build({
  entryPoints: [fixture],
  outfile: path.join(outdir, 'probe.js'),
  bundle: true,
  platform: 'browser',
  format: 'iife',
  jsx: 'automatic',
  logLevel: 'warning',
  metafile: true,
  // an explicit, empty tsconfig: a typecheck config above the output must not send imports elsewhere
  tsconfigRaw: { compilerOptions: { jsx: 'react-jsx' } },
  ...(deps ? { nodePaths: [deps] } : {}),
  loader: { '.svg': 'dataurl', '.png': 'dataurl', '.woff2': 'dataurl', '.woff': 'dataurl', '.ttf': 'dataurl' },
  define: { 'process.env.NODE_ENV': '"development"', 'import.meta.env': '{}' },
})
const inputs = Object.keys(result.metafile.inputs)
const reacts = new Set(inputs.filter((i) => /node_modules[\\/]react[\\/]/.test(i)).map((i) => i.split(/node_modules[\\/]react[\\/]/)[0]))
if (reacts.size !== 1) throw new Error(`the bundle must hold exactly one React tree, found ${reacts.size}`)
writeFileSync(path.join(outdir, 'index.html'), '<!doctype html><html><head><meta charset="utf-8"><link rel="stylesheet" href="probe.css"></head><body><div id="root"></div><script src="probe.js"></script></body></html>')
const fingerprint = createHash('sha256').update(readFileSync(path.join(outdir, 'probe.js'))).digest('hex')
writeFileSync(path.join(outdir, 'source.json'), JSON.stringify({ root, fixture, inputs: inputs.filter((i) => !i.includes('node_modules')).length, deps, fingerprint }, null, 2))
console.log(`threadlinks bundle -> ${outdir} (sha256 ${fingerprint.slice(0, 12)})`)

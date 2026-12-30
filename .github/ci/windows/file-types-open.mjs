// Part of file-types-check.ps1: waits for the app, opens each file through Windows, and reads the window that appears.
// node file-types-open.mjs <files.json> <debug port> <out dir>    exit 0 = all opened, 1 = one didn't, 3 = the app never came up
import { spawnSync } from 'node:child_process'
import fs from 'node:fs'
import path from 'node:path'

const [spec, port, out] = process.argv.slice(2)
const files = JSON.parse(fs.readFileSync(spec, 'utf8').replace(/^﻿/, ''))
const sleep = ms => new Promise(r => setTimeout(r, ms))
const pages = async () => {
  try { return (await (await fetch(`http://127.0.0.1:${port}/json`, { signal: AbortSignal.timeout(5000) })).json()).filter(t => t.type === 'page' && t.webSocketDebuggerUrl) } catch { return [] }
}
const ask = (page, method, params) => new Promise((resolve, reject) => {
  const ws = new WebSocket(page.webSocketDebuggerUrl)
  const timer = setTimeout(() => { ws.close(); reject(new Error('no answer')) }, 15000)
  ws.onopen = () => ws.send(JSON.stringify({ id: 1, method, params }))
  ws.onerror = () => { clearTimeout(timer); reject(new Error('no connection')) }
  ws.onmessage = e => { const m = JSON.parse(e.data); if (m.id === 1) { clearTimeout(timer); ws.close(); resolve(m.result) } }
})
const read = async (page, expression) => (await ask(page, 'Runtime.evaluate', { expression, returnByValue: true }))?.result?.value
const each = async expression => { const all = []; for (const p of await pages()) all.push(await read(p, expression).catch(() => null)); return all }
const until = async (fn, seconds) => { for (const end = Date.now() + seconds * 1000; Date.now() < end; await sleep(1000)) { const v = await fn(); if (v) return v } return null }
const picture = async name => { let n = 0; for (const p of await pages()) { const shot = await ask(p, 'Page.captureScreenshot', { format: 'png' }).catch(() => null); if (shot?.data) fs.writeFileSync(path.join(out, `${name}-${++n}.png`), Buffer.from(shot.data, 'base64')) } }

// A new Orgtree stands on its Welcome page: that is where somebody who was just invited opens the file.
const up = await until(async () => (await each("!!document.querySelector('.onboarding, .org-remote-add')")).some(Boolean), 240)
if (!up) { console.log('neither the Welcome page nor the Homepage appeared', await each("location.href + ' ' + (document.body?.innerText || '').slice(0, 300)")); await picture('not-up'); process.exit(3) }
let bad = 0
for (const f of files) {
  // ShellExecute, as Explorer does it for a double-click
  const r = spawnSync('pwsh', ['-NoProfile', '-Command', 'Start-Process -FilePath $env:INVITE_FILE'], { env: { ...process.env, INVITE_FILE: f.path }, encoding: 'utf8' })
  const text = await until(async () => (await each("(document.querySelector('.orgtree-invite[aria-label=\"Connect to CI-CHECK\"]')?.innerText || '').replace(/\\s+/g, ' ')")).find(t => t && t.includes(f.org)), 60)
  const ok = r.status === 0 && !!text && text.toLowerCase().includes(f.badge.toLowerCase())
  if (!ok) bad++
  console.log(`${ok ? 'PASS' : 'FAIL'}  ${path.basename(f.path)} opens its window: ${text ? text.slice(0, 200) : `nothing appeared ${r.stderr}`}`)
  await picture(path.extname(f.path).slice(1))
  // Cancel, so that the next file gets its own window
  await each("[...document.querySelectorAll('.orgtree-invite button')].find(b => b.textContent === 'Cancel')?.click()")
  await sleep(1500)
}
process.exit(bad ? 1 : 0)

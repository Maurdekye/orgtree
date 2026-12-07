// The page script of `sketch-visual.mjs ... --wysiwyg`: in the user's chats panel (the rig's guarded offscreen
// window, muted, off the real clipboard), the sketch sheet's text and pin notes are typed WYSIWYG (user 2026-12-07
// mc948e76a6f35 "the text when typing a pin or text element should be the same color size and font as it appears
// on the sketch, and should be rendered in exactly the same position" + m5f96cb9cb7b3 "and remove the background
// color"), and Undo/Redo look disabled with nothing to undo or redo (m801c3ca9d8c3). For a new text, a new pin, an
// existing pin's note and an existing text (Hubchat's sketch in worker's chat), at device scale `args.scale`: the
// page is captured while typing (caret, outline and × hidden) and after Enter; no pixel may differ and the ink the edit
// adds must sit in the same box within 1 CSS px. The captures with caret and outline stay as evidence.
'use strict'
const { nativeImage } = require('electron')

module.exports = async (page, ctx) => {
  const scale = Number(ctx.args?.scale ?? 1)
  const v = { scale, cases: {}, shots: [] }
  await page.resize('1366x768', scale)
  const until = async (what, fn, timeout = 15000) => {
    const end = Date.now() + timeout
    for (;;) { const got = await fn(); if (got) return got; if (Date.now() > end) throw new Error(`timed out waiting for ${what}`); await page.sleep(150) }
  }
  const sheetTitle = () => page.eval(() => document.querySelector('.sk-modal')?.getAttribute('aria-label') ?? null)
  const pageBox = () => page.eval(() => {
    const c = document.querySelector('.sk-top'); if (!c) return null
    const r = c.getBoundingClientRect(); return { x: r.left, y: r.top, w: r.width, h: r.height, cw: c.width, ch: c.height }
  })
  let pg = null
  const toWin = ([x, y]) => [pg.x + x * pg.w / pg.cw, pg.y + y * pg.h / pg.ch]
  const tap = async (pt) => {
    const [x, y] = toWin(pt)
    await page.mouse('mouseMoved', x, y); await page.mouse('mousePressed', x, y); await page.sleep(30); await page.mouse('mouseReleased', x, y); await page.sleep(250)
  }
  const ready = async () => { await until('the page', async () => (await pageBox())?.w > 0); await page.sleep(400); pg = await pageBox() }
  const hist = () => page.eval(() => [...document.querySelectorAll('.sk-history button')].map(b => ({ label: b.getAttribute('aria-label'), disabled: b.disabled, opacity: Number(getComputedStyle(b).opacity) })))
  // the sheet's page out of a viewport screenshot, in device pixels
  const grab = async (name) => {
    const file = await page.screenshot(`wys-${scale}x-${name}`); v.shots.push(file)
    const img = nativeImage.createFromPath(file)
    const crop = img.crop({ x: Math.floor(pg.x * scale), y: Math.floor(pg.y * scale), width: Math.floor(pg.w * scale), height: Math.floor(pg.h * scale) })
    return { size: crop.getSize(), bmp: crop.toBitmap(), full: img.getSize() }
  }
  const diff = (a, b) => {
    let n = 0, x0 = 1e9, y0 = 1e9, x1 = -1, y1 = -1
    const w = a.size.width, h = a.size.height
    if (w !== b.size.width || h !== b.size.height) return { n: -1 }
    for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) {
      const i = (y * w + x) * 4
      if (Math.abs(a.bmp[i] - b.bmp[i]) > 40 || Math.abs(a.bmp[i + 1] - b.bmp[i + 1]) > 40 || Math.abs(a.bmp[i + 2] - b.bmp[i + 2]) > 40) {
        n++; if (x < x0) x0 = x; if (y < y0) y0 = y; if (x > x1) x1 = x; if (y > y1) y1 = y
      }
    }
    return n ? { n, box: [x0, y0, x1, y1] } : { n: 0, box: null }
  }
  // a pin's × (delete) is editing chrome beside the words, not the words: hidden with the caret and outline
  const HIDE = '.sk-inline>.sk-inline-in,.sk-inline-in{caret-color:transparent!important;outline:none!important}.sk-inline-del{visibility:hidden!important}'
  const field = () => page.eval(() => { const e = document.querySelector('.sk-inline-in'); if (!e) return null; const cs = getComputedStyle(e); return { bg: cs.backgroundColor, border: cs.borderTopWidth, shadow: cs.boxShadow, value: e.value } })

  // the second run's profile reopens the chat the first ended in: open worker's chat from the list when it isn't open
  await until("worker's chat", async () => {
    if (await page.eval(() => !!document.querySelector('.dm-msg[data-dm-entry="p3"] img.attach-thumb'))) return true
    await page.eval(() => { const el = [...document.querySelectorAll('button, [role="button"], [role="option"], li, a')].find(e => e.textContent?.trim().startsWith('worker') && e.getBoundingClientRect().width > 0); el?.click() })
    return false
  }, 20000)
  await page.sleep(800)
  const CASES = [
    ['text-new', 'Ship it Monday'], ['pin-new', 'make this bigger'], ['pin-edit', 'use the brand red'], ['text-edit', 'Login card v2'],
  ]
  for (const [name, words] of CASES) {
    const c = { checks: [] }; v.cases[name] = c
    const check = (n, ok, detail) => c.checks.push({ name: n, ok: !!ok, ...(ok ? {} : { detail }) })
    if (name.endsWith('-new')) {
      await page.click('button.cc-attach'); await page.click({ selector: '[role="menuitem"]', text: 'New Sketch' })
    } else {
      await page.rightClick({ selector: '.dm-msg[data-dm-entry="p2"] img.attach-thumb', scroll: true }); await page.sleep(700)
      await page.click({ selector: '[role="menuitem"]', text: 'Edit sketch' })
    }
    await until('the sheet', sheetTitle); await ready()
    const P = (fx, fy) => [pg.cw * fx, pg.ch * fy]
    if (name === 'text-new') {
      const h0 = await hist()
      check('on open Undo and Redo are disabled and look it', h0.length === 2 && h0.every(x => x.disabled && x.opacity <= 0.5), h0)
      await page.click('.sk-tool[aria-label="Text"]'); await page.click('.sk-color[aria-label="Black"]')
    }
    if (name === 'pin-new') { await page.click('.sk-tool[aria-label="Pin"]'); await page.click('.sk-color[aria-label="Red"]') }
    await page.sleep(150)
    const before = await grab(`${name}-0-before`)
    await tap(name === 'text-new' ? P(0.2, 0.3) : name === 'pin-new' ? P(0.25, 0.62) : name === 'pin-edit' ? [820, 640] : [300, 215])
    const f = await until('the field', field)
    check('the field has no background, border or shadow', /rgba\(0, 0, 0, 0\)|transparent/.test(f.bg) && f.border === '0px' && f.shadow === 'none', f)
    await page.eval(() => document.querySelector('.sk-inline-in').select())
    await page.type(words); await page.sleep(200)
    await grab(`${name}-1-typing`) // with caret and outline, for people
    await page.eval((css) => { const s = document.createElement('style'); s.id = 'wys-hide'; s.textContent = css; document.head.append(s) }, HIDE)
    const typing = await grab(`${name}-2-typing-hidden`)
    await page.eval(() => document.getElementById('wys-hide')?.remove())
    await page.press('Enter'); await page.sleep(300)
    check('Enter commits (the field closes)', !(await page.eval(() => !!document.querySelector('.sk-inline-in'))))
    const committed = await grab(`${name}-3-committed`)
    if (name === 'text-new') {
      const h1 = await hist()
      check('after the edit Undo is enabled and plain, Redo still disabled', h1[0]?.disabled === false && h1[0]?.opacity === 1 && h1[1]?.disabled === true && h1[1]?.opacity <= 0.5, h1)
    }
    const d = diff(typing, committed), ti = diff(before, typing), ci = diff(before, committed)
    const tol = Math.ceil(scale)
    check('typing and committed pages are the same picture (no pixel differs; caret and outline hidden)', d.n === 0, d)
    check('the ink the edit adds sits in the same box while typing and once committed, within 1 CSS px', !!ti.box && !!ci.box && ti.box.every((x, i) => Math.abs(x - ci.box[i]) <= tol), { typing: ti.box, committed: ci.box, tol })
    check('the edit drew something', ci.n > 0, ci)
    check('the screenshot is the viewport at this scale', committed.full.width === 1366 * scale, committed.full)
    await page.click('.sk-cancel'); await page.sleep(200)
    if (await sheetTitle()) { await page.click('.sk-cancel'); await page.sleep(200) }
  }
  v.passed = Object.values(v.cases).every(c => c.checks.length > 0 && c.checks.every(x => x.ok))
  return v
}

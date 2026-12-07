// The page script of `sketch-visual.mjs ... --textsize`: in the user's chats panel (the rig's guarded offscreen
// window, muted, off the real clipboard), the sketch sheet's Text size (user 2026-12-07 m8a299d2ba642 "add a font size
// option for text"; Hubchat tools/sketch-textsize-electron.cjs). Real CDP pointer input throughout.
//   new     a text offers Text size (Small, Medium, Large, Extra large; Medium chosen); four texts at the four sizes
//           draw growing in that order.
//   resize  a Medium text "Login card" placed, then the Pen chosen and the text tapped: its field shows Text size with
//           Medium chosen; Large keeps the field open and focused and draws the text larger while typed; Enter commits
//           exactly that picture; one Undo restores the page, Redo the larger text.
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
    const file = await page.screenshot(`ts-${scale}x-${name}`); v.shots.push(file)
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
  const hidden = async (name) => {
    await page.eval((css) => { const s = document.createElement('style'); s.id = 'ts-hide'; s.textContent = css; document.head.append(s) }, HIDE)
    const g = await grab(name); await page.eval(() => document.getElementById('ts-hide')?.remove()); return g
  }
  const pressed = () => page.eval(() => [...document.querySelectorAll('.sk-size')].filter(b => b.getAttribute('aria-pressed') === 'true').map(b => b.getAttribute('aria-label')))
  const fieldOpen = () => page.eval(() => !!document.querySelector('.sk-inline-in'))
  const focused = () => page.eval(() => document.activeElement?.classList.contains('sk-inline-in') ?? false)
  const SIZES = ['Small', 'Medium', 'Large', 'Extra large']
  for (const name of ['new', 'resize']) {
    const c = { checks: [] }; v.cases[name] = c
    const check = (n, ok, detail) => c.checks.push({ name: n, ok: !!ok, ...(ok ? {} : { detail }) })
    await page.click('button.cc-attach'); await page.click({ selector: '[role="menuitem"]', text: 'New Sketch' })
    await until('the sheet', sheetTitle); await ready()
    if (name === 'new') {
      await page.click('.sk-tool[aria-label="Text"]'); await page.click('.sk-color[aria-label="Black"]'); await page.sleep(150)
      const labels = await page.eval(() => [...document.querySelectorAll('.sk-size')].map(b => b.getAttribute('aria-label')))
      check('a text offers Text size: Small, Medium, Large, Extra large', JSON.stringify(labels) === JSON.stringify(SIZES), labels)
      check('Medium is chosen at first', JSON.stringify(await pressed()) === '["Medium"]', await pressed())
      await grab('new-0-options')
      const heights = []
      for (const [i, label] of SIZES.entries()) {
        if (labels.includes(label)) { await page.click(`.sk-size[aria-label="${label}"]`); await page.sleep(150) }
        const before = await grab(`new-${i}-before`)
        await tap([pg.cw * 0.06, pg.ch * (0.14 + i * 0.22)])
        await until('the field', fieldOpen)
        await page.type('Hg'); await page.sleep(150); await page.press('Enter'); await page.sleep(300)
        const d = diff(before, await grab(`new-${i}-after`))
        heights.push(d.box ? d.box[3] - d.box[1] + 1 : 0)
      }
      check('the four texts grow Small < Medium < Large < Extra large', heights.every((h, i) => h > 0 && (i === 0 || h > heights[i - 1])), heights)
      check('Extra large is drawn about 5/1.4 times Small (within 15%)', Math.abs(heights[3] / heights[0] / (5 / 1.4) - 1) < 0.15, heights)
    } else {
      // a Medium text (the size every text had before), then the Pen: Text size shows only because a text is edited
      await page.click('.sk-tool[aria-label="Text"]'); await page.click('.sk-color[aria-label="Black"]'); await page.sleep(150)
      const at = [pg.cw * 0.2, pg.ch * 0.3]
      await tap(at); await until('the field', fieldOpen); await page.type('Login card'); await page.sleep(150); await page.press('Enter'); await page.sleep(300)
      await page.click('.sk-tool[aria-label="Pen"]'); await page.sleep(150)
      check('with the Pen chosen there is no Text size', !(await page.eval(() => !!document.querySelector('.sk-size'))))
      const orig = await grab('resize-0-orig')
      await tap([at[0] + pg.cw * 0.03, at[1]])
      check('tapping the text opens its field', await until('the field', fieldOpen, 4000).catch(() => false))
      check('a text being edited offers Text size, its own size chosen (Medium)', JSON.stringify(await pressed()) === '["Medium"]', await pressed())
      if (await page.eval(() => !!document.querySelector('.sk-size[aria-label="Large"]'))) { await page.click('.sk-size[aria-label="Large"]'); await page.sleep(250) }
      check('choosing Large keeps the field open and focused', (await fieldOpen()) && (await focused()))
      const typing = await hidden('resize-1-typing-hidden')
      const grew = diff(orig, typing)
      check('while it is typed the text is drawn larger', grew.n > 0, grew)
      await page.press('Enter'); await page.sleep(300)
      check('Enter commits (the field closes)', !(await fieldOpen()))
      const committed = await grab('resize-2-committed')
      check('the committed page is the picture that was typed', diff(typing, committed).n === 0, diff(typing, committed))
      await page.click('.sk-history button[aria-label="Undo"]'); await page.sleep(300)
      const undone = diff(orig, await grab('resize-3-undo'))
      check('one Undo restores the page as it was', undone.n === 0, undone)
      if (await page.eval(() => !document.querySelector('.sk-history button[aria-label="Redo"]').disabled)) { await page.click('.sk-history button[aria-label="Redo"]'); await page.sleep(300) }
      const redone = diff(committed, await grab('resize-4-redo'))
      check('Redo puts the larger text back', redone.n === 0, redone)
    }
    await page.click('.sk-cancel'); await page.sleep(200)
    if (await sheetTitle()) { await page.click('.sk-cancel'); await page.sleep(200) }
  }
  v.passed = Object.values(v.cases).every(c => c.checks.length > 0 && c.checks.every(x => x.ok))
  return v
}

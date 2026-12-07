// The page script of sketch-visual.mjs: walks sketches in the user's chats panel (docs/sketches.md) in the rig's
// guarded offscreen window and returns what it measured. Clicks, drags, keys and text are CDP input to this window
// only; the "engine" is the driver's fake one, its pictures synthetic.
'use strict'

module.exports = async (page) => {
  const v = { shots: [] }
  const shot = async (name) => { await page.screenshot(name); v.shots.push(name) }
  const until = async (what, fn, timeout = 15000) => {
    const end = Date.now() + timeout
    for (;;) {
      const got = await fn()
      if (got) return got
      if (Date.now() > end) throw new Error(`timed out waiting for ${what}`)
      await page.sleep(150)
    }
  }
  const labels = () => page.eval(() => [...document.querySelectorAll('[role="menuitem"]')].map(b => (b.textContent || '').trim()))
  const sheetTitle = () => page.eval(() => document.querySelector('.sk-modal')?.getAttribute('aria-label') ?? null)
  const composerText = () => page.eval(() => document.querySelector('textarea[data-stall-id="mail-reply"]')?.value ?? null)
  const pageBox = () => page.eval(() => {
    const c = document.querySelector('.sk-top'); if (!c) return null
    const r = c.getBoundingClientRect(); return { x: r.left, y: r.top, w: r.width, h: r.height, cw: c.width, ch: c.height }
  })
  let pg = null
  const toWin = ([x, y]) => [pg.x + x * pg.w / pg.cw, pg.y + y * pg.h / pg.ch]
  const drag = async (pts) => {
    pg = await pageBox()
    const [x0, y0] = toWin(pts[0])
    await page.mouse('mouseMoved', x0, y0); await page.mouse('mousePressed', x0, y0); await page.sleep(30)
    for (const q of pts.slice(1)) { const [x, y] = toWin(q); await page.mouse('mouseMoved', x, y); await page.sleep(16) }
    const [x1, y1] = toWin(pts[pts.length - 1])
    await page.mouse('mouseReleased', x1, y1); await page.sleep(200)
  }
  const line = (a, b, n = 8) => Array.from({ length: n + 1 }, (_, i) => [a[0] + (b[0] - a[0]) * i / n, a[1] + (b[1] - a[1]) * i / n])
  const tap = (pt) => drag([pt])
  const tool = (name) => page.click(`.sk-tool[aria-label="${name}"]`)
  const color = (name) => page.click(`.sk-color[aria-label="${name}"]`)
  const options = () => page.eval(() => { const r = [...document.querySelectorAll('.sk-right button')].map(b => b.getAttribute('aria-label')); return { colour: r.includes('Red'), width: r.includes('Thick') } })
  const ready = async () => { await until('the page', async () => (await pageBox())?.w > 0); await page.sleep(400); pg = await pageBox() }
  const label = async (pt, text) => { await tap(pt); await until('the note field', () => page.eval(() => !!document.querySelector('.sk-inline-in'))); await page.type(text); await page.press('Enter'); await page.sleep(200) }
  // the committed page's colour at a page point (the lower canvas)
  const pixel = ([x, y]) => page.eval((x, y) => { const c = document.querySelector('.sk-sheet canvas'); const d = c.getContext('2d').getImageData(Math.round(x), Math.round(y), 1, 1).data; return [d[0], d[1], d[2]] }, x, y)
  const isRed = (p) => p[0] > 180 && p[1] < 110 && p[2] < 110, isWhite = (p) => p[0] > 235 && p[1] > 235 && p[2] > 235
  const attach = async () => { await page.click('.sk-attach'); await until('the sheet to close', () => page.eval(() => !document.querySelector('.sk-modal'))); await page.sleep(400) }
  const picMenu = async (id) => {
    await page.rightClick({ selector: `.dm-msg[data-dm-entry="${id}"] img.attach-thumb`, scroll: true })
    await page.sleep(700) // the head is read and the menu corrected
    return labels()
  }
  // every caption item with text (the size label) keeps its words on one line: count its text's line boxes
  const captionWraps = () => page.eval(() => [...document.querySelectorAll('.attach-thumbwrap')].filter(t => t.querySelector('.chip-x'))
    .flatMap(t => { const cap = t.querySelector('.attach-thumbcap'); const name = cap.querySelector('.atc-name')
      return [...cap.children].filter(c => c !== name && c.textContent.trim()).map(c => { const r = document.createRange(); r.selectNodeContents(c)
        const tops = new Set([...r.getClientRects()].map(x => Math.round(x.top))); return { c, lines: tops.size } })
        .filter(x => x.lines > 1).map(x => `${name.textContent}: ${x.c.className || x.c.tagName} "${x.c.textContent}" on ${x.lines} lines`) }))
  const composerThumbs = () => page.eval(() => [...document.querySelectorAll('.attach-thumbwrap')].filter(t => t.querySelector('.chip-x'))
    .map(t => ({ name: t.querySelector('.atc-name')?.textContent ?? '', pencil: t.querySelector('.att-edit')?.getAttribute('aria-label') ?? null })))

  await until('worker\'s chat', () => page.eval(() => !!document.querySelector('.dm-msg[data-dm-entry="p3"] img.attach-thumb')))
  await page.sleep(800)

  // ---- 1. a picture's menu: never both; crafted PNGs are pictures and crash nothing
  v.menus = {}
  for (const [key, id, idx] of [['photo', 'p1', 0], ['sketch', 'p2', 0]]) { void idx; v.menus[key] = await picMenu(id); if (key === 'sketch') await shot('01-sketch-menu'); await page.press('Escape'); await page.sleep(200) }
  for (const [key, n] of [['bomb', 0], ['longKey', 1]]) {
    await page.rightClick({ selector: `.dm-msg[data-dm-entry="p3"] img.attach-thumb`, index: n, scroll: true })
    await page.sleep(700)
    v.menus[key] = await labels()
    if (key === 'bomb') await shot('02-crafted-menu')
    await page.press('Escape'); await page.sleep(200)
  }
  v.menus.crashed = !(await page.eval(() => !!document.querySelector('textarea[data-stall-id="mail-reply"]')))
  // the viewer's bar says the same (Hubchat's viewer caption)
  v.viewer = {}
  for (const [key, id] of [['photo', 'p1'], ['sketch', 'p2']]) {
    await page.click({ selector: `.dm-msg[data-dm-entry="${id}"] img.attach-thumb`, scroll: true })
    await until('the viewer', () => page.eval(() => !!document.querySelector('.lb-overlay .lb-act')))
    await page.sleep(600)
    v.viewer[key] = await page.eval(() => document.querySelector('.lb-overlay .lb-act')?.textContent ?? null)
    if (key === 'sketch') await shot('02b-viewer-edit-sketch')
    await page.press('Escape'); await page.sleep(250)
  }

  // ---- 2. the paperclip folds out; a blank sketch: a box, two pins, a drag, a delete, Attach
  await page.click('button.cc-attach')
  v.clip = await labels()
  await shot('03-clip-foldout')
  await page.click({ selector: '[role="menuitem"]', text: 'New Sketch' })
  await until('the sheet', sheetTitle)
  v.blank = { title: await sheetTitle(), options: {} }
  await ready()
  const P = (fx, fy) => [pg.cw * fx, pg.ch * fy]
  await tool('Box'); await color('Green'); v.blank.options.box = await options()
  await drag(line(P(0.16, 0.22), P(0.72, 0.65)))
  await tool('Pin'); await color('Red'); v.blank.options.pin = await options()
  await label(P(0.26, 0.3), 'make this bigger')
  await label(P(0.5, 0.5), 'wrong colour')
  const r = 5 * 2.2 * Math.max(pg.cw, pg.ch) / 500, disc = ([x, y]) => [x - 0.55 * r, y]
  const before = await pixel(disc(P(0.5, 0.5)))
  await drag(line(P(0.5, 0.5), P(0.62, 0.8), 10))
  const left = await pixel(disc(P(0.5, 0.5))), landed = await pixel(disc(P(0.62, 0.8)))
  v.blank.pinPixels = { before, left, landed }
  v.blank.pinMoved = isRed(before) && isWhite(left) && isRed(landed)
  await shot('04-blank-pins')
  await tap(P(0.26, 0.3)); await until('the delete', () => page.eval(() => !!document.querySelector('.sk-inline-del')))
  await shot('05-pin-delete')
  await page.click('.sk-inline-del'); await page.sleep(250)
  v.blank.pinDeleted = isWhite(await pixel(disc(P(0.26, 0.3))))
  await tool('Pan and crop'); v.blank.options.crop = await options()
  await attach()
  await until('the upload', async () => (await composerThumbs()).length === 1)
  v.blank.text = await composerText()
  const thumbs = await composerThumbs()
  v.blank.thumbs = thumbs.length; v.blank.pencil = thumbs[0]?.pencil ?? null
  await shot('06-attached')
  v.wraps = [...(v.wraps ?? []), ...(await captionWraps()).map(w => 'attached ' + w)]

  // ---- 3. the pencil reopens it (Edit sketch, its pins); Cancel keeps it
  await page.click('.attach-thumbwrap .att-edit')
  await until('the sheet', sheetTitle); await ready()
  v.reopen = { title: await sheetTitle(), pins: await page.eval(() => 0) }
  // its one pin: tap it, its field shows note 1
  await tap(P(0.62, 0.8)); await until('the note field', () => page.eval(() => !!document.querySelector('.sk-inline-in')))
  v.reopen.pins = await page.eval(() => (document.querySelector('.sk-inline-in')?.value === 'wrong colour' ? 1 : 0))
  await shot('07-reopened')
  await page.press('Escape'); await page.sleep(150)
  await page.click('.sk-cancel'); await page.sleep(200)
  if (await sheetTitle()) { await page.click('.sk-cancel'); await page.sleep(200) }

  // ---- 4. Pan/Crop on a blank page: the east handle shrinks it, Undo puts it back; discarded
  await page.click('button.cc-attach'); await page.click({ selector: '[role="menuitem"]', text: 'New Sketch' })
  await until('the sheet', sheetTitle); await ready()
  await tool('Pan and crop')
  v.crop = { before: (await pageBox()).cw }
  const h = await page.locate('.sk-handle.h-e')
  await page.mouse('mouseMoved', h.x, h.y); await page.mouse('mousePressed', h.x, h.y)
  for (let i = 1; i <= 8; i++) { await page.mouse('mouseMoved', h.x - i * 22, h.y); await page.sleep(16) }
  await page.mouse('mouseReleased', h.x - 176, h.y); await page.sleep(250)
  v.crop.after = (await pageBox()).cw
  await shot('08-crop')
  await page.click('[aria-label="Undo"]'); await page.sleep(250)
  v.crop.undone = (await pageBox()).cw
  await page.click('.sk-cancel'); await page.sleep(200)
  if (await sheetTitle()) { await page.click('.sk-cancel'); await page.sleep(200) }

  // ---- 4b. Edit sketch on Hubchat's sketch comes back as its steps (user 2026-12-07 mc8d6a4c101d3): Undo takes its
  // three shapes away one at a time, then is disabled; Redo is enabled. Cancelled.
  await picMenu('p2'); await page.click({ selector: '[role="menuitem"]', text: 'Edit sketch' })
  await until('the sheet', sheetTitle); await ready()
  const undoOn = () => page.eval(() => { const b = document.querySelector('.sk-history button[aria-label="Undo"]'); return b ? !b.disabled : null })
  const redoOn = () => page.eval(() => { const b = document.querySelector('.sk-history button[aria-label="Redo"]'); return b ? !b.disabled : null })
  v.undoSteps = { atOpen: await undoOn(), redoAtOpen: await redoOn(), presses: 0 }
  while ((await undoOn()) && v.undoSteps.presses < 20) { await page.click('[aria-label="Undo"]'); await page.sleep(150); v.undoSteps.presses++ }
  v.undoSteps.boxGone = isWhite(await pixel([260, 520])); v.undoSteps.redoAfter = await redoOn()
  await shot('08b-undone')
  await page.click('.sk-cancel'); await page.sleep(200)
  if (await sheetTitle()) { await page.click('.sk-cancel'); await page.sleep(200) }

  // ---- 5. Edit sketch on Hubchat's sketch: change pin 2's note; the text stays as it is, as a reply
  const textBefore = await composerText()
  await picMenu('p2'); await page.click({ selector: '[role="menuitem"]', text: 'Edit sketch' })
  await until('the sheet', sheetTitle); await ready()
  v.editReceived = { title: await sheetTitle(), before: textBefore }
  await tap([820, 640]); await until('the note field', () => page.eval(() => !!document.querySelector('.sk-inline-in')))
  await page.eval(() => document.querySelector('.sk-inline-in').select())
  await page.type('use the brand red')
  await shot('09-edit-received')
  await page.press('Enter'); await page.sleep(200)
  await attach()
  await until('the second upload', async () => (await composerThumbs()).length === 2)
  v.editReceived.text = await composerText()
  v.editReceived.replying = await page.eval(() => !!document.querySelector('.dm-msg[data-dm-entry="p2"].replying'))

  // ---- 6. Sketch on it on the photo: the picture under the page, a box, Attach
  await picMenu('p1'); await page.click({ selector: '[role="menuitem"]', text: 'Sketch on it' })
  await until('the sheet', sheetTitle); await ready()
  v.onPhoto = { title: await sheetTitle(), pageWidth: (await pageBox()).cw }
  await tool('Box'); await color('Yellow'); await drag(line(P(0.36, 0.28), P(0.64, 0.74)))
  await shot('10-on-photo')
  await attach()
  await until('the third upload', async () => (await composerThumbs()).length === 3)
  v.onPhoto.replying = await page.eval(() => !!document.querySelector('.dm-msg[data-dm-entry="p1"].replying'))
  await shot('11-three-attached')
  v.wraps = [...(v.wraps ?? []), ...(await captionWraps()).map(w => 'three ' + w)]

  // ---- 7. the light theme: the sheet over the panel
  await page.eval(() => window.__dm.theme('light')); await page.sleep(400)
  await page.click('button.cc-attach'); await page.click({ selector: '[role="menuitem"]', text: 'New Sketch' })
  await until('the sheet', sheetTitle); await ready()
  await tool('Pin'); await label(P(0.4, 0.4), 'light theme note')
  await shot('12-light-sheet')
  v.light = true
  await page.click('.sk-cancel'); await page.sleep(200)
  if (await sheetTitle()) { await page.click('.sk-cancel'); await page.sleep(200) }
  await page.eval(() => window.__dm.theme('charcoal')); await page.sleep(300)

  // ---- 8. send: the agent gets the PNGs and the pin lines
  await page.click('textarea[data-stall-id="mail-reply"]')
  await page.type('three sketches') // the box holds no pin lines now: words to send with them
  await page.press('Enter')
  v.sent = await until('the send', async () => {
    const calls = await page.api('GET', '/__calls')
    return calls.some(c => /\/nodes\/worker\/message$/.test(c.path))
  }, 10000).catch(() => false)
  await shot('13-sent')
  // ---- 9. what was sent offers Edit sketch on each sketch (user 2026-12-07 m36513e69b6cd): the blank one, the edited
  // one and the one drawn over the photo (it carries the photo)
  v.sentMenus = []
  const sentThumbs = await until('the sent pictures', () => page.eval(() => {
    const n = document.querySelectorAll('.dm-msg[data-dm-entry^="sent-"] img.attach-thumb').length
    return n >= 3 ? n : 0
  }), 10000).catch(() => 0)
  const sentId = await page.eval(() => document.querySelector('.dm-msg[data-dm-entry^="sent-"]')?.getAttribute('data-dm-entry') ?? null)
  for (let n = 0; n < sentThumbs; n++) {
    await page.rightClick({ selector: `.dm-msg[data-dm-entry="${sentId}"] img.attach-thumb`, index: n, scroll: true })
    await page.sleep(900)
    v.sentMenus.push(await labels())
    await page.press('Escape'); await page.sleep(200)
  }
  await shot('14-sent-menu')
  return v
}

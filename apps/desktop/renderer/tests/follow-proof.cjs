// The page script of follow-proof.mjs: walks one follow-bottom feed after the other on follow-proof-probe.tsx and
// returns what each did. The reader's scrolling is the browser's own: a wheel and a finger sent through the
// debugger protocol (CDP Input.dispatchMouseEvent / dispatchTouchEvent) to this window only. The only scripted
// moves are the ones a check is about: a move "nobody asked for" is a scrollTop written by the page.
'use strict'

const SURFACES = {
  helper: { what: 'helper', sel: '.helper-transcript', pill: '.jumpbottom', item: '.helper-transcript-message', news: 'poll' },
  files: { what: 'files', sel: '.agent-files-scroll', pill: '.jumpbottom', item: 'li[data-delivery-id]', news: 'bump' },
  chats: { what: 'chats', sel: '.dm-timeline', pill: '.dm-jump', item: '.dm-msg', news: 'bump', open: '.dm-row[data-dm-chat="worker"]', pins: true },
  popout: { what: 'chats', sel: '.dm-timeline', pill: '.dm-jump', item: '.dm-msg', news: 'bump', open: '.dm-row[data-dm-chat="worker"]', moves: true },
  desk: { what: 'desk', sel: '.msgs-wrap .msgs', pill: '.msgs-wrap > .jumpbottom', item: '[data-transcript-row]', news: 'desk' },
}

module.exports = async (page, ctx) => {
  const { scale, surfaces } = ctx.args
  const out = { scale, checks: [], facts: {} }
  const tails = []
  const control = (route) => fetch(new URL(route, ctx.base)).then(r => r.json())
  const until = async (what, fn, timeout = 8000) => {
    const end = Date.now() + timeout
    for (;;) {
      const got = await fn()
      if (got) return got
      if (Date.now() > end) return null
      await page.sleep(100)
    }
  }
  /** what the walker reads of the page, in the page: `frame` = the other window's document (a pop-out) */
  const install = () => page.eval(() => {
    const D = (frame) => frame ? document.getElementById('other').contentDocument : document
    const shift = (frame) => {
      if (!frame) return { x: 0, y: 0 }
      const f = document.getElementById('other'), r = f.getBoundingClientRect()
      return { x: r.left + f.clientLeft, y: r.top + f.clientTop }
    }
    const rows = (sel, item, frame) => { const el = D(frame).querySelector(sel); return el ? [...el.querySelectorAll(item)].filter(r => r.getBoundingClientRect().height > 0) : [] }
    const label = (row) => (row.textContent || '').replace(/\s+/g, ' ').trim().slice(0, 48)
    window.__w = {
      geo(sel, frame) {
        const el = D(frame).querySelector(sel)
        if (!el) return null
        const r = el.getBoundingClientRect(), s = shift(frame)
        return { top: el.scrollTop, max: el.scrollHeight - el.clientHeight, gap: el.scrollHeight - el.clientHeight - el.scrollTop, client: el.clientHeight, box: [r.top, r.height],
          inner: el.firstElementChild ? el.firstElementChild.getBoundingClientRect().height : null,
          height: el.scrollHeight, x: Math.round(s.x + r.left + r.width / 2), y: Math.round(s.y + r.top + r.height / 2), left: Math.round(s.x + r.left + 40),
          bottom: Math.round(s.y + r.bottom), right: Math.round(s.x + r.right), bar: el.offsetWidth - el.clientWidth, mode: el.dataset.follow || null }
      },
      last(sel, item, frame) { const all = rows(sel, item, frame); return all.length ? label(all[all.length - 1]) + '#' + all.length : '' },
      pill(pill, frame) { const b = D(frame).querySelector(pill); if (!b) return null; const r = b.getBoundingClientRect(), s = shift(frame); return r.width > 0 && r.height > 0 ? { x: s.x + r.left + r.width / 2, y: s.y + r.top + r.height / 2 } : null },
      /** the first item whose bottom is under the feed's top edge, and how far its top is under that edge */
      anchor(sel, item, frame) {
        const el = D(frame).querySelector(sel); if (!el) return null
        const top = el.getBoundingClientRect().top
        for (const row of rows(sel, item, frame)) { const r = row.getBoundingClientRect(); if (r.bottom > top + 1) return { text: label(row), off: r.top - top } }
        return null
      },
      offsetOf(sel, item, text, frame) {
        const el = D(frame).querySelector(sel); if (!el) return null
        const top = el.getBoundingClientRect().top
        const row = rows(sel, item, frame).find(r => label(r) === text)
        return row ? row.getBoundingClientRect().top - top : null
      },
      grow(sel, item, which, px, frame) {
        const all = rows(sel, item, frame), row = which === 'first' ? all[0] : all[all.length - 1]
        if (!row) return false
        row.style[which === 'first' ? 'paddingTop' : 'paddingBottom'] = px + 'px'
        return true
      },
      move(sel, by, frame) { const el = D(frame).querySelector(sel); if (by === 'end') el.scrollTop = el.scrollHeight; else el.scrollTop = el.scrollTop + by; return el.scrollTop },
      inOther(sel) { const d = document.getElementById('other').contentDocument; return !!(d && d.querySelector(sel)) },
      /** the middle of a control, in the page's coordinates */
      spot(sel, frame) { const b = D(frame).querySelector(sel); if (!b) return null; const r = b.getBoundingClientRect(), s = shift(frame); return r.width > 0 && r.height > 0 ? { x: s.x + r.left + r.width / 2, y: s.y + r.top + r.height / 2 } : null },
    }
  })

  const checker = (name) => (id, title, ok, detail, withLog = false) => {
    const row = { surface: name, name: id, title, ok: !!ok, detail }
    out.checks.push(row); page.log(`${name} ${id} ${ok ? 'ok' : 'FAILED'} ${JSON.stringify(detail)}`)
    // what the feed itself saw and decided on the way to a failure (empty where the source keeps no such log)
    if (!ok || withLog) tails.push(page.eval(() => window.__proof.log().slice(-70)).then(log => { row.log = log }, () => {}))
  }
  const touch = (type, x, y) => page.cdp('Input.dispatchTouchEvent', { type, touchPoints: type === 'touchEnd' ? [] : [{ x, y, id: 1 }] })
  /** a finger down at (x, y), moved dy px (down the screen = toward older items) in steps, rested, lifted */
  const drag = async (x, y, dy, step) => {
    await touch('touchStart', x, y)
    const n = Math.ceil(Math.abs(dy) / step)
    for (let i = 1; i <= n; i++) { await page.sleep(16); await touch('touchMove', x, y + Math.sign(dy) * Math.min(Math.abs(dy), i * step)) }
    await page.sleep(180)   // the finger rests: no fling follows
    await touch('touchEnd', x, y); await page.sleep(350)
  }
  const near = (a, b, by) => Math.abs(a - b) <= by

  const walk = async (name) => {
    const S = SURFACES[name]
    let frame = false
    const check = checker(name)
    const geo = () => page.eval((sel, f) => window.__w.geo(sel, f), S.sel, frame)
    const last = () => page.eval((sel, item, f) => window.__w.last(sel, item, f), S.sel, S.item, frame)
    const pill = () => page.eval((p, f) => window.__w.pill(p, f), S.pill, frame)
    const anchor = () => page.eval((sel, item, f) => window.__w.anchor(sel, item, f), S.sel, S.item, frame)
    const offsetOf = (text) => page.eval((sel, item, t, f) => window.__w.offsetOf(sel, item, t, f), S.sel, S.item, text, frame)
    const grow = (which, px) => page.eval((sel, item, w, p, f) => window.__w.grow(sel, item, w, p, f), S.sel, S.item, which, px, frame)
    const move = (by) => page.eval((sel, b, f) => window.__w.move(sel, b, f), S.sel, by, frame)
    /** the feed has stopped moving and growing */
    const settle = async (max = 4000) => {
      let prev = await geo()
      const end = Date.now() + max
      while (Date.now() < end) {
        await page.sleep(160)
        const cur = await geo()
        if (cur && prev && Math.abs(cur.top - prev.top) < 0.01 && cur.height === prev.height) return cur
        prev = cur
      }
      return prev
    }
    /** the engine has news: n new items at the end; the app is told the way the app is told */
    const arrive = async (n = 1) => {
      const before = await last()
      await control(`/control/arrive?what=${S.what}&n=${n}`)
      if (S.news === 'bump') await page.eval(() => window.__proof.bump())
      if (S.news === 'desk') await page.eval(() => window.__proof.refreshDesk())
      const seen = await until('an arrival', async () => (await last()) !== before, 7000)
      await page.sleep(350)
      return !!seen
    }
    const wheel = async (dy) => { const g = await geo(); await page.cdp('Input.dispatchMouseEvent', { type: 'mouseWheel', x: g.x, y: g.y, deltaX: 0, deltaY: dy }); await page.sleep(450) }
    /** back to the newest item by the reader's own doing: the jump control where there is one, else the wheel */
    const toEnd = async () => {
      const p = await pill()
      if (p) { await page.click({ x: p.x, y: p.y }); await page.sleep(300) }
      for (let i = 0; i < 16 && (await geo()).gap > 1; i++) await wheel(240)
      // at the end already, but as a reader (put there by a layout change, not by their own move): a push on the
      // wheel at the end is their return
      if ((await geo()).mode === 'reading') await wheel(240)
      return settle(1500)
    }

    await control('/control/reset')
    await page.goto('/?surface=' + name)
    await page.sleep(400)
    await install()
    if (S.open) { await page.waitFor(S.open, { timeout: 30000 }); await page.click(S.open) }
    await page.waitFor(S.sel, { timeout: 30000 })
    await page.sleep(600)
    let g = await settle()
    out.facts[name] = { dpr: await page.eval(() => window.devicePixelRatio), client: g && g.client, max: g && g.max, marked: g && g.mode, box: g && g.box, inner: g && g.inner }
    if (!g || !(g.max > 80)) { check('fixture', 'the feed is mounted and has more than its view holds', false, g); return }

    check('opens-at-newest', 'the feed opens at its newest item', g.gap <= 1.5, { gap: g.gap })
    out.facts[name].rest = Math.round((g.top - g.max) * 1000) / 1000

    if (S.moves) {
      // A READER'S PLACE MOVES WITH THE SURFACE: the reader scrolls up, the chats panel is opened in another window
      // (the app's own pop-out code; the other window is the page's iframe), and everything after happens there.
      await wheel(-100)
      const a0 = await anchor(), g0 = await geo()
      const there = () => page.eval((sel) => window.__w.inOther(sel), S.sel)
      const arrival = () => page.eval(() => { const err = document.querySelector('.popout-error'); return { error: err ? err.textContent : null, errors: (window.__proof.errors || []).slice(-6), seen: (window.__arrival || []).slice(0, 60) } })
      // The pop-out may be refused by the app itself: its style code returns a surface whose cloned style sheet
      // reports an error ("Window styling failed", popout.tsx failure route 3; measured here in 2 of about 35
      // runs, with the reader's place kept at home each time; three times in a row in one run of the integrator's).
      // That is the pop-out's matter, not a feed's: the button is pressed again once the other window has been
      // quiet for a while, at most six times, and each refusal is recorded.
      let moved = false
      const refused = []
      for (let attempt = 1; attempt <= 6 && !moved; attempt++) {
        const button = await page.waitFor('button[aria-label="Open in new window"]', { timeout: 10000 })
        // what the other window's document goes through while the surface arrives (its style sheets, the feed's
        // box): kept with a check that fails
        await page.eval((sel) => {
          const t0 = performance.now(), seen = window.__arrival = []
          const iv = setInterval(() => {
            const d = document.getElementById('other').contentDocument, el = d && d.querySelector(sel)
            const links = d ? [...d.querySelectorAll('link[rel="stylesheet"]')] : []
            const row = [links.length, links.filter(l => l.sheet).length, d ? d.querySelectorAll('style').length : -1, el ? Math.round(el.scrollTop) : -1, el ? el.scrollHeight - el.clientHeight : -1, el ? el.dataset.follow || '' : '', document.querySelector('.popout-error') ? 1 : 0]
            const last = seen[seen.length - 1]
            if (!last || last.slice(1).join() !== row.join()) seen.push([Math.round(performance.now() - t0), ...row])
            if (performance.now() - t0 > 4000) clearInterval(iv)
          }, 6)
        }, S.sel)
        await page.click(button)
        // in the other window, and still there a moment later
        moved = !!(await until('the panel in the other window', there, 6000))
        if (moved) { await page.sleep(900); moved = !!(await there()) }
        if (!moved) { const why = (await arrival()).error; refused.push(why || 'no notice'); if (!why) break; await page.sleep(1800) }
      }
      out.facts[name].popout = { refused }
      const diag = moved ? null : await page.eval(() => { const d = document.getElementById('other').contentDocument; return { toasts: window.__proof.toasts.slice(-4), otherBody: d && d.body ? d.body.children.length : -1, otherHtml: d && d.body ? d.body.innerHTML.slice(0, 300) : '', title: d && d.title, here: !!document.querySelector('.dm-timeline'), buttons: [...document.querySelectorAll('button[aria-label]')].map(b => b.getAttribute('aria-label')).slice(0, 12) } })
      check('popout-moves', 'the real pop-out moves the chats panel into the other window\'s document', moved, { moved, refused, diag, arrival: moved ? null : await arrival() })
      if (!moved) { await page.screenshot(`${name}-not-moved`); return }
      frame = true
      await page.sleep(600)   // the other window's style sheets, and the placements they bring
      await settle()
      const off = a0 ? await offsetOf(a0.text) : null, g1 = await geo()
      const kept = a0 !== null && off !== null && near(off, a0.off, 2)
      check('popout-keeps-reader', 'the reader is on the same message, as far under the top edge, in the other window', kept, { before: a0, after: off, gapBefore: g0.gap, gapAfter: g1.gap, mode: g1.mode, arrival: await arrival() }, true)
      await page.screenshot(`${name}-moved`)
    }

    // ------------------------------------------------------------------------------------------ following
    g = await toEnd()
    let seen = await arrive(1); g = await geo()
    check('arrival-followed', 'an arrival is followed', seen && g.gap <= 1.5, { seen, gap: g.gap })
    await grow('last', 90); await page.sleep(500); g = await geo()
    check('late-growth', 'a row that grows after its commit (a picture, late text) is followed', g.gap <= 1.5, { gap: g.gap })
    await arrive(1); await toEnd()

    // --------------------------------------------------------------------------------- a real wheel up
    const w0 = await geo()
    await wheel(-100)
    const w1 = await geo(), wa = await anchor()
    check('wheel-up-moves', 'one real wheel notch up moves the view', w1.top < w0.top - 20, { from: w0.top, to: w1.top })
    await arrive(2); await page.sleep(1600); await arrive(1)
    // (the row on screen, not scrollTop: a feed that draws a window of its items may drop rows above the reader,
    // and the position changes with nothing moving on screen)
    const w2 = await geo(), wOff = wa ? await offsetOf(wa.text) : null
    check('wheel-up-stays', 'and the row the reader is on stays where it was through three arrivals', wa !== null && wOff !== null && near(wOff, wa.off, 1.5), { row: wa, after: wOff, top: [w1.top, w2.top] })
    check('pill-shows', 'the jump control shows for a reader with new items below', !!(await pill()), { mode: w2.mode, gap: w2.gap })
    const a = await anchor()
    await grow('first', 70); await page.sleep(500)
    const aOff = a ? await offsetOf(a.text) : null
    check('row-stays', 'the reader\'s row stays where it was when a row above it grows', a !== null && aOff !== null && near(aOff, a.off, 1.5), { before: a, after: aOff })
    for (let i = 0; i < 16 && (await geo()).gap > 1; i++) await wheel(240)
    g = await settle(1500)
    check('wheel-back-returns', 'the real wheel back down reaches the end', g.gap <= 1.5, { gap: g.gap })
    seen = await arrive(1); g = await geo()
    check('returned-follows', 'and the next arrival is followed again', seen && g.gap <= 1.5, { seen, gap: g.gap })
    check('pill-hides-after-return', 'the jump control is gone after the return', !(await pill()), { mode: g.mode })

    // ------------------------------------------------------------- a move up that no input announced
    await toEnd()
    await move(-3); await page.sleep(250)
    const n1 = await geo(), na = await anchor()
    await arrive(1)
    const n2 = await geo(), nOff = na ? await offsetOf(na.text) : null
    check('no-input-stays', 'a 3 px move up that no input announced (find in page, a selection drag) is not pulled back by the next arrival',
      na !== null && nOff !== null && near(nOff, na.off, 1.5) && n2.gap > 1.5, { row: na, after: nOff, top: [n1.top, n2.top], gap: n2.gap })
    await toEnd()

    // ------------------------------------------------------- the end reached by position, not by the reader
    await wheel(-100)
    await move('end'); await page.sleep(350)
    const e1 = await geo(), ea = await anchor()
    check('pill-hides-at-end', 'at the very end with nothing new the jump control hides (and where there was none, none shows)', e1.gap <= 1.5 && !(await pill()), { gap: e1.gap, mode: e1.mode })
    await arrive(1)
    const e2 = await geo(), eOff = ea ? await offsetOf(ea.text) : null
    check('position-is-not-return', 'a view put at the end by something other than the reader does not follow again: the arrival leaves its row where it was, with the control showing',
      ea !== null && eOff !== null && near(eOff, ea.off, 1.5) && e2.gap > 1.5 && !!(await pill()), { row: ea, after: eOff, top: [e1.top, e2.top], gap: e2.gap, mode: e2.mode })
    await toEnd()

    // ------------------------------------------------------------------------------------- a real finger
    const f0 = await geo()
    await drag(f0.x, f0.y, 40, 4)
    const f1 = await geo(), fa = await anchor()
    check('finger-drag-moves', 'a real finger\'s drag of 40 px toward older items moves the view', f1.top < f0.top - 5, { from: f0.top, to: f1.top })
    await arrive(2); await page.sleep(1600); await arrive(1)
    const f2 = await geo(), fOff = fa ? await offsetOf(fa.text) : null
    check('finger-drag-stays', 'and the row the reader is on stays where it was through three arrivals', fa !== null && fOff !== null && near(fOff, fa.off, 1.5), { row: fa, after: fOff, top: [f1.top, f2.top] })
    const trace = [await geo()]
    for (let i = 0; i < 10 && (await geo()).gap > 1; i++) { await drag(f0.x, f0.y, -160, 8); trace.push(await geo()) }
    g = await settle(1500)
    check('finger-returns', 'the finger\'s drags back down reach the end', g.gap <= 1.5, { gap: g.gap, mode: g.mode, trace: trace.map(t => [t.top, t.max, t.mode]) })
    seen = await arrive(1); g = await geo()
    check('finger-return-follows', 'and the next arrival is followed again', seen && g.gap <= 1.5, { seen, gap: g.gap })

    // ------------------------------------------- pushing toward newer items at the very end, where nothing can move
    // (each starts after an arrival: the feed's own write has put the view at its whole-number end)
    await toEnd(); await arrive(1)
    const p0 = await geo()
    await drag(p0.x, p0.y, -80, 8)
    const p1 = await geo()
    seen = await arrive(1); let p2 = await geo()
    check('finger-push-at-end-follows', 'a finger that drags toward newer items at the very end leaves following on', seen && p2.gap <= 1.5,
      { start: [p0.top, p0.max], after: [p1.top, p1.max, p1.mode], gap: p2.gap, mode: p2.mode }, true)
    await toEnd(); await arrive(1)
    const q0 = await geo()
    await wheel(240)
    const q1 = await geo()
    seen = await arrive(1); p2 = await geo()
    check('wheel-push-at-end-follows', 'one real wheel notch toward newer items at the very end leaves following on', seen && p2.gap <= 1.5,
      { start: [q0.top, q0.max], after: [q1.top, q1.max, q1.mode], gap: p2.gap, mode: p2.mode }, true)
    await toEnd(); await arrive(1)
    const t0 = await geo()
    if (t0.bar >= 4) {
      // the scrollbar's thumb, pressed where it stands at the end and pushed on down
      const tx = t0.right - Math.round(t0.bar / 2), ty = t0.bottom - 14
      await page.mouse('mouseMoved', tx, ty); await page.sleep(60)
      await page.mouse('mousePressed', tx, ty); await page.sleep(80)
      for (let i = 1; i <= 5; i++) { await page.mouse('mouseMoved', tx, ty + i * 6); await page.sleep(40) }
      await page.sleep(150)
      const t1 = await geo()
      await page.mouse('mouseReleased', tx, ty + 30); await page.sleep(250)
      seen = await arrive(1); p2 = await geo()
      check('thumb-push-at-end-follows', 'the scrollbar\'s thumb pushed on toward newer items at the very end leaves following on', seen && p2.gap <= 1.5,
        { bar: t0.bar, start: [t0.top, t0.max], held: [t1.top, t1.max, t1.mode], gap: p2.gap, mode: p2.mode }, true)
    }

    await toEnd()
    const d0 = await geo()
    await touch('touchStart', d0.left, d0.bottom - 24); await page.sleep(20); await touch('touchMove', d0.left, d0.bottom - 21); await page.sleep(20)
    await touch('touchMove', d0.left, d0.bottom - 19); await page.sleep(40); await touch('touchEnd', d0.left, d0.bottom - 19); await page.sleep(150)
    const d1 = await geo()
    seen = await arrive(1); await page.sleep(400)
    const d2 = await geo()
    check('drift-tap-follows', 'a finger that drifts 5 px and scrolls nothing leaves following on', seen && !(d1.top < d0.top - 0.01) && d2.gap <= 1.5, { start: d0.top, after: d1.top, gap: d2.gap, mode: d2.mode })

    await toEnd()
    const h0 = await geo()
    await touch('touchStart', h0.left, h0.bottom - 24); await page.sleep(60)
    seen = await arrive(1)
    const h1 = await geo()
    // (an arrival may leave a windowed feed no taller: a row is dropped above for it, and the browser clamps. A row
    // that grows 120 px under the finger is taller for certain.)
    await grow('last', 120); await page.sleep(500)
    const h1b = await geo()
    await touch('touchEnd', h0.left, h0.bottom - 24); await page.sleep(500)
    const h2 = await geo()
    check('held-under-finger', 'nothing is written under a resting finger (an arrival, then a row that grows 120 px); what waited is written when it lifts',
      seen && h1.top <= h0.top + 0.7 && near(h1b.top, h1.top, 0.7) && h1b.gap > 100 && h2.gap <= 1.5,
      { down: h0.top, arrived: h1.top, grown: h1b.top, gapWhileDown: h1b.gap, gapAfterLift: h2.gap })

    if (name === 'desk') {
      // ------------------------------------------------------------------- an older page above a reader
      await toEnd()
      let reached = false
      for (let i = 0; i < 40 && !reached; i++) { await wheel(-240); reached = (await geo()).top < 190 }
      const o0 = await anchor(), c0 = await last()
      const first = () => page.eval((sel, item) => { const el = document.querySelector(sel); const r = el && el.querySelector(item); return r ? (r.textContent || '').replace(/\s+/g, ' ').trim().slice(0, 48) : '' }, S.sel, S.item)
      const f0text = await first()
      const landed = await until('an older page', async () => (await first()) !== f0text, 8000)
      await page.sleep(500)
      const oOff = o0 ? await offsetOf(o0.text) : null
      check('older-page-keeps-row', 'an older page landing above a reader leaves their row where it was', reached && !!landed && o0 !== null && oOff !== null && near(oOff, o0.off, 1.5),
        { reached, landed: !!landed, before: o0, after: oOff, last: c0 })
      // ------------------------------------------------------------------ the "your message" chip
      const chip = await until('the chip', () => page.eval(() => { const c = document.querySelector('.msgs-wrap .pinuser'); if (!c) return null; const r = c.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2, h: c.offsetHeight, text: (c.textContent || '').replace(/^\s*↑ you:\s*/, '').trim().slice(0, 14) } }), 3000)
      if (!chip) check('chip-jump', 'the "your message" chip jumps to the message and holds it', false, { chip: null })
      else {
        await page.click({ x: chip.x, y: chip.y }); await page.sleep(900)
        const where = () => page.eval((sel, item, text) => { const el = document.querySelector(sel); const top = el.getBoundingClientRect().top; const row = [...el.querySelectorAll(item)].find(r => (r.textContent || '').includes(text)); return row ? row.getBoundingClientRect().top - top : null }, S.sel, S.item, chip.text)
        const j1 = await where()
        await arrive(2)
        const j2 = await where()
        check('chip-jump', 'the "your message" chip puts the message under the chip and it stays there through arrivals',
          j1 !== null && near(j1, chip.h + 12, 6) && j2 !== null && near(j2, j1, 1.5), { chip, landed: j1, afterArrivals: j2 })
      }
    }
    if (S.pins) {
      // PINNED TO THE WINDOW AND PUT BACK: the app's own pin moves the panel's nodes to another place in the same
      // document. (`was`: the mode the feed shows, where the source marks one.)
      const was = (m, want) => m === null || m === want
      const press = async (label) => { const b = await page.eval((l, f) => window.__w.spot(`button[aria-label="${l}"]`, f), label, frame); if (b) await page.click({ x: b.x, y: b.y }); await page.sleep(800); return !!b }
      await toEnd(); await arrive(1)
      const k0 = await geo()
      const pinned = await press('pin this to the window')
      const k1 = await settle()
      seen = await arrive(1); const k2 = await geo()
      check('pin-keeps-following', 'pinned to the window while it follows: still at the newest item, and the next arrival is followed',
        pinned && k1.gap <= 1.5 && was(k1.mode, 'following') && seen && k2.gap <= 1.5, { pinned, before: [k0.top, k0.max, k0.mode], after: [k1.top, k1.max, k1.mode], gap: k2.gap })
      await toEnd()
      for (let i = 0; i < 3; i++) await wheel(-100)
      const u0 = await anchor(), ug = await geo()
      const unpinned = await press('unpin this window')
      const u1 = await settle()
      const uOff = u0 ? await offsetOf(u0.text) : null
      check('unpin-keeps-reader', 'put back in the middle while the reader reads: the same message, as far under the top edge',
        unpinned && u0 !== null && uOff !== null && near(uOff, u0.off, 2) && was(u1.mode, 'reading'), { unpinned, before: u0, after: uOff, was: [ug.top, ug.max], now: [u1.top, u1.max, u1.mode] })
      await toEnd()
    }
    if (S.moves) {
      // AND BACK: a reader's place comes home with the surface (the app's own "Return to main window")
      // (far enough up that the main window's wider, shorter layout still has the room under the row)
      await toEnd()
      for (let i = 0; i < 5; i++) await wheel(-100)
      const b0 = await anchor(), back = await page.eval((f) => window.__w.spot('button[aria-label="Return to main window"]', f), frame)
      if (back) await page.click({ x: back.x, y: back.y })
      const home = !!back && await until('the panel in the page again', () => page.eval((sel) => !window.__w.inOther(sel) && !!document.querySelector(sel), S.sel), 10000)
      frame = false
      if (home) { await page.sleep(800); await settle() }
      const bOff = home && b0 ? await offsetOf(b0.text) : null, g2 = home ? await geo() : null
      check('popout-returns-reader', 'the reader is on the same message, as far under the top edge, when the panel returns to the main window',
        !!home && b0 !== null && bOff !== null && near(bOff, b0.off, 2) && (g2.mode === null || g2.mode === 'reading'), { button: !!back, home: !!home, before: b0, after: bOff, mode: g2 && g2.mode })
      if (home) {
        g = await toEnd(); seen = await arrive(1); g = await geo()
        check('popout-returned-follows', 'and back at the newest item there, the next arrival is followed', seen && g.gap <= 1.5, { seen, gap: g.gap, mode: g.mode })
      }
    }
    await page.screenshot(`${name}-end`)
  }

  // ------------------------------------------------------------------------- the live boxes inside a desk row
  // A desk whose turn runs: the output of a shell call that is still running (its row opened, as a reader opens
  // it) and a thought that is being written. Each box is capped and scrolls inside, and follows its own tail
  // (decision 3). The wheel and the finger land on the box itself; the desk around it is watched all the way.
  const walkLive = async () => {
    const name = 'live', DESK = '.msgs-wrap .msgs', SHELL = '.msgs .tool-live-output pre', THOUGHT = '.msgs .thoughtbody.live'
    const SHELL_PILL = '.msgs .tool-live-output .jumpbottom', THOUGHT_PILL = '.msgs .live-tail-thought .jumpbottom', DESK_PILL = '.msgs-wrap > .jumpbottom'
    const check = checker(name)
    const geo = (sel) => page.eval((s) => window.__w.geo(s, false), sel)
    const shown = (sel) => page.eval((s) => window.__w.pill(s, false), sel)
    const settle = async (sel, max = 3000) => {
      let prev = await geo(sel)
      const end = Date.now() + max
      while (Date.now() < end) {
        await page.sleep(160)
        const cur = await geo(sel)
        if (cur && prev && Math.abs(cur.top - prev.top) < 0.01 && cur.height === prev.height) return cur
        prev = cur
      }
      return prev
    }
    /** the call's output goes on: it has `n` lines now, and the app is told the way the app is told */
    const output = async (n) => {
      const before = await geo(SHELL)
      await control(`/control/live?shell=${n}`)
      await page.eval(() => window.__proof.refreshDesk())
      const grown = await until('more output', async () => { const g = await geo(SHELL); return !!g && (!before || g.height !== before.height) }, 7000)
      await page.sleep(350)
      return !!grown
    }
    const wheelAt = async (sel, dy) => { const g = await geo(sel); await page.cdp('Input.dispatchMouseEvent', { type: 'mouseWheel', x: g.x, y: g.y, deltaX: 0, deltaY: dy }); await page.sleep(450) }
    /** the middle of the box is inside the desk's own box: what the wheel and the finger land on is the box */
    const inView = (g, desk) => !!g && !!desk && g.y > desk.box[0] + 4 && g.y < desk.box[0] + desk.box[1] - 4
    const inBox = (pill, g) => !!pill && !!g && pill.y > g.box[0] && pill.y < g.box[0] + g.box[1]
    const press = async (sel) => { const p = await shown(sel); if (p) { await page.click({ x: p.x, y: p.y }); await page.sleep(400) } return !!p }
    const deskToEnd = async () => { await press(DESK_PILL); return settle(DESK, 1500) }

    await control('/control/reset')
    await control('/control/live?shell=4')
    await page.goto('/?surface=live')
    await page.sleep(400)
    await install()
    await page.waitFor(DESK, { timeout: 30000 })
    await page.sleep(600)
    out.facts[name] = { dpr: await page.eval(() => window.devicePixelRatio) }
    // the reader opens the running call's row: its live output shows
    const row = await until('the running call', () => page.eval(() => {
      const all = document.querySelectorAll('.msgs .tchip .tline'), b = all[all.length - 1]
      if (!b) return null
      const r = b.getBoundingClientRect()
      return { x: r.left + 24, y: r.top + r.height / 2 }
    }), 15000)
    if (row) { await page.click({ x: row.x, y: row.y }); await page.sleep(500) }
    if (!(await until('the live output', () => geo(SHELL), 8000))) { check('fixture', 'the running shell call shows its live output', false, { row }); await page.screenshot(`${name}-no-output`); return }

    // ----------------------------------------------------------------------------------- live shell output
    await output(30); await output(60)
    let s = await settle(SHELL), d = await geo(DESK)
    out.facts[name].shell = { client: s.client, max: s.max, box: s.box, marked: s.mode }
    out.facts[name].desk = { client: d.client, max: d.max, marked: d.mode }
    if (!(s.max > 80)) { check('fixture', 'the live output is taller than its box', false, s); return }
    check('shell-follows', 'the live output of a running shell stands at its newest line', s.gap <= 1.5, { gap: s.gap, max: s.max, mode: s.mode })
    check('desk-follows-the-box', 'and the desk around it at its newest row', d.gap <= 1.5 && inView(s, d), { gap: d.gap, mode: d.mode, inView: inView(s, d) })
    await wheelAt(SHELL, -100)
    const s1 = await geo(SHELL), d1 = await geo(DESK)
    check('shell-wheel-up-moves', 'one real wheel notch up inside the live output moves its text', s1.top < s.top - 20, { from: s.top, to: s1.top })
    check('shell-wheel-is-the-box-own', 'and leaves the desk around it where it was, following', near(d1.top, d.top, 0.7) && d1.mode !== 'reading', { desk: [d.top, d1.top, d1.mode] })
    await output(75); await page.sleep(1600); await output(90)
    const s2 = await geo(SHELL), d2 = await geo(DESK)
    check('shell-reader-stays', 'the reader stays where they scrolled to through two more frames of output', s1.top < s.top - 20 && near(s2.top, s1.top, 0.7) && s2.gap > s1.gap + 100, { top: [s1.top, s2.top], gap: [s1.gap, s2.gap], mode: s2.mode })
    const sp = await shown(SHELL_PILL)
    check('shell-pill-shows', 'the jump pill shows inside the live output for a reader above its end', inBox(sp, s2), { pill: sp, box: s2.box })
    check('desk-still-follows', 'the desk still follows while the reader reads inside the box', d2.gap <= 1.5 && d2.mode !== 'reading', { gap: d2.gap, mode: d2.mode })
    await page.screenshot(`${name}-shell-reading`)
    const pressed = await press(SHELL_PILL)
    const s3 = await geo(SHELL)
    await output(100)
    const s4 = await geo(SHELL)
    check('shell-pill-returns', 'the pill goes to the newest line and leaves, and the next output is followed', pressed && s3.gap <= 1.5 && s4.gap <= 1.5 && !(await shown(SHELL_PILL)), { pressed, afterPill: s3.gap, afterOutput: s4.gap, mode: s4.mode })
    // the reader's own way back: the wheel down to the end of the box
    await wheelAt(SHELL, -100)
    const b1 = await geo(SHELL)
    for (let i = 0; i < 12 && (await geo(SHELL)).gap > 1; i++) await wheelAt(SHELL, 240)
    await output(110)
    const s5 = await geo(SHELL)
    check('shell-wheel-back-follows', 'scrolled up and back down to its end by the real wheel, the live output is followed again', b1.gap > 20 && s5.gap <= 1.5, { up: b1.gap, gap: s5.gap, mode: s5.mode })
    // a real finger inside the box
    const f0 = await geo(SHELL), df0 = await geo(DESK)
    await drag(f0.x, f0.y, 40, 4)
    const f1 = await geo(SHELL), df1 = await geo(DESK)
    await output(120)
    const f2 = await geo(SHELL)
    check('shell-finger-moves', 'a real finger\'s drag of 40 px toward older lines inside the live output moves its text; it stays through more output, and the desk is not moved',
      f1.top < f0.top - 5 && near(f2.top, f1.top, 0.7) && f2.gap > f1.gap + 20 && near(df1.top, df0.top, 0.7) && df1.mode !== 'reading', { box: [f0.top, f1.top, f2.top], gap: [f1.gap, f2.gap], desk: [df0.top, df1.top, df1.mode] })
    await press(SHELL_PILL)
    // a move up that no input announced
    await output(125)
    const n0 = await geo(SHELL)
    await page.eval((sel) => { const el = document.querySelector(sel); el.scrollTop = el.scrollTop - 12 }, SHELL); await page.sleep(250)
    const n1 = await geo(SHELL)
    await output(135)
    const n2 = await geo(SHELL)
    check('shell-no-input-stays', 'a 12 px move up inside the live output that no input announced (a selection drag, find in page) is not pulled back by the next output',
      n0.gap <= 1.5 && n1.top < n0.top - 5 && near(n2.top, n1.top, 0.7) && n2.gap > 20, { top: [n0.top, n1.top, n2.top], gap: [n0.gap, n2.gap], mode: n2.mode })
    // AT ITS TOP THE BOX HANDS THE WHEEL ON: the desk around it moves, and lets go, as for any wheel up on the desk
    for (let i = 0; i < 40 && (await geo(SHELL)).top > 0.5; i++) await wheelAt(SHELL, -240)
    await page.sleep(900)   // a new wheel gesture, not the one that scrolled the box
    const c0 = await geo(DESK), cb = await geo(SHELL)
    await wheelAt(SHELL, -100)
    const c1 = await geo(DESK)
    check('box-at-its-top-hands-on', 'with the live output at its top, the next wheel notch up moves the desk, which lets go', cb.top <= 0.5 && inView(cb, c0) && c1.top < c0.top - 20 && c1.mode !== 'following', { box: cb.top, desk: [c0.top, c1.top, c1.mode] })
    d = await deskToEnd()
    check('desk-returns', 'the desk\'s own pill takes the desk back to its newest row', d.gap <= 1.5 && d.mode !== 'reading', { gap: d.gap, mode: d.mode })

    // ------------------------------------------------------------------------------------- live thinking
    // (a thought reaches the desk as the engine's live events, a piece at a time, and the store keeps its last
    // 2,000 characters: once it is longer than that its text rolls, cut at the head as it grows at the tail)
    let thoughts = 0
    const think = async (to) => {
      let text = ''
      for (; thoughts < to; thoughts++) text += `Step ${thoughts + 1}: the two exports differ, so compare them line by line.\n`
      await page.eval((t) => window.__proof.think(t), text)
      await page.sleep(450)
    }
    await think(6)
    if (!(await until('the live thought', () => geo(THOUGHT), 8000))) { check('fixture-thought', 'the running turn shows its live thought', false, {}); await page.screenshot(`${name}-no-thought`); return }
    await think(20); await think(40)
    let t = await settle(THOUGHT)
    out.facts[name].thought = { client: t.client, max: t.max, box: t.box, marked: t.mode }
    if (!(t.max > 80)) { check('fixture-thought', 'the live thought is taller than its box', false, t); return }
    await think(50)
    const tr = await geo(THOUGHT)
    d = await geo(DESK)
    check('thought-follows', 'live thinking stands at its newest line, also while its text rolls', t.gap <= 1.5 && tr.gap <= 1.5, { gap: [t.gap, tr.gap], max: [t.max, tr.max], mode: tr.mode })
    check('desk-follows-the-thought', 'and the desk around it at its newest row', d.gap <= 1.5 && inView(tr, d), { gap: d.gap, mode: d.mode, inView: inView(tr, d) })
    await wheelAt(THOUGHT, -100)
    const t1 = await geo(THOUGHT), dt1 = await geo(DESK)
    check('thought-wheel-up-moves', 'one real wheel notch up inside live thinking moves its text, and leaves the desk where it was, following',
      t1.top < tr.top - 20 && near(dt1.top, d.top, 0.7) && dt1.mode !== 'reading', { from: tr.top, to: t1.top, desk: [d.top, dt1.top, dt1.mode] })
    await think(60); await page.sleep(1600); await think(70)
    const t2 = await geo(THOUGHT)
    check('thought-reader-stays', 'the reader is not taken back to the end while the thought goes on', t1.top < tr.top - 20 && near(t2.top, t1.top, 0.7) && t2.gap > 20, { top: [t1.top, t2.top], gap: [t1.gap, t2.gap], mode: t2.mode })
    const tp = await shown(THOUGHT_PILL)
    check('thought-pill-shows', 'the jump pill shows inside live thinking for a reader above its end', inBox(tp, t2), { pill: tp, box: t2.box })
    await page.screenshot(`${name}-thought-reading`)
    const pressedT = await press(THOUGHT_PILL)
    const t3 = await geo(THOUGHT)
    await think(80)
    const t4 = await geo(THOUGHT), dt4 = await geo(DESK)
    check('thought-pill-returns', 'the pill goes to the newest line and leaves, and the thought is followed again', pressedT && t3.gap <= 1.5 && t4.gap <= 1.5 && !(await shown(THOUGHT_PILL)), { pressed: pressedT, afterPill: t3.gap, afterThought: t4.gap, mode: t4.mode })
    check('desk-follows-to-the-end', 'the desk is still at its newest row, following', dt4.gap <= 1.5 && dt4.mode !== 'reading', { gap: dt4.gap, mode: dt4.mode })

    // ---------------------------------- a reader in the last transcript row keeps it while the live rows grow below
    // (desk-follow-box-less-reply-event-wrappers-break-t): the live thought sits in a box-less `.reply-event` wrapper
    // after the transcript rows, and a mail is queued after it. A reader whose row is the last transcript row keeps
    // that row where it is while the thought grows under it.
    // The module finds the row at the edge by halving over the rows, so whether it probes a wrapper depends on how
    // many rows there are: the walk tries the desk with 0 to 9 more transcript rows (each arriving the way new mail
    // does), the reader placed anew each time.
    await control('/control/live?queued=1'); await page.eval(() => window.__proof.refreshDesk())
    await until('the queued mail', () => page.eval(() => !!document.querySelector('.msgs-rows > details.pending-run, .msgs-rows > .pending-run')), 8000)
    const rowTop = () => page.eval((sel) => { const d = document.querySelector(sel), r = [...d.querySelectorAll('.msgs-rows > [data-transcript-row]')].pop()
      return { off: r.getBoundingClientRect().top - d.getBoundingClientRect().top, rows: d.querySelectorAll('.msgs-rows > *').length,
        wrappers: d.querySelectorAll('.msgs-rows > .reply-event').length, queued: !!d.querySelector('.pending-run') } }, DESK)
    const tries = []
    for (let extra = 0; extra < 10; extra++) {
      if (extra) { await control('/control/arrive?what=desk&n=1'); await page.eval(() => window.__proof.refreshDesk()); await page.sleep(500) }
      d = await deskToEnd()
      // the reader lets go of the newest row: a real wheel notch up near the desk's top edge (over a transcript row,
      // not over the live boxes, which would take the wheel themselves)
      { const g = await geo(DESK); await page.cdp('Input.dispatchMouseEvent', { type: 'mouseWheel', x: g.x, y: g.box[0] + 15, deltaX: 0, deltaY: -100 }); await page.sleep(450) }
      // the reader's row is the last transcript row, its top 12 px above the view's top edge: the row at the edge (a
      // move no input announced is kept)
      await page.eval((sel) => { const el = document.querySelector(sel), r = [...el.querySelectorAll('.msgs-rows > [data-transcript-row]')].pop()
        el.scrollTop += r.getBoundingClientRect().top - el.getBoundingClientRect().top + 12 }, DESK)
      await page.sleep(400)
      const k0 = await rowTop()
      await think(95 + extra * 10); await think(100 + extra * 10); await page.sleep(600)
      const k1 = await rowTop(), dk = await geo(DESK)
      tries.push({ extra, rows: k0.rows, wrappers: k0.wrappers, queued: k0.queued, before: k0.off, after: k1.off, mode: dk.mode,
        ok: k0.wrappers > 0 && k0.queued && k0.off < 0 && near(k1.off, k0.off, 1.5) && dk.mode === 'reading' })
    }
    check('reader-keeps-last-transcript-row', 'a reader whose row is the last transcript row, above the box-less live wrappers and a queued mail, keeps it where it is while the live thought grows, at every row count tried',
      tries.every(t => t.ok), { tries })
    await page.screenshot(`${name}-reader-keeps-row`)
    await control('/control/live?queued=0'); await page.eval(() => window.__proof.refreshDesk())
    d = await deskToEnd()

    // --------------------------------------------------------------- the streams end: what replaces the boxes
    await control('/control/live?done=1'); await page.eval(() => window.__proof.refreshDesk())
    const gone = await until('the live boxes gone', () => page.eval((a, b) => !document.querySelector(a) && !document.querySelector(b), SHELL, THOUGHT), 8000)
    await page.sleep(500)
    const result = await page.eval(() => {
      const all = document.querySelectorAll('.msgs .tchip pre.respre'), pre = all[all.length - 1]
      return pre ? { feed: pre.hasAttribute('data-follow'), top: pre.scrollTop, max: pre.scrollHeight - pre.clientHeight, pills: document.querySelectorAll('.msgs .jumpbottom').length } : null
    })
    check('result-is-plain', 'when the call ends, its final result takes the live box\'s place as a plain scrolling box: no feed, at its top, no pill',
      !!gone && !!result && !result.feed && result.top === 0 && result.max > 80 && result.pills === 0, { gone: !!gone, result })
    await page.screenshot(`${name}-end`)
  }

  await page.resize('1300x820', scale)
  for (const name of surfaces) {
    try { if (name === 'live') await walkLive(); else await walk(name) } catch (e) {
      out.checks.push({ surface: name, name: 'walk', title: 'the walk of this surface finished', ok: false, detail: String(e && e.stack || e).slice(0, 600) })
      try { await page.screenshot(`${name}-failure`) } catch { /* nothing to capture */ }
    }
    await Promise.all(tails)
  }
  out.facts.agent = await page.eval(() => navigator.userAgent)
  return out
}

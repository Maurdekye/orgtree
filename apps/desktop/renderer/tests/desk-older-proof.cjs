// Walker of desk-older-proof.mjs: a reader scrolls the desk transcript up with the real wheel (CDP, this window
// only) through older pages landing, and every animation frame records how far the rows on screen moved. A landing
// that is not anchored moves every row by the page's height in one frame.
'use strict'
module.exports = async (page, ctx) => {
  const { scale, variants } = ctx.args
  const out = { scale, checks: [], facts: {}, runs: [] }
  const control = (route) => fetch(new URL(route, ctx.base)).then(r => r.json())
  const SEL = '.msgs-wrap .msgs'
  await page.resize('1300x820', scale)
  for (const v of String(variants).split(',')) {
    const [shape, mode = 'steady'] = v.split(':')
    try {
      await control('/control/reset')
      await control('/control/shape?notices=' + (shape === 'notices' ? 3 : 0))
      await page.goto('/?surface=desk' + (shape === 'busy' || shape === 'record' ? '&record=1' : '')); await page.sleep(400)
      await page.waitFor(SEL, { timeout: 30000 }); await page.sleep(2000)
      if (shape === 'scaled') { await page.eval(() => { const s = document.getElementById('stage'); s.style.transformOrigin = '0 0'; s.style.transform = 'scale(0.7)' }); await page.sleep(800) }
      await page.eval((sel) => {
        const el = document.querySelector(sel)
        const rec = window.__rec = { frames: [], on: true }
        let prev = null
        const snap = () => {
          const top = el.getBoundingClientRect().top, rows = new Map()
          for (const r of el.querySelectorAll('[data-follow-row]')) { const b = r.getBoundingClientRect(); if (b.height > 0) rows.set(r.dataset.followRow, b.top - top) }
          let motion = null, common = 0
          if (prev) { const d = []; for (const [id, off] of rows) if (prev.has(id)) d.push(off - prev.get(id)); common = d.length; if (d.length) { d.sort((a, b) => a - b); motion = d[d.length >> 1] } }
          prev = rows
          return { t: Math.round(performance.now()), top: Math.round(el.scrollTop), h: el.scrollHeight, n: el.querySelectorAll('[data-transcript-row]').length, mode: el.dataset.follow, motion: motion === null ? null : Math.round(motion * 10) / 10, common }
        }
        const loop = () => { if (!rec.on) return; rec.frames.push(snap()); requestAnimationFrame(loop) }
        requestAnimationFrame(loop)
      }, SEL)
      const geo = () => page.eval((sel) => { const el = document.querySelector(sel), r = el.getBoundingClientRect(); return { x: Math.round(r.left + r.width / 2), y: Math.round(r.top + r.height / 2), top: el.scrollTop, n: el.querySelectorAll('[data-transcript-row]').length } }, SEL)
      const wheel = async (dy) => { const g = await geo(); await page.cdp('Input.dispatchMouseEvent', { type: 'mouseWheel', x: g.x, y: g.y, deltaX: 0, deltaY: dy }); return g }
      const n0 = (await geo()).n
      const landings = []
      if (mode === 'thumb') {
        // the reader drags the scrollbar's thumb toward the top: pressed on the thumb, moved up 12 px a step
        const t = await page.eval((sel) => { const el = document.querySelector(sel), r = el.getBoundingClientRect(), k = r.height / el.offsetHeight
          const bar = el.offsetWidth - el.clientWidth, c = el.clientHeight, h = el.scrollHeight, th = Math.max(20, c * c / h), tt = el.scrollTop / (h - c) * (c - th)
          return { bar, x: r.right - (bar / 2) * k, y: r.top + (el.clientTop + tt + th / 2) * k } }, SEL)
        out.facts['thumb-' + v] = t
        await page.cdp('Input.dispatchMouseEvent', { type: 'mouseMoved', x: t.x, y: t.y })
        await page.cdp('Input.dispatchMouseEvent', { type: 'mousePressed', x: t.x, y: t.y, button: 'left', buttons: 1, clickCount: 1 })
        let y = t.y, last = n0, pages = 0
        for (let i = 0; i < 200 && pages < 2; i++) {
          y -= 12
          await page.cdp('Input.dispatchMouseEvent', { type: 'mouseMoved', x: t.x, y: Math.max(y, 0), button: 'left', buttons: 1 })
          await page.sleep(80)
          const k = (await geo()).n
          if (k > last + 3) { pages++; landings.push({ at: i, from: last, to: k, y }) } last = k
          if (y < 20) { await page.sleep(800); y = Math.max(y, 20) }
        }
        await page.sleep(1200)
        await page.cdp('Input.dispatchMouseEvent', { type: 'mouseReleased', x: t.x, y: Math.max(y, 0), button: 'left', buttons: 0, clickCount: 1 })
        // a page asked for on the release lands under no held thumb
        await page.sleep(2500)
        const k = (await geo()).n
        if (k > last + 3) landings.push({ released: true, from: last, to: k })
      }
      const rounds = mode === 'thumb' ? 0 : mode === 'repeat' ? 2 : 1
      for (let round = 0; round < rounds; round++) {
        let pages = 0, last = (await geo()).n
        for (let i = 0; i < 260 && pages < 2; i++) {
          let g
          if (mode === 'smooth') { g = await geo(); await page.eval((sel) => document.querySelector(sel).scrollBy({ top: -300, behavior: 'smooth' }), SEL) }
          else if (mode === 'gesture') { g = await geo(); await page.cdp('Input.synthesizeScrollGesture', { x: g.x, y: g.y, yDistance: 300, speed: 1500, gestureSourceType: 'mouse', repeatCount: 0 }) }
          else g = await wheel(-100)
          if (mode === 'stop' && g.top < 190) { await page.sleep(2500); const k = (await geo()).n; if (k > last) { pages++; last = k } ; continue }
          await page.sleep(mode === 'fast' ? 30 : mode === 'smooth' ? 120 : 90)
          if (shape === 'busy' && i % 4 === 0) { await control('/control/arrive?what=desk&n=1'); await page.eval(() => window.__proof.refreshDesk()) }
          const k = (await geo()).n
          if (k > last + 3) { pages++; landings.push({ round, at: i, from: last, to: k }) } last = k
        }
        await page.sleep(1500)
        if (round + 1 < rounds) {
          const pill = await page.eval(() => { const b = document.querySelector('.msgs-wrap > .jumpbottom'); if (!b) return null; const r = b.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 } })
          if (pill) await page.click(pill)
          await page.sleep(3000)
          landings.push({ round, back: (await geo()).n })
        }
      }
      const frames = await page.eval(() => { window.__rec.on = false; return window.__rec.frames })
      const log = await page.eval(() => window.__proof.log().slice(-120))
      const jumps = frames.filter(f => f.motion !== null && Math.abs(f.motion) > 300)
      const maxMotion = frames.reduce((m, f) => f.motion !== null && Math.abs(f.motion) > Math.abs(m) ? f.motion : m, 0)
      const ok = jumps.length === 0 && landings.some(l => l.to)
      out.checks.push({ surface: 'desk', name: `older-page-anchored-${v}`, title: `${v}: no frame moves the rows on screen by more than 300 px while older pages land`, ok, detail: { n0, landings, maxMotion, jumps: jumps.slice(0, 8) } })
      out.runs.push({ variant: v, n0, landings, maxMotion, jumps, frames: frames.filter((f, i) => i % 2 === 0 || (f.motion !== null && Math.abs(f.motion) > 60)), log })
      await page.screenshot(`desk-${v.replace(':', '-')}`)
    } catch (e) {
      out.checks.push({ surface: 'desk', name: `walk-${v}`, title: 'the walk finished', ok: false, detail: String(e && e.stack || e).slice(0, 600) })
    }
  }
  return out
}

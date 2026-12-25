// Walker of desk-redraw-proof.mjs: fills the desk, then fires each kind of change several times and records how long
// the page's main thread was blocked by it.
'use strict'
module.exports = async (page, ctx) => {
  const { events, rows, times, agents } = ctx.args
  const control = (route) => fetch(new URL(route, ctx.base)).then(r => r.json())
  await page.resize('1300x820', 1)
  await page.goto('/?agents=' + encodeURIComponent(agents))
  await page.waitFor('[data-transcript-row]', { timeout: 30000 }); await page.sleep(2000)
  const filled = await page.eval((want) => window.__redraw.fill(want), rows)
  const out = { filled, dom: await page.eval(() => window.__redraw.dom()), events: {} }
  await page.eval(() => window.__redraw.fire('refresh'))
  for (const name of events) {
    const runs = out.events[name] = []
    for (let i = 0; i < times; i++) {
      if (name === 'row') await control('/control/arrive')
      runs.push(await page.eval((n) => window.__redraw.fire(n), name))
    }
  }
  out.rowsAfter = await page.eval(() => window.__redraw.rows())
  out.errors = await page.eval(() => window.__redraw.errors)
  await page.screenshot('desk-redraw')
  return out
}

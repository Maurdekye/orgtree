// App settings > Other programs, for tools/rig/proofs/local-mcp.mjs --ui: off, on, a new key and its
// dialog, a port that is taken. args: { taken, free } two ports. Input is CDP in this window only.
module.exports = async (page, { args }) => {
  const tab = '#app-settings-tab-otherprograms', panel = '#app-settings-panel-otherprograms'
  const said = () => page.eval(s => (document.querySelector(s)?.innerText ?? '').replace(/\s+/g, ' '), panel)
  const until = async (text, limit = 10000) => {
    const end = Date.now() + limit
    while (!(await page.eval(t => document.body.innerText.includes(t), text))) {
      if (Date.now() > end) throw new Error(`never shown: ${text}`)
      await page.sleep(100)
    }
  }
  await page.waitFor('[data-copy-agent-name="boss"]', { timeout: 30000 })
  await page.sleep(1500)
  await page.eval(() => window.dispatchEvent(new window.CustomEvent('orgtree:open-app-settings', { detail: { tab: 'providers' } })))
  await page.waitFor(tab, { timeout: 30000 })
  await page.eval(s => document.querySelector(s).scrollIntoView({ inline: 'center' }), tab)
  await page.click(tab)
  await until('Let other programs control Orgtree')
  await page.sleep(500)
  const out = { off: await said() }
  await page.screenshot('01-off')
  await page.click(`${panel} input[role="switch"]`)
  await until('/orgtree/mcp')
  await page.sleep(500)
  out.on = await said()
  await page.screenshot('02-on')
  await page.click({ selector: `${panel} button`, text: 'New key...' })
  await until('The old key stops working at once')
  await page.screenshot('03-new-key-asks')
  await page.click({ selector: 'button', text: '^Make a new key$', regex: true })
  await until('The key is shown only now')
  await page.sleep(400)
  out.dialog = await page.eval(() => document.querySelector('[aria-label="Connect a program"]').innerText.replace(/\s+/g, ' '))
  await page.screenshot('04-key')
  await page.click({ selector: '[aria-label="Connect a program"] button', text: '^Done$', regex: true })
  await page.sleep(600)
  const port = async n => {
    await page.eval(([s, v]) => { const e = document.querySelector(s); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(e, v); e.dispatchEvent(new Event('input', { bubbles: true })) },
      [`${panel} input[aria-label="Port for other programs"]`, String(n)])
    await page.sleep(200)
    await page.click({ selector: `${panel} button`, text: '^Change$', regex: true })
  }
  await port(args.taken)
  await until('is in use on this computer')
  await page.sleep(400)
  out.taken = await said()
  await page.screenshot('05-port-taken')
  await port(args.free)
  await until(`127.0.0.1:${args.free}/`)
  out.free = await said()
  return out
}

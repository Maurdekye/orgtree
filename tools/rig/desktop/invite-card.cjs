// The invite card in the real app: join from the desk, then open the dialog from the desk in a window of its own.
const fs = require('node:fs')
const { BrowserWindow } = require('electron')
module.exports = async (page, { args }) => {
  const card = '[data-copy-agent-name="rhea"]'
  const connections = () => Number(fs.readFileSync(args.counter, 'utf8'))
  await page.waitFor(card, { timeout: 30000 })
  await page.sleep(1500)
  await page.rightClick(card)
  await page.click({ selector: 'button.ctxmenu-item', text: 'Focus' })
  await page.sleep(1500)
  await page.waitFor(() => [...document.querySelectorAll('.invitecard')].filter(b => /Garden hub/.test(b.textContent)).length >= 2, { timeout: 30000 })
  const text = () => page.eval(() => document.querySelector('.invitecard').innerText.replace(/\s+/g, ' '))
  const before = await text(), code = await page.eval(() => document.documentElement.outerHTML.includes('mhi1_'))
  await page.screenshot('01-card')
  await page.click('.invitecard')
  await page.waitFor('[role="dialog"] select[aria-label="Organization"]')
  await page.sleep(500)
  const org = await page.eval(() => document.querySelector('[role="dialog"] select').value)
  await page.screenshot('02-dialog')
  const connectionsBefore = connections()
  await page.click({ selector: '[role="dialog"] button', text: '^Join$', regex: true })
  await page.waitFor(() => /Connected/.test(document.querySelector('.invitecard').textContent), { timeout: 60000 })
  const after = await text()
  await page.screenshot('03-joined')
  await page.click('button[aria-label="Open in new window"]')
  await page.sleep(2500)
  const popout = await page.eval(() => new Promise((resolve) => {
    let child = null
    for (let n = 1; n < 12 && !child; n++) { const w = window.open('', 'orgtree-popout-' + n); if (w && w.document.querySelector('.popout-mount')) child = w }
    const button = child && [...child.document.querySelectorAll('.invitecard')].pop()
    if (!button) return resolve({ error: child ? 'no card in the window' : 'no popout window' })
    button.click()
    setTimeout(() => {
      const at = (d) => /Join secure mail hub/.test(d.querySelector('[role="dialog"]')?.textContent ?? '')
      resolve({ there: at(child.document), here: at(document) })
    }, 1500)
  }))
  for (const w of BrowserWindow.getAllWindows()) {
    const image = await w.webContents.capturePage().catch(() => null)
    if (image) fs.writeFileSync(require('node:path').join(process.env.RIG_DESKTOP_OUT, `04-window-${w.id}.png`), image.toPNG())
  }
  return { before, code, org, connectionsBefore, after, popout }
}

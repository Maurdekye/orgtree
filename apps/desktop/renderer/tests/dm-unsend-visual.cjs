// Page script for dm-unsend-visual.mjs (Session 0 offscreen Electron capture).
'use strict'

module.exports = async (page) => {
  const v = { shots: [], menu: {} }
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
  const openChat = async (name) => {
    await page.click(`.dm-row[data-dm-chat="${name}"]`)
    await until(`chat ${name}`, async () =>
      (await page.eval(() => document.querySelector('.dm-head')?.getAttribute('data-dm-peer') ?? null)) === name)
  }
  const clickMenuText = async (want) => {
    const ok = await page.eval((label) => {
      const el = [...document.querySelectorAll('.ctxmenu [role="menuitem"]')]
        .find(e => (e.textContent || '').trim() === label)
      if (el) el.setAttribute('data-probe-pick', '1')
      return !!el
    }, want)
    if (!ok) throw new Error(`menu item not found: ${want}`)
    await page.click('[data-probe-pick="1"]')
    await page.eval(() => { for (const e of document.querySelectorAll('[data-probe-pick]')) e.removeAttribute('data-probe-pick') })
  }

  // 0. Open worker chat
  await page.resize('1440x1000')
  await page.waitFor('.dm-row')
  await page.cdp('Emulation.setFocusEmulationEnabled', { enabled: true })
  await page.eval(() => { window.dispatchEvent(new Event('focus')) })
  await openChat('worker')
  await page.waitFor('[data-dm-entry="u-rich"] .dm-bubble')
  await page.sleep(250)

  // 1. Pending bubbles with corner UndoIcon vs delivered bubble without it
  v.corners = await page.eval(() => {
    const pBubble = document.querySelector('[data-dm-entry="u-rich"] .dm-bubble')
    const pBtn = pBubble.querySelector('button.dm-retract')
    const dBubble = document.querySelector('[data-dm-entry="u-deliv"] .dm-bubble')
    const br = pBubble.getBoundingClientRect()
    const xr = pBtn.getBoundingClientRect()
    return {
      pendingTitle: pBtn.title,
      pendingAria: pBtn.getAttribute('aria-label'),
      pendingHasSvg: !!pBtn.querySelector('svg'),
      deliveredHasCorner: !!dBubble.querySelector('button.dm-retract'),
      top: Math.round((xr.top - br.top) * 10) / 10,
      right: Math.round((br.right - xr.right) * 10) / 10,
      width: Math.round(xr.width),
      height: Math.round(xr.height),
    }
  })
  await page.hover({ selector: '[data-dm-entry="u-rich"] .dm-bubble', scroll: true })
  await page.sleep(150)
  v.hover = await page.eval(() => [...document.querySelectorAll('[data-dm-entry="u-rich"] .dm-actions button')]
    .filter(b => b.getBoundingClientRect().width > 0).map(b => b.getAttribute('aria-label')))
  await shot('01-pending-bubble-and-corner-undo')

  // 2. Right-click bubble menu (dark + light)
  const inspectMenu = () => page.eval(() => {
    const menu = document.querySelector('.ctxmenu')
    const kids = [...menu.children]
    const items = [...menu.querySelectorAll('[role="menuitem"]')]
    const labels = items.map(i => (i.textContent || '').trim())
    const last = items[items.length - 1]
    return {
      labels,
      lastLabel: labels[labels.length - 1],
      hasRetract: labels.some(l => /retract/i.test(l)),
      danger: last.classList.contains('danger'),
      hasIcon: !!last.querySelector('.ctxmenu-icon svg'),
      precededBySep: kids[kids.length - 2]?.getAttribute('role') === 'separator',
    }
  })
  await page.rightClick('[data-dm-entry="u-rich"] .dm-bubble')
  await page.waitFor('.ctxmenu [role="menuitem"]')
  await page.sleep(150)
  v.menu.dark = await inspectMenu()
  await shot('02-bubble-menu-unsend-dark')
  await page.press('Escape')
  await page.sleep(150)

  await page.eval(() => window.__dm.theme('light'))
  await page.sleep(250)
  await page.rightClick('[data-dm-entry="u-rich"] .dm-bubble')
  await page.waitFor('.ctxmenu [role="menuitem"]')
  await page.sleep(150)
  v.menu.light = await inspectMenu()
  await shot('03-bubble-menu-unsend-light')
  await page.press('Escape')
  await page.eval(() => window.__dm.theme('charcoal'))
  await page.sleep(250)

  // 3. Type an existing draft, then Unsend u-rich -> exact rich restore overwrites draft
  await page.click('.dm-compose textarea')
  await page.type('Existing draft that must be overwritten')
  await page.sleep(150)
  await page.rightClick('[data-dm-entry="u-rich"] .dm-bubble')
  await page.waitFor('.ctxmenu [role="menuitem"]')
  await clickMenuText('Unsend')
  await until('u-rich unsent and restored', async () =>
    await page.eval(() => !document.querySelector('[data-dm-entry="u-rich"]')
      && (document.querySelector('.dm-compose textarea')?.value ?? '').includes('release checklist')))
  await page.sleep(250)
  v.restored = await page.eval(() => ({
    richGone: !document.querySelector('[data-dm-entry="u-rich"]'),
    draft: document.querySelector('.dm-compose textarea')?.value ?? '',
    chips: [...document.querySelectorAll('.dm-compose .attach-chip')].map(e => (e.textContent || '').replace(/\s*\d+\s*[KMG]?B.*$/i, '').trim()),
    replies: [...document.querySelectorAll('.dm-replybar-text')].map(e => (e.textContent || '').trim()),
    noticeArmed: !!document.querySelector('.cc-notice-toggle.armed'),
    toasts: window.__dm.toasts.slice(),
  }))
  await shot('04-restored-composer-overwriting-draft')

  // 4. Clear box (remove attachment, reply, text) -> Ctrl+Z unsends u-ctrlz silently -> then closed-window refusal on u-race
  await page.click('.dm-compose .attach-chip .chip-x')
  await page.click('.dm-replybar .chip-x')
  await page.click('.dm-compose textarea')
  await page.press('a', { modifiers: 2 })
  await page.press('Backspace')
  await page.sleep(150)
  await page.press('z', { modifiers: 2 })
  await until('u-ctrlz unsent via Ctrl+Z', async () =>
    await page.eval(() => !document.querySelector('[data-dm-entry="u-ctrlz"]')
      && (document.querySelector('.dm-compose textarea')?.value ?? '').includes('Ctrl+Z')))
  v.ctrlz = await page.eval(() => ({
    gone: !document.querySelector('[data-dm-entry="u-ctrlz"]'),
    draft: document.querySelector('.dm-compose textarea')?.value ?? '',
  }))

  // Replace box with draft, try menu Unsend on u-race -> refused 409, bubble + draft stay
  await page.click('.dm-compose textarea')
  await page.press('a', { modifiers: 2 })
  await page.press('Backspace')
  await page.type('Keep this draft on refusal')
  await page.sleep(150)
  await page.rightClick('[data-dm-entry="u-race"] .dm-bubble')
  await page.waitFor('.ctxmenu [role="menuitem"]')
  await clickMenuText('Unsend')
  await until('refusal toast', async () =>
    await page.eval(() => window.__dm.toasts.some(t => t.includes("Already read, so it can't be unsent"))))
  await page.sleep(200)
  v.refusal = await page.eval(() => ({
    stays: !!document.querySelector('[data-dm-entry="u-race"]'),
    draft: document.querySelector('.dm-compose textarea')?.value ?? '',
    toasts: window.__dm.toasts.slice(),
  }))
  await shot('05-ctrl-z-empty-box-and-refusal')

  // 5. Project chat (crew): waiting job has Unsend, held job does not
  await openChat('crew')
  await page.waitFor('[data-dm-entry="p-wait"] .dm-bubble')
  await page.sleep(200)
  const projBefore = await page.eval(() => ({
    waitingHasCorner: !!document.querySelector('[data-dm-entry="p-wait"] button.dm-retract'),
    heldHasCorner: !!document.querySelector('[data-dm-entry="p-held"] button.dm-retract'),
  }))
  await shot('06-project-waiting-job-unsend')
  await page.click('[data-dm-entry="p-wait"] button.dm-retract')
  await until('p-wait unsent', async () =>
    await page.eval(() => !document.querySelector('[data-dm-entry="p-wait"]')
      && (document.querySelector('.dm-compose textarea')?.value ?? '').includes('Waiting project queue job')))
  v.project = {
    ...projBefore,
    afterGone: await page.eval(() => !document.querySelector('[data-dm-entry="p-wait"]')),
    draft: await page.eval(() => document.querySelector('.dm-compose textarea')?.value ?? ''),
  }

  return v
}

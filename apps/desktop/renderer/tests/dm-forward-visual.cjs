// The page script of dm-forward-visual.mjs: forwarding in the user's chats (USER 2026-11-29 mb59e62f8fe56;
// rulings m350d24bf7543), walked in the rig's guarded offscreen window. Clicks, keys and text are CDP input to
// this window only; the "engine" is the driver's fake one.
'use strict'

module.exports = async (page) => {
  const v = { shots: [] }
  const shot = async (name) => { await page.screenshot(name); v.shots.push(name) }
  const calls = () => page.api('GET', '/__calls')
  const until = async (what, fn, timeout = 15000) => {
    const end = Date.now() + timeout
    for (;;) {
      const got = await fn()
      if (got) return got
      if (Date.now() > end) throw new Error(`timed out waiting for ${what}`)
      await page.sleep(150)
    }
  }
  const peer = () => page.eval(() => document.querySelector('.dm-head')?.getAttribute('data-dm-peer') ?? null)
  const openChat = async (name) => {
    await page.click(`.dm-row[data-dm-chat="${name}"]`)
    await until(`the chat of ${name}`, async () => (await peer()) === name)
  }
  /** the labels of the open menu, top level only */
  const menuLabels = () => page.eval(() => [...document.querySelectorAll('.ctxmenu [role="menuitem"]')]
    .filter(i => !i.closest('.ctxmenu-submenu')).map(i => (i.textContent || '').trim()))
  /** click the element matching `selector` whose text is `text` */
  const clickText = async (selector, text) => {
    const found = await page.eval(([sel, want]) => {
      const el = [...document.querySelectorAll(sel)].find(e => (e.textContent || '').trim() === want)
      if (el) el.setAttribute('data-probe-pick', '1')
      return !!el
    }, [selector, text])
    if (!found) throw new Error(`nothing matching ${selector} says ${text}`)
    await page.click('[data-probe-pick="1"]')
    await page.eval(() => { for (const e of document.querySelectorAll('[data-probe-pick]')) e.removeAttribute('data-probe-pick') })
  }
  /** Ctrl+click on a bubble's own text, as a hand does it */
  const ctrlClick = async (id) => {
    const c = await page.eval((key) => {
      const b = document.querySelector(`[data-dm-entry="${key}"] .dm-bubble`)
      b.scrollIntoView({ block: 'center' })
      const r = b.getBoundingClientRect()
      return { x: Math.round(r.left + 40), y: Math.round(r.top + 16) }
    }, id)
    await page.sleep(150)
    for (const type of ['mouseMoved', 'mousePressed', 'mouseReleased']) {
      await page.cdp('Input.dispatchMouseEvent', { type, x: c.x, y: c.y, modifiers: 2,
        ...(type === 'mouseMoved' ? {} : { button: 'left', clickCount: 1 }) })
    }
    await page.sleep(250)
  }

  // ---------------------------------------------------------------- 0. start
  await page.resize('1440x1000')
  await page.waitFor('.dm-row')
  await page.cdp('Emulation.setFocusEmulationEnabled', { enabled: true })
  await page.eval(() => { window.dispatchEvent(new Event('focus')) })
  await openChat('worker')
  await page.waitFor('[data-dm-entry="w1"] .dm-bubble')

  // ------------------------------------------------ 1. a bubble's menu and hover actions
  await page.rightClick('[data-dm-entry="w5"] .dm-bubble')
  await page.waitFor('.ctxmenu [role="menuitem"]')
  v.menu = await menuLabels()
  await shot('01-bubble-menu-forward-and-select')
  await page.press('Escape')
  await page.sleep(200)
  await page.hover({ selector: '[data-dm-entry="w4"] .dm-bubble', scroll: true })
  v.hover = await page.eval(() => [...document.querySelectorAll('[data-dm-entry="w4"] .dm-actions button')]
    .filter(b => b.getBoundingClientRect().width > 0).map(b => b.getAttribute('aria-label')))
  await shot('02-hover-reply-forward-copy')

  // ------------------------------------------------ 2. Select, Ctrl+click and the selection bar
  await page.rightClick('[data-dm-entry="w4"] .dm-bubble')
  await page.waitFor('.ctxmenu [role="menuitem"]')
  await clickText('.ctxmenu [role="menuitem"]', 'Select')
  await page.waitFor('.dm-selbar')
  await ctrlClick('w1')
  await until('two selected messages', async () => (await page.eval(() => document.querySelectorAll('.dm-msg.sel').length)) === 2)
  v.bar = await page.eval(() => {
    const box = (e) => { const r = e.getBoundingClientRect(); return { x: Math.round(r.x), y: Math.round(r.y), w: Math.round(r.width), h: Math.round(r.height) } }
    const bar = document.querySelector('.dm-selbar')
    return {
      count: bar.querySelector('.dm-selbar-n').textContent, hint: bar.querySelector('.dm-selbar-hint').textContent,
      buttons: [...bar.querySelectorAll('button')].map(b => (b.textContent || '').trim() || b.getAttribute('aria-label')),
      selected: [...document.querySelectorAll('.dm-msg.sel')].map(m => m.dataset.dmEntry),
      box: box(bar), compose: box(document.querySelector('.dm-compose')), timeline: box(document.querySelector('.dm-timeline')),
      tint: getComputedStyle(document.querySelector('.dm-msg.sel')).backgroundColor,
      plain: getComputedStyle(document.querySelector('.dm-msg:not(.sel)')).backgroundColor,
    }
  })
  await page.eval(() => { document.querySelector('.dm-timeline').scrollTop = 0 })
  await page.sleep(200)
  await shot('03-two-selected-the-selection-bar')

  // ------------------------------------------------ 3a. New chat's agents list, the rows Forward to's must match
  // (USER 2026-11-30 mfad42ee7fd6e: Forward to's rows were taller)
  const rowHeights = (frame) => page.eval((sel) => [...document.querySelectorAll(sel + ' .tray-row')]
    .map(r => ({ id: r.dataset.dmPick, h: Math.round(r.getBoundingClientRect().height * 10) / 10 })), frame)
  await page.click('.dm-list-head .dm-new')
  await page.waitFor('.dm-newchat .tray-row')
  await page.sleep(400)
  v.newchatRows = await rowHeights('.dm-newchat')
  await shot('03b-new-chat-the-agents-list')
  await page.click('.dm-newchat .dm-newchat-close')
  await until('New chat to go back', async () => !(await page.eval(() => !!document.querySelector('.dm-newchat'))))

  // ------------------------------------------------ 3. Forward to
  await clickText('.dm-selbar button', 'Forward')
  await page.waitFor('.dm-forward')
  await page.waitFor('.dm-forward-warn')
  await page.click('.dm-forward .tray-row[data-dm-pick="solo"] .tray-main')
  await page.click('.dm-forward .tray-row[data-dm-pick="helper"] .tray-main')
  // the chat the messages are in: its row says why, and a press picks nothing
  await page.click('.dm-forward .tray-row[data-dm-pick="worker"] .tray-main')
  await page.click('.dm-forward-note')
  await page.type('Both of these are for the release notes.')
  await page.sleep(300)
  v.sweep = await page.eval(() => {
    const box = (e) => { const r = e.getBoundingClientRect(); return { x: Math.round(r.x), y: Math.round(r.y), w: Math.round(r.width), h: Math.round(r.height) } }
    const text = (e) => (e ? (e.textContent || '') : '').replace(/\s+/g, ' ').trim()
    const sweep = document.querySelector('.dm-forward'), send = sweep.querySelector('.dm-forward-send')
    const mark = getComputedStyle(sweep.querySelector('.tray-row[data-dm-picked] .tray-main'), '::after')
    return {
      label: sweep.getAttribute('aria-label'), box: box(sweep), list: box(document.querySelector('.dm-list')),
      picked: [...sweep.querySelectorAll('.tray-row[data-dm-picked]')].map(r => r.dataset.dmPick),
      nopick: [...sweep.querySelectorAll('.tray-row[data-dm-nopick]')].map(r => r.dataset.dmPick),
      check: { width: parseFloat(mark.width) || 0, color: mark.borderRightColor },
      what: text(sweep.querySelector('.dm-forward-what')), warn: text(sweep.querySelector('.dm-forward-warn')),
      send: { text: text(send), disabled: send.disabled }, sendBox: box(send),
      foot: box(sweep.querySelector('.dm-forward-foot')), tray: box(sweep.querySelector('.tray')), note: box(sweep.querySelector('.dm-forward-note')),
    }
  })
  v.forwardRows = await rowHeights('.dm-forward')
  await shot('04-forward-to-two-chats-with-a-note')
  await page.click('.dm-forward-send')
  await until('the sweep to go back', async () => !(await page.eval(() => !!document.querySelector('.dm-forward'))))
  v.sent = await page.eval(() => ({ toasts: window.__dm.toasts.slice(), sweep: !!document.querySelector('.dm-forward'),
    selected: document.querySelectorAll('.dm-msg.sel').length }))
  // USER 2026-11-30 m3651f9ed3a31: the first chat picked opens, at the forward
  await until('the chat forwarded to to open', async () => (await page.eval(() => document.querySelector('.dm-head')?.getAttribute('data-dm-peer'))) === 'solo')
  await page.sleep(600)
  v.jump = await page.eval(() => ({ peer: document.querySelector('.dm-head')?.getAttribute('data-dm-peer') ?? null,
    flashed: [...document.querySelectorAll('.dm-msg.flash')].map(m => !!m.querySelector('.mail-forward')) }))
  await shot('04b-after-forward-the-chat-it-went-to')

  // ------------------------------------------------ 4. the forwarded card, where it went
  const card = () => page.eval(() => {
    const box = (e) => { const r = e.getBoundingClientRect(); return { x: Math.round(r.x), y: Math.round(r.y), w: Math.round(r.width), h: Math.round(r.height) } }
    const text = (e) => (e ? (e.textContent || '') : '').replace(/\s+/g, ' ').trim()
    const msg = [...document.querySelectorAll('.dm-msg')].find(m => m.querySelector('.mail-forward'))
    const bubble = msg.querySelector('.dm-bubble'), cards = [...msg.querySelectorAll('.mail-forward > .reply-preview')]
    const body = msg.querySelector('.mail-forward-text')
    return {
      label: text(msg.querySelector('.dm-kind-forward')),
      heads: cards.map(c => { const h = c.querySelector('.mail-forward-head'); return { text: text(h),
        sender: h.querySelector('[data-copy-agent-name]')?.getAttribute('data-copy-agent-name') ?? null, time: !!h.querySelector('time') } }),
      strong: text(body.querySelector('strong')),
      // a reference in the text is the live chip every reference is: something to press, not plain words
      ticket: [...body.querySelectorAll('a, button, [role="link"], [role="button"], [data-ref]')].some(e => /fix-export-title|Fix the export title/.test(e.textContent || '') || /fix-export-title/.test(e.outerHTML)),
      files: cards.map(c => [...c.querySelectorAll('.attach-row > *')].map(a => text(a).replace(/\s*\d+ KB$/, '') || a.querySelector('img')?.getAttribute('alt') || a.getAttribute('title') || '')),
      missing: text(msg.querySelector('.mail-forward-missing')), note: text(msg.querySelector('.mail-forward-note')),
      all: text(bubble), cards: cards.map(box), bubble: box(bubble),
      frame: getComputedStyle(cards[0]).backgroundColor,
      row: text(document.querySelector('.dm-row.sel .dm-row-prev')),
    }
  })
  await openChat('solo')
  await page.waitFor('.dm-msg .mail-forward')
  await page.sleep(400)
  v.card = { chat: await card() }
  await shot('05-the-forwarded-messages-as-cards-with-the-note')
  await page.eval(() => window.__dm.theme('light'))
  await page.sleep(350)
  v.card.light = await card()
  await shot('05b-light-forwarded-cards')
  await page.eval(() => window.__dm.theme('charcoal'))
  await page.sleep(300)

  // ------------------------------------------------ 5. a question is forwarded too, as text
  await openChat('lead')
  await page.waitFor('.dm-ask')
  await page.rightClick('.dm-ask .ask-message-kind')
  await page.waitFor('.ctxmenu [role="menuitem"]')
  v.ask = { menu: await menuLabels() }
  await shot('06-a-questions-menu')
  await clickText('.ctxmenu [role="menuitem"]', 'Forward…')
  await page.waitFor('.dm-forward')
  await until('the engine to be asked about the question', async () => (await calls()).filter(c => c.body?.forward_check).length === 2)
  v.ask.what = await page.eval(() => (document.querySelector('.dm-forward-what').textContent || '').replace(/\s+/g, ' ').trim())
  v.ask.forward = (await calls()).filter(c => c.body?.forward_check).pop().body.forward
  await page.click('.dm-forward .dm-newchat-close')
  await until('the sweep to go back', async () => !(await page.eval(() => !!document.querySelector('.dm-forward'))))

  // ------------------------------------------------ 6. the classic mailbox draws the same card
  await page.click('input[aria-label="Classic mailbox"]')
  await page.sleep(400)
  await page.eval(() => window.__dm.jump('fwd-2'))
  await page.waitFor('.mailer-read .mail-forward')
  await page.sleep(400)
  v.classic = await page.eval(() => {
    const text = (e) => (e ? (e.textContent || '') : '').replace(/\s+/g, ' ').trim()
    const pane = document.querySelector('.mailer-read')
    const row = [...document.querySelectorAll('.mailer-list .mail-preview-text')].map(text).find(t => /Both of these/.test(t)) ?? ''
    return { heads: pane.querySelectorAll('.mail-forward > .reply-preview').length, note: text(pane.querySelector('.mail-forward-note')),
      all: text(pane), row }
  })
  await shot('07-classic-mailbox-the-same-cards')
  return v
}

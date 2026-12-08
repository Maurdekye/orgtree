// Page walk script for reactions-visual.mjs (Session 0 muted offscreen Electron).
'use strict'

module.exports = async (page) => {
  const v = { shots: [] }
  const shot = async (name) => {
    await page.eval(() => new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r))))
    await page.sleep(80)
    await page.screenshot(name)
    v.shots.push(name)
  }
  const until = async (what, fn, timeout = 12000) => {
    const end = Date.now() + timeout
    for (;;) {
      const got = await fn()
      if (got) return got
      if (Date.now() > end) throw new Error(`timed out waiting for ${what}`)
      await page.sleep(100)
    }
  }

  // 1. User Chats (DmPanel) — dark theme
  await until('dm bubbles', () => page.eval(() => document.querySelectorAll('.dm-msg').length >= 2))
  await page.sleep(400)
  await shot('01-dm-dark')

  const dmGeom = await page.eval(() => {
    const inMsg = [...document.querySelectorAll('.dm-msg.in')].find(el => el.textContent.includes('Rebased'))
    const outMsg = [...document.querySelectorAll('.dm-msg.out')].find(el => el.textContent.includes('Looks great'))
    const firstAct = inMsg?.querySelector('.dm-actions button')
    return {
      firstActionLabel: firstAct?.getAttribute('aria-label') ?? null,
      inAlignedEnd: Boolean(inMsg?.querySelector('.reacts')?.classList.contains('reacts-end')),
      outAlignedEnd: Boolean(outMsg?.querySelector('.reacts')?.classList.contains('reacts-end')),
    }
  })

  // Open picker from [React] button, verify clamping & mouseLeave persistence
  await page.eval(() => {
    const inMsg = [...document.querySelectorAll('.dm-msg.in')].find(el => el.textContent.includes('Rebased'))
    inMsg?.querySelector('.dm-actions button[aria-label="React"]')?.click()
  })
  await until('reaction picker', () => page.eval(() => !!document.querySelector('.react-picker')))
  await page.sleep(250)
  const pickerRect = await page.eval(() => {
    const r = document.querySelector('.react-picker')?.getBoundingClientRect()
    return r ? { left: Math.round(r.left), top: Math.round(r.top), width: Math.round(r.width), height: Math.round(r.height) } : null
  })
  await shot('02-dm-picker-dark')

  // mouseLeave must NOT close picker
  await page.eval(() => {
    const p = document.querySelector('.react-picker')
    p?.dispatchEvent(new MouseEvent('mouseleave', { bubbles: false }))
  })
  await page.sleep(150)
  const pickerStaysOnMouseLeave = await page.eval(() => !!document.querySelector('.react-picker'))

  // Pick ❤️ from picker -> POST /api/orgs/acme/mail/m-in-1/reactions
  await page.eval(() => {
    const btn = [...document.querySelectorAll('.react-picker button.react-pick-btn')].find(b => b.textContent.includes('❤'))
    btn?.click()
  })
  await until('heart pill added', () => page.eval(() => {
    const inMsg = [...document.querySelectorAll('.dm-msg.in')].find(el => el.textContent.includes('Rebased'))
    return Boolean([...(inMsg?.querySelectorAll('.react-pill') ?? [])].some(p => p.textContent.includes('❤')))
  }))
  await page.sleep(250)

  // Right-click bubble to verify .ctxmenu-react-strip (7 quick emojis + "+")
  await page.rightClick({ selector: '.dm-msg.in .dm-bubble' })
  await until('context menu reaction strip', () => page.eval(() => !!document.querySelector('.ctxmenu .ctxmenu-react-strip')))
  await page.sleep(250)
  const ctxStripInfo = await page.eval(() => ({
    quickCount: document.querySelectorAll('.ctxmenu .ctxmenu-react-strip button.ctxmenu-react-btn').length,
    moreCount: document.querySelectorAll('.ctxmenu .ctxmenu-react-strip button.ctxmenu-react-more').length,
  }))
  const ctxStripCount = ctxStripInfo.quickCount
  await shot('03-dm-ctxmenu-dark')

  // Click "+" in context menu to open searchable full .emoji-picker (dark)
  await page.eval(() => {
    document.querySelector('.ctxmenu .ctxmenu-react-strip button.ctxmenu-react-more')?.click()
  })
  await until('full emoji picker', () => page.eval(() => !!document.querySelector('.emoji-picker')))
  await page.sleep(250)
  const fullPickerDark = await page.eval(() => {
    const ep = document.querySelector('.emoji-picker')
    const r = ep?.getBoundingClientRect()
    const inp = ep?.querySelector('input[type="search"]')
    const recent = ep?.querySelector('[data-emoji-cat="recent"]')
    return {
      rect: r ? { left: Math.round(r.left), top: Math.round(r.top), width: Math.round(r.width), height: Math.round(r.height) } : null,
      focused: Boolean(inp && document.activeElement === inp),
      hasRecentHeart: Boolean(recent && recent.textContent?.includes('❤')),
      tabs: ep?.querySelectorAll('[role="tab"]').length ?? 0,
      tones: ep?.querySelectorAll('[role="radio"]').length ?? 0,
    }
  })
  await shot('03b-dm-emoji-picker-dark')

  // Select Medium skin tone + search "thumbs" -> verify 👍🏽 renders and reacts cleanly
  await page.eval(() => {
    const ep = document.querySelector('.emoji-picker')
    ep?.querySelector('[role="radio"][data-tone="3"]')?.click()
  })
  await page.sleep(100)
  await page.eval(() => {
    const inp = document.querySelector('.emoji-picker input[type="search"]')
    if (inp) {
      const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set
      setter.call(inp, 'thumbs')
      inp.dispatchEvent(new Event('input', { bubbles: true }))
    }
  })
  await page.sleep(150)
  const fullPickerSearch = await page.eval(() => {
    const cells = [...document.querySelectorAll('.emoji-picker button.ep-cell')].map(c => c.textContent)
    return { count: cells.length, hasTonedThumbs: cells.includes('👍🏽') }
  })
  await shot('03c-dm-emoji-search-dark')
  await page.press('Escape')
  await page.sleep(200)

  // Passive SSE/poll reaction update on outgoing bubble without unread/toast
  await page.eval(async () => {
    await fetch('/api/probe-inject-passive', { method: 'POST' })
    window.reactionsProbe.reload()
  })
  await until('passive eyes pill', () => page.eval(() => {
    const outMsg = [...document.querySelectorAll('.dm-msg.out')].find(el => el.textContent.includes('Looks great'))
    return Boolean([...(outMsg?.querySelectorAll('.react-pill') ?? [])].some(p => p.textContent.includes('👀')))
  }))
  await page.sleep(250)
  const toastCount = await page.eval(() => window.reactionsProbe.toasts().length)
  v.dm = {
    ...dmGeom,
    pickerRect,
    pickerStaysOnMouseLeave,
    ctxStripCount,
    ctxMoreCount: ctxStripInfo.moreCount,
    fullPickerDark,
    fullPickerSearch,
    afterAddHasHeart: true,
    passiveUpdateAddedEyes: true,
    toastCount,
  }

  // Light theme DmPanel + full .emoji-picker via .react-picker "+" button
  await page.eval(() => window.reactionsProbe.show('dm', 'light'))
  await page.sleep(350)
  await shot('04-dm-light')
  await page.eval(() => {
    const inMsg = [...document.querySelectorAll('.dm-msg.in')].find(el => el.textContent.includes('Rebased'))
    inMsg?.querySelector('.dm-actions button[aria-label="React"]')?.click()
  })
  await until('light reaction picker', () => page.eval(() => !!document.querySelector('.react-picker button.react-pick-more')))
  await page.eval(() => document.querySelector('.react-picker button.react-pick-more')?.click())
  await until('light full emoji picker', () => page.eval(() => !!document.querySelector('.emoji-picker')))
  await page.sleep(250)
  await shot('04b-dm-emoji-picker-light')
  await page.press('Escape')
  await page.sleep(150)

  // 2. Classic Mailbox (MailRowView compact pills + MailReadPane interactive [+])
  await page.eval(() => window.reactionsProbe.show('classic', 'dark'))
  await until('classic mail rows', () => page.eval(() => document.querySelectorAll('.mailrow').length >= 1))
  await page.eval(() => document.querySelector('.mailrow')?.click())
  await until('classic read pane reactions', () => page.eval(() => !!document.querySelector('.mail-read-reactions button.react-add')))
  await page.sleep(300)
  await shot('05-classic-dark')
  v.classic = await page.eval(() => ({
    rowHasCompactPills: Boolean(document.querySelector('.mail-row-reactions .react-pill.readonly')),
    readPaneHasAdd: Boolean(document.querySelector('.mail-read-reactions button.react-add')),
  }))

  // 3. Org Mailbox (read-only local + external attribution, Q5-A)
  await page.eval(() => window.reactionsProbe.show('orginbox', 'dark'))
  await until('org inbox row', () => page.eval(() => document.querySelectorAll('.mailrow').length >= 1))
  await page.eval(() => document.querySelector('.mailrow')?.click())
  await until('org inbox read pane pills', () => page.eval(() => document.querySelectorAll('.mail-read-reactions .react-pill.readonly').length >= 2))
  await page.sleep(300)
  await shot('06-orginbox-readonly-dark')
  v.orginbox = await page.eval(() => {
    const pills = [...document.querySelectorAll('.mail-read-reactions .react-pill.readonly')]
    return {
      readOnlyPillCount: pills.length,
      buttonCount: document.querySelectorAll('.mail-read-reactions button').length,
      tooltips: pills.map(p => p.getAttribute('title') || '').join(' | '),
    }
  })

  // 4. Organization Settings > Policies > Message reactions (dark + light + autosave)
  await page.eval(() => window.reactionsProbe.show('policies', 'dark'))
  await until('policies select', () => page.eval(() => !!document.querySelector('#org-settings-panel-policies select[aria-label="Reactions wake agents"]')))
  await page.sleep(300)
  await shot('07-policies-dark')

  const policiesInfo = await page.eval(() => {
    const sel = document.querySelector('#org-settings-panel-policies select[aria-label="Reactions wake agents"]')
    return {
      initialValue: sel?.value ?? null,
      options: [...(sel?.options ?? [])].map(o => [o.value, o.textContent]),
    }
  })
  // Change to Always wake and wait for autosave via native HTMLSelectElement value setter (React controlled select)
  await page.eval(() => {
    const sel = document.querySelector('#org-settings-panel-policies select[aria-label="Reactions wake agents"]')
    if (sel) {
      const setter = Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, 'value').set
      setter.call(sel, 'always')
      sel.dispatchEvent(new Event('change', { bubbles: true }))
    }
  })
  await until('policies autosave', async () => {
    const st = await page.eval(async () => (await fetch('/api/probe-state')).json())
    return st?.reaction_wake === 'always'
  }, 8000)
  v.policies = policiesInfo

  // Light theme Policies
  await page.eval(() => window.reactionsProbe.show('policies', 'light'))
  await page.sleep(350)
  await shot('08-policies-light')
  v.lightCaptured = await page.eval(() => document.documentElement.classList.contains('contrast-light'))

  return v
}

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
  const measureBoxColor = async (rect) => {
    if (!rect || rect.width <= 0 || rect.height <= 0) return null
    const img = await page.win.webContents.capturePage()
    const size = img.getSize()
    const bmp = img.toBitmap()
    const vw = await page.eval(() => window.innerWidth)
    const scale = vw > 0 ? size.width / vw : 1
    const x0 = Math.max(0, Math.floor(rect.left * scale))
    const y0 = Math.max(0, Math.floor(rect.top * scale))
    const x1 = Math.min(size.width, Math.ceil((rect.left + rect.width) * scale))
    const y1 = Math.min(size.height, Math.ceil((rect.top + rect.height) * scale))
    let total = 0, colorful = 0, red = 0, aqua = 0, yellow = 0
    let aqua2x2 = 0, red2x2 = 0, yellow2x2 = 0
    const pxAt = (x, y) => {
      const off = (y * size.width + x) * 4
      return [bmp[off + 2], bmp[off + 1], bmp[off]]
    }
    const isRed = (r, g, b) => r >= 145 && r - g >= 55 && r - b >= 55
    const isAqua = (r, g, b) => b >= 120 && g >= 110 && b - r >= 45
    const isYellow = (r, g, b) => r >= 175 && g >= 140 && b <= 105
    for (let y = y0; y < y1; y++) {
      for (let x = x0; x < x1; x++) {
        const [r, g, b] = pxAt(x, y)
        total++
        const ch = Math.max(r, g, b) - Math.min(r, g, b)
        if (ch >= 45) colorful++
        if (isRed(r, g, b)) red++
        if (isAqua(r, g, b)) aqua++
        if (isYellow(r, g, b)) yellow++
        if (x + 1 < x1 && y + 1 < y1) {
          const p1 = pxAt(x + 1, y), p2 = pxAt(x, y + 1), p3 = pxAt(x + 1, y + 1)
          if (isAqua(r, g, b) && isAqua(...p1) && isAqua(...p2) && isAqua(...p3)) aqua2x2++
          if (isRed(r, g, b) && isRed(...p1) && isRed(...p2) && isRed(...p3)) red2x2++
          if (isYellow(r, g, b) && isYellow(...p1) && isYellow(...p2) && isYellow(...p3)) yellow2x2++
        }
      }
    }
    return { total, colorful, red, aqua, yellow, aqua2x2, red2x2, yellow2x2 }
  }

  // 1. User Chats (DmPanel) — dark theme (no flags yet -> verify lazy font load)
  await until('dm bubbles', () => page.eval(() => document.querySelectorAll('.dm-msg').length >= 2))
  await page.sleep(400)
  const lazyBeforeFlags = await page.eval(async () => {
    const st = await fetch('/api/probe-state').then(r => r.json())
    const ff = [...document.fonts].find(f => f.family.replace(/['"]/g, '') === 'Twemoji Country Flags')
    const flagReqs = (st.fontRequests || []).filter(n => /TwemojiCountryFlags/i.test(n))
    return {
      declared: Boolean(ff),
      status: ff ? ff.status : null,
      unicodeRange: ff ? ff.unicodeRange : null,
      fontRequestsCount: flagReqs.length,
    }
  })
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

  // Clear search, switch to Flags tab, scroll Bahamas (🇧🇸) & Sark (🇨🇶) into view, hover Bahamas, measure real rendered pixels
  await page.eval(() => {
    const ep = document.querySelector('.emoji-picker')
    const inp = ep?.querySelector('input[type="search"]')
    if (inp) {
      const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set
      setter.call(inp, '')
      inp.dispatchEvent(new Event('input', { bubbles: true }))
    }
  })
  await page.sleep(100)
  await page.eval(() => {
    const tab = document.querySelector('.emoji-picker [role="tab"][aria-label="Flags"]')
    tab?.click()
  })
  await until('Bahamas flag cell', () => page.eval(() =>
    [...document.querySelectorAll('.emoji-picker [data-emoji-cat="flags"] button.ep-cell')].some(b => b.textContent === '🇧🇸'),
  ))
  await page.eval(async () => {
    const cells = [...document.querySelectorAll('.emoji-picker [data-emoji-cat="flags"] button.ep-cell')]
    const bs = cells.find(b => b.textContent === '🇧🇸')
    bs?.scrollIntoView({ block: 'center' })
    await document.fonts.ready
  })
  await page.sleep(300)
  // Hover Bahamas cell so footer renders "🇧🇸 flag: Bahamas"
  const bsHoverCenter = await page.eval(() => {
    const bs = [...document.querySelectorAll('.emoji-picker [data-emoji-cat="flags"] button.ep-cell')].find(b => b.textContent === '🇧🇸')
    if (!bs) return null
    const r = bs.getBoundingClientRect()
    return { x: r.left + r.width / 2, y: r.top + r.height / 2 }
  })
  if (bsHoverCenter) await page.mouse('mouseMoved', bsHoverCenter.x, bsHoverCenter.y)
  await page.sleep(200)
  await shot('03d-dm-emoji-flags-dark')

  const flagRectsDark = await page.eval(() => {
    const cells = [...document.querySelectorAll('.emoji-picker [data-emoji-cat="flags"] button.ep-cell')]
    const boxOf = (el) => {
      if (!el) return null
      const r = el.getBoundingClientRect()
      return { left: r.left, top: r.top, width: r.width, height: r.height }
    }
    const bs = cells.find(b => b.textContent === '🇧🇸')
    const cq = cells.find(b => b.textContent === '🇨🇶')
    const prev = document.querySelector('.emoji-picker .ep-prev-em')
    const prevName = document.querySelector('.emoji-picker .ep-prev-name')?.textContent || ''
    return { bs: boxOf(bs), cq: boxOf(cq), prev: boxOf(prev), prevName }
  })
  const bsCell = await measureBoxColor(flagRectsDark.bs)
  const cqCell = await measureBoxColor(flagRectsDark.cq)
  const footerPreview = await measureBoxColor(flagRectsDark.prev)

  // Scroll to subdivision flag (England 🏴󠁧󠁢󠁥󠁮󠁧󠁿) at the end of Flags and verify red cross pixels
  const engRect = await page.eval(async () => {
    const cells = [...document.querySelectorAll('.emoji-picker [data-emoji-cat="flags"] button.ep-cell')]
    const eng = cells.find(b => b.textContent === '🏴󠁧󠁢󠁥󠁮󠁧󠁿')
    eng?.scrollIntoView({ block: 'center' })
    await new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r)))
    if (!eng) return null
    const r = eng.getBoundingClientRect()
    return { left: r.left, top: r.top, width: r.width, height: r.height }
  })
  await page.sleep(150)
  const gbEngCell = await measureBoxColor(engRect)

  await page.press('Escape')
  await page.sleep(200)

  // Inject DM message with regional + subdivision flags + pirate flag control + 🇧🇸 reaction pill
  await page.eval(async () => {
    await fetch('/api/probe-inject-flags', { method: 'POST' })
    window.reactionsProbe.reload()
  })
  await until('flag DM bubble', () => page.eval(() =>
    [...document.querySelectorAll('.dm-msg.in')].some(el => el.textContent.includes('Flags check:')),
  ))
  await page.eval(async () => {
    const msg = [...document.querySelectorAll('.dm-msg.in')].find(el => el.textContent.includes('Flags check:'))
    msg?.scrollIntoView({ block: 'center' })
    await document.fonts.ready
  })
  await page.sleep(250)
  await shot('03e-dm-flag-message-dark')

  const msgFlagGeom = await page.eval(async () => {
    const st = await fetch('/api/probe-state').then(r => r.json())
    const ff = [...document.fonts].find(f => f.family.replace(/['"]/g, '') === 'Twemoji Country Flags')
    const flagReqs = (st.fontRequests || []).filter(n => /TwemojiCountryFlags/i.test(n))
    const msg = [...document.querySelectorAll('.dm-msg.in')].find(el => el.textContent.includes('Flags check:'))
    const bubble = msg?.querySelector('.dm-bubble')
    const pillEm = [...(msg?.querySelectorAll('.react-pill .react-emoji') || [])].find(el => el.textContent === '🇧🇸')
    const boxOf = (el) => {
      if (!el) return null
      const r = el.getBoundingClientRect()
      return { left: r.left, top: r.top, width: r.width, height: r.height }
    }
    const rangeRectOf = (startNeedle, endNeedle) => {
      if (!bubble) return null
      const w = document.createTreeWalker(bubble, NodeFilter.SHOW_TEXT)
      let n
      while ((n = w.nextNode())) {
        const txt = n.nodeValue || ''
        const s = txt.indexOf(startNeedle)
        const e = txt.indexOf(endNeedle, s >= 0 ? s : 0)
        if (s >= 0 && e >= 0) {
          const range = document.createRange()
          range.setStart(n, s)
          range.setEnd(n, e + endNeedle.length)
          const r = range.getBoundingClientRect()
          return { left: r.left, top: r.top, width: r.width, height: r.height }
        }
      }
      return null
    }
    const widthOf = (needle) => {
      const r = rangeRectOf(needle, needle)
      return r ? r.width : 0
    }
    const pirateW = widthOf('🏴‍☠️')
    const thumbsW = widthOf('👍')
    return {
      afterFlags: {
        declared: Boolean(ff),
        status: ff ? ff.status : null,
        fontRequestsCount: flagReqs.length,
      },
      flagsSpanRect: rangeRectOf('🇧🇸', '🏴󠁧󠁢󠁥󠁮󠁧󠁿'),
      pillRect: boxOf(pillEm),
      pirateControl: { pirateW, thumbsW, ratio: thumbsW > 0 ? Number((pirateW / thumbsW).toFixed(2)) : 99 },
    }
  })
  const reactionPill = await measureBoxColor(msgFlagGeom.pillRect)
  const messageBubble = await measureBoxColor(msgFlagGeom.flagsSpanRect)
  v.flags = {
    lazyBeforeFlags,
    afterFlags: msgFlagGeom.afterFlags,
    prevName: flagRectsDark.prevName,
    bsCell,
    cqCell,
    gbEngCell,
    footerPreview,
    reactionPill,
    messageBubble,
    pirateControl: msgFlagGeom.pirateControl,
  }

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
  await page.eval(async () => {
    document.querySelector('.emoji-picker [role="tab"][aria-label="Flags"]')?.click()
    await new Promise(r => setTimeout(r, 120))
    const bs = [...document.querySelectorAll('.emoji-picker [data-emoji-cat="flags"] button.ep-cell')].find(b => b.textContent === '🇧🇸')
    bs?.scrollIntoView({ block: 'center' })
    await document.fonts.ready
  })
  await page.sleep(200)
  const bsHoverLight = await page.eval(() => {
    const bs = [...document.querySelectorAll('.emoji-picker [data-emoji-cat="flags"] button.ep-cell')].find(b => b.textContent === '🇧🇸')
    if (!bs) return null
    const r = bs.getBoundingClientRect()
    return { x: r.left + r.width / 2, y: r.top + r.height / 2 }
  })
  if (bsHoverLight) await page.mouse('mouseMoved', bsHoverLight.x, bsHoverLight.y)
  await page.sleep(150)
  await shot('04c-dm-emoji-flags-light')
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

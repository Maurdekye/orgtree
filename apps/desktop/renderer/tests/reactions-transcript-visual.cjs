// Page walk script for reactions-transcript-visual.mjs (Session 0 muted offscreen Electron).
'use strict'

module.exports = async (page) => {
  const v = { shots: [] }
  const shot = async (name) => {
    await page.eval(() => new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r))))
    await page.sleep(100)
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

  const measureComparison = () => page.eval(() => {
    const cards = [...document.querySelectorAll('.turn-mail')]
    const ordinary = cards.find(c => !c.classList.contains('turn-mail-reaction'))
    const reactions = cards.filter(c => c.classList.contains('turn-mail-reaction'))
    const styleOf = (el) => {
      if (!el) return null
      const cs = getComputedStyle(el)
      const headStrong = el.querySelector('.turn-mail-head strong')
      const bodyP = el.querySelector('.event-body .event-prose, .turn-mail-reaction-body')
      return {
        classes: [...el.classList],
        borderLeftColor: cs.borderLeftColor,
        borderLeftWidth: cs.borderLeftWidth,
        borderTopColor: cs.borderTopColor,
        borderRadius: cs.borderRadius,
        paddingTop: cs.paddingTop,
        headKindStrong: headStrong ? headStrong.textContent : null,
        headStrongWeight: headStrong ? getComputedStyle(headStrong).fontWeight : null,
        hasOrangePill: Boolean(el.querySelector('.event-row-kind')),
        hasReplyPreview: Boolean(el.querySelector('.reply-preview')),
        hasTokens: Boolean(el.querySelector('.msg-tokens')),
        bodyText: bodyP ? bodyP.textContent.trim() : null,
        bodyFontSize: bodyP ? getComputedStyle(bodyP).fontSize : null,
      }
    }
    return {
      totalCards: cards.length,
      reactionCount: reactions.length,
      ordinary: styleOf(ordinary),
      reactions: reactions.map(styleOf),
      isLight: document.documentElement.classList.contains('contrast-light'),
    }
  })

  const measureDedup = () => page.eval(() => {
    const allReactions = [...document.querySelectorAll('.turn-mail-reaction')]
    const deliveredForM8 = allReactions.filter(el => !el.closest('.pendrow') && el.textContent.includes('Reacted 👀'))
    const pendingForM8 = allReactions.filter(el => Boolean(el.closest('.pendrow')) && el.textContent.includes('Reacted 👀'))
    const pendingQueued = allReactions.filter(el => Boolean(el.closest('.pendrow')) && el.textContent.includes('Reacted ✅'))
    const pendCard = pendingQueued[0] || null
    const pendHeadStrong = pendCard ? pendCard.querySelector('.turn-mail-head strong') : null
    return {
      totalReactionCards: allReactions.length,
      deliveredForM8: deliveredForM8.length,
      pendingForM8: pendingForM8.length,
      pendingQueued: pendingQueued.length,
      pendingHasOrangePill: pendCard ? Boolean(pendCard.querySelector('.event-row-kind')) : null,
      pendingHeadStrong: pendHeadStrong ? pendHeadStrong.textContent : null,
      pendingBorderLeftColor: pendCard ? getComputedStyle(pendCard).borderLeftColor : null,
      pendTagTexts: [...document.querySelectorAll('.pend-tag')].map(el => el.textContent.trim()),
      isLight: document.documentElement.classList.contains('contrast-light'),
    }
  })

  // 1. Comparison scene (ordinary message card + reaction card(s)) — Dark
  await until('comparison loaded', () => page.eval(() => {
    const m = document.querySelector('.msgs[data-scene-nid="coordinator-opus"][data-loaded="1"]')
    return Boolean(m && m.querySelectorAll('.turn-mail').length >= 2)
  }))
  await page.sleep(250)
  v.comparisonDark = await measureComparison()
  await shot('01-transcript-cards-dark')

  // 2. Comparison scene — Light
  await page.eval(() => window.rxTranscriptProbe.show('comparison', 'light'))
  await until('light theme', () => page.eval(() => document.documentElement.classList.contains('contrast-light')))
  await page.sleep(250)
  v.comparisonLight = await measureComparison()
  await shot('02-transcript-cards-light')

  // 3. Pending/delivering dedup scene — Dark
  await page.eval(() => window.rxTranscriptProbe.show('dedup', 'dark'))
  await until('dedup loaded', () => page.eval(() => {
    const m = document.querySelector('.msgs[data-scene-nid="dedup-check"][data-loaded="1"]')
    return Boolean(m && !document.documentElement.classList.contains('contrast-light') && m.querySelectorAll('.turn-mail-reaction').length >= 2)
  }))
  await page.sleep(250)
  v.dedupDark = await measureDedup()
  await shot('03-dedup-pending-dark')

  // 4. Pending/delivering dedup scene — Light
  await page.eval(() => window.rxTranscriptProbe.show('dedup', 'light'))
  await until('dedup light', () => page.eval(() => document.documentElement.classList.contains('contrast-light')))
  await page.sleep(250)
  v.dedupLight = await measureDedup()
  await shot('04-dedup-pending-light')

  return v
}

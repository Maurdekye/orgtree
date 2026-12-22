// The window half of tools/rig/proofs/received-media.mjs: the message with files received through a
// mail hub, in the agent's transcript and in the org inbox. Every player must have read its recording
// (a duration, no error) and every picture must have been decoded.
// args: { voice, media: [names], pictures: [names] }
module.exports = async (page, { args }) => {
  const look = root => page.eval(root => {
    const box = document.querySelector(root) ?? document
    return {
      players: [...box.querySelectorAll('.mediacard')].map(c => { const m = c.querySelector('audio,video')
        return { name: c.querySelector('.fc-name')?.title, note: c.querySelector('[role=status]')?.textContent ?? null, ready: m?.readyState ?? 0, error: m?.error?.code ?? null, duration: m ? Number(m.duration) || 0 : 0 } }),
      pictures: [...box.querySelectorAll('img.attach-thumb')].map(i => ({ name: i.alt, width: i.naturalWidth })),
    }
  }, root)
  const check = async (root, shot) => {
    await page.waitFor(root + ' .mediacard', { timeout: 30000 })
    const seen = {}
    // players load while on screen only: bring each into view
    for (const name of [...args.media, ...args.pictures]) {
      let found = null
      for (let n = 0; n < 30 && !found; n++) {
        await page.eval((root, name) => { const e = [...document.querySelectorAll(root + ' .mediacard, ' + root + ' img.attach-thumb')]
          .find(e => e.alt === name || e.querySelector?.('.fc-name')?.title === name); e?.scrollIntoView({ block: 'center' }) }, root, name)
        await page.sleep(200)
        const now = await look(root)
        found = now.players.find(p => p.name === name && (p.note || (p.ready >= 1 && p.duration > 1))) ?? now.pictures.find(p => p.name === name && p.width > 0) ?? null
      }
      seen[name] = found
    }
    await page.eval((root, name) => [...document.querySelectorAll(root + ' .mediacard')].find(e => e.querySelector('.fc-name')?.title === name)?.scrollIntoView({ block: 'start' }), root, args.voice)
    await page.sleep(800)
    await page.screenshot(shot)
    return seen
  }
  const bad = seen => Object.entries(seen).filter(([, v]) => !v || v.note || v.error).map(([k]) => k)
  await page.waitFor('.sq.orginbox', { timeout: 30000 })
  await page.click('.sq.orginbox')
  await page.waitFor('.mailer-list .mailrow', { timeout: 30000 })
  await page.click('.mailer-list .mailrow')
  const inbox = await check('.mailer-read', 'org-inbox')
  await page.press('Escape')
  await page.waitFor('[data-first-use-agent="rhea"]')
  await page.rightClick('[data-first-use-agent="rhea"]')
  await page.click({ selector: 'button.ctxmenu-item', text: 'Focus' })
  await page.sleep(1500)
  const transcript = await check('.msgs', 'transcript')
  const failed = { inbox: bad(inbox), transcript: bad(transcript) }
  if (failed.inbox.length || failed.transcript.length) throw new Error('not shown: ' + JSON.stringify({ failed, inbox, transcript }))
  return { inbox, transcript }
}

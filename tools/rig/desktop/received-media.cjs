// The window half of tools/rig/proofs/received-media.mjs: the message with files received through a
// mail hub, in the agent's transcript and in its Inbox tab. Every player must have read its recording
// (a duration, no error) and every picture must have been decoded.
// args: { voice, media: [names], pictures: [names] }
module.exports = async (page, { org, args }) => {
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
  const desk = async () => {
    await page.waitFor('[data-first-use-agent="rhea"]', { timeout: 30000 })
    await page.rightClick('[data-first-use-agent="rhea"]')
    await page.click({ selector: 'button.ctxmenu-item', text: 'Focus' })
    await page.sleep(1500)
  }
  await desk()
  const transcript = await check('.msgs', 'transcript')
  // bringing cards into view scrolls the desk itself too: start afresh
  await page.goto('/o/' + org)
  await desk()
  await page.click('.cc-tabs [data-tab="inbox"]')
  await page.waitFor('.desk-tabpanel .mailrow', { timeout: 30000 })
  await page.click('.desk-tabpanel .mailrow')
  const inbox = await check('.desk-tabpanel', 'agent-inbox')
  const failed = { transcript: bad(transcript), inbox: bad(inbox) }
  if (failed.inbox.length || failed.transcript.length) throw new Error('not shown: ' + JSON.stringify({ failed, inbox, transcript }))
  return { inbox, transcript }
}

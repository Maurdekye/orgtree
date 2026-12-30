// tools/rig/desktop/orgtree-invites.cjs: the window half of
// tools/rig/proofs/orgtree-invites.mjs (docs/rust-engine/orgtree-invites.md).
// The real renderer bundle, in two windows, one after the other (`args.part`).
//
// `other`: this desktop ("PC-SAM"), the computer that opens the files
//   01  Add a remote engine: "Choose invite file..." comes first
//   02  an *.org-invite: what it gives, before anything is connected
//   03  connected, with Open beside the organization
//   04  the list of organizations with both badges
//   05  an *.orgtree-invite for the same computer: "Upgrade to full access"
//   06  the list after it
//
// `host`: the hosting desktop ("PC-HOST")
//   07  App settings, Remote access: the computers with full access
//   08  an organization's settings: its computers, each with its badge
//   09  Create invite file, org access
//   10  the same, full access, before the owner confirmed
//   11  a key for a script
//
// Input is CDP only, in this window only (see desktop/remote-host.cjs).
'use strict'

const escapeRe = s => s.replace(/[.*+?^${}()|[\]\\]/g, c => '\\' + c)

const bridge = version => `
  (() => {
    const at = location.pathname
    const id = at.startsWith('/o/') ? { windowId: 'rig-org', kind: 'org', org: decodeURIComponent(at.slice(3)) } : { windowId: 'rig-homepage', kind: 'homepage' }
    const prefs = {}
    const firewall = window.__rigFirewall = { calls: [], answer: null }
    const prompt = what => new Promise(resolve => { firewall.calls.push(what); firewall.answer = result => { firewall.answer = null; resolve(result) } })
    window.__rigConfirms = []
    window.confirm = text => { window.__rigConfirms.push(String(text)); return true }
    window.orgtreeDesktop = {
      getAppVersion: async () => ${JSON.stringify(version)},
      getPreferences: async () => prefs,
      setPreferences: async (patch) => Object.assign(prefs, patch),
      onEvent: () => () => {},
      windowIdentity: id,
      getWindowIdentity: async () => id,
      requestOrg: async () => null,
      // App settings opens on Providers, which reads whether a sign-in is running: none is
      getProviderLoginStatus: async () => ({ phase: 'idle' }),
      onProviderLoginStatus: () => () => {},
      addRemoteAccessFirewallRule: (port, lan) => prompt({ add: [port, lan] }),
      removeRemoteAccessFirewallRule: () => prompt({ remove: true }),
    }
  })()`

module.exports = async (page, { args }) => {
  const sleep = page.sleep
  await page.cdp('Page.enable')
  await page.cdp('Page.addScriptToEvaluateOnNewDocument', { source: bridge(args.version) })
  const paint = () => page.eval(() => new Promise(done => requestAnimationFrame(() => requestAnimationFrame(() => done(true)))))
  const shot = async name => { await paint(); await sleep(200); return page.screenshot(name) }
  const card = name => `[data-copy-agent-name="${name}"]`
  const until = async (what, fn, timeout = 30000, ...rest) => {
    const end = Date.now() + timeout
    let last
    for (;;) {
      last = await page.eval(fn, ...rest)
      if (last) return last
      if (Date.now() > end) throw new Error(`timed out after ${timeout} ms waiting for ${what}`)
      await sleep(150)
    }
  }
  let missed = 0
  /** A step that must not end the script: what it found, or why it did not, with what the window showed instead. */
  const attempt = async (what, run) => {
    try { return await run() } catch (e) {
      const seen = await page.eval(() => (document.body.innerText || '').replace(/\s+\n/g, '\n').slice(-1500)).catch(() => null)
      page.log('missed', what, String(e.message), seen)
      await page.screenshot(`missed-${String(++missed).padStart(2, '0')}`).catch(() => {})
      return { error: String(e.message) }
    }
  }
  const tried = (what, fn, timeout, ...rest) => attempt(what, () => until(what, fn, timeout, ...rest))
  const text = selector => page.eval(s => { const e = document.querySelector(s); return e ? (e.innerText || '').replace(/\s+/g, ' ').trim() : null }, selector)
  const gone = (what, selector, timeout = 8000) => until(what, s => !document.querySelector(s), timeout, selector)
  /** a centred panel leaves on Escape; its own close button is the second way out */
  const closePanel = async (what, selector) => {
    await page.press('Escape')
    if (await gone(what, selector, 4000).catch(() => false)) return true
    await page.click('button[aria-label="close this window"]').catch(() => {})
    return gone(what, selector, 8000)
  }
  const menu = async (target, path) => {
    await page.rightClick(target)
    await page.waitFor('.ctxmenu[role="menu"]')
    for (let i = 0; i < path.length; i++) {
      const item = { selector: 'button.ctxmenu-item', text: `^${escapeRe(path[i])}( ▸)?$`, regex: true }
      if (i < path.length - 1) { await page.hover(item); await sleep(350) } else await page.click(item)
    }
  }
  const openAppSettings = tab => page.eval(t => { window.dispatchEvent(new window.CustomEvent('orgtree:open-app-settings', { detail: { tab: t } })); return true }, tab)
  const R = { part: args.part }

  /** The file as if it were picked: a file dialog can't be answered here. */
  const pick = file => page.eval(f => {
    const input = document.querySelector('input[type="file"][aria-label="Invite file"]')
    const picked = new DataTransfer()
    picked.items.add(new File([f.content], f.file_name, { type: 'application/json' }))
    input.files = picked.files
    input.dispatchEvent(new Event('change', { bubbles: true }))
    return true
  }, file)
  const said = selector => page.eval(s => [...document.querySelectorAll(s)].map(e => (e.innerText || '').replace(/\s+/g, ' ').trim()), selector)
  const button = (scope, label) => ({ selector: `${scope} button`, text: `^${escapeRe(label)}$`, regex: true })

  if (args.part === 'other') {
    await page.goto('/')
    await page.waitFor('.org-remote-add', { timeout: 40000 })
    await sleep(800)
    const open = async () => {
      await page.click('.org-remote-add')
      await page.waitFor('.remote-invite button')
    }
    R.first = await attempt('the dialog', async () => { await open(); return said('.remote-invite button') })
    await shot('01-add-a-remote-engine')
    R.org = await attempt('the org invite', async () => {
      await pick(args.org)
      await page.waitFor('.orgtree-invite[aria-label^="Connect to"]', { timeout: 15000 })
      return { text: await text('.orgtree-invite'), badge: await text('.orgtree-invite .access-badge') }
    })
    await shot('02-org-invite')
    R.connected = await attempt('to connect', async () => {
      await page.click(button('.orgtree-invite', 'Connect'))
      return until('its organization', () => { const e = document.querySelector('.orgtree-invite[aria-label="Connected"]'); const t = (e?.innerText || '').replace(/\s+/g, ' '); return /Far Lab/.test(t) ? t : null }, 60000)
    })
    await shot('03-connected')
    await page.click(button('.orgtree-invite', 'Done')).catch(() => {})
    await gone('the dialog to close', '.orgtree-invite').catch(() => {})
    await sleep(1200)
    R.badges = await said('.org-remote-head')
    R.widths = await page.eval(() => [...document.querySelectorAll('.org-remote-head .access-badge')].map(e => Math.round(e.getBoundingClientRect().width)))
    await shot('04-the-list-with-both-badges')
    R.full = await attempt('the full invite', async () => {
      await open()
      await pick(args.full)
      await page.waitFor(button('.orgtree-invite', 'Upgrade to full access'), { timeout: 15000 })
      return { text: await text('.orgtree-invite'), badge: await text('.orgtree-invite .access-badge') }
    })
    await shot('05-upgrade-to-full-access')
    R.raised = await attempt('to upgrade', async () => {
      await page.click(button('.orgtree-invite', 'Upgrade to full access'))
      return until('both organizations', () => { const e = document.querySelector('.orgtree-invite[aria-label="Connected"]'); const t = (e?.innerText || '').replace(/\s+/g, ' '); return /Far Lab/.test(t) && /Far Annex/.test(t) ? t : null }, 60000)
    })
    await page.click(button('.orgtree-invite', 'Done')).catch(() => {})
    await gone('the dialog to close', '.orgtree-invite').catch(() => {})
    await sleep(1200)
    R.after = await said('.org-remote-head')
    await shot('06-the-list-after-the-upgrade')
    return R
  }

  // =================================================================== the hosting desktop
  await page.goto('/o/far-lab')
  await page.waitFor(card('anna'), { timeout: 60000 })
  await sleep(1500)
  const pageOf = '#app-settings-panel-remoteaccess'
  R.settings = await attempt('App settings, Remote access', async () => {
    await openAppSettings('remoteaccess')
    await page.waitFor('#app-settings-tab-remoteaccess', { timeout: 30000 })
    await page.eval(() => { document.querySelector('#app-settings-tab-remoteaccess')?.scrollIntoView({ block: 'center', inline: 'center' }); return true })
    await page.click('#app-settings-tab-remoteaccess')
    await until('the computers with full access', s => [...document.querySelectorAll(`${s} .remote-computers`)].some(e => /PC-SAM/.test(e.textContent || '')), 30000, pageOf)
    await page.eval(s => { [...document.querySelectorAll(`${s} .set-group`)].find(g => /^Full access/.test((g.innerText || '').trim()))?.scrollIntoView({ block: 'start' }); return true }, pageOf)
    return said(`${pageOf} .remote-computers li`)
  })
  await shot('07-app-settings-full-access')
  R.key = await attempt('the key dialog', async () => {
    await page.eval(s => { [...document.querySelectorAll(`${s} button`)].find(b => /^Create key for a script/.test(b.textContent || ''))?.scrollIntoView({ block: 'center' }); return true }, pageOf)
    await sleep(300)
    await page.click(button(pageOf, 'Create key for a script...'))
    await page.waitFor('.script-key', { timeout: 10000 })
    return text('.script-key')
  })
  await shot('11-key-for-a-script')
  await page.click(button('.script-key', 'Cancel')).catch(() => {})
  await gone('the key dialog to close', '.script-key').catch(() => {})
  await attempt('App settings to close', () => closePanel('App settings to close', pageOf))
  const tab = '#org-settings-panel-mailserver'
  const switchOf = `${tab} input[aria-label="Let other computers open this organization"]`
  /** The whole group in view. It grows downward when the switch goes on, and a click does not scroll:
   *  a button below the fold would be clicked where nothing is. */
  const showGroup = async () => {
    await page.eval(s => { document.querySelector(s)?.closest('.set-group')?.scrollIntoView({ block: 'end' }); return true }, switchOf)
    await sleep(300)
  }
  const openConnections = async () => {
    await page.eval(org => { window.dispatchEvent(new window.CustomEvent('orgtree:open-settings-at', { detail: { scope: 'org', org, target: { tab: 'mailserver', field: '' } } })); return true }, args.org)
    await page.waitFor(switchOf, { timeout: 30000 })
    await showGroup()
    await sleep(300)
  }
  R.org = await attempt('the organization\'s settings', async () => {
    await openConnections()
    await until('the computers', s => /PC-SAM/.test(document.querySelector(`${s} .remote-computers`)?.textContent || ''), 30000, tab)
    await page.eval(s => { document.querySelector(`${s} .remote-computers`)?.closest('.set-group')?.scrollIntoView({ block: 'end' }); return true }, tab)
    return said(`${tab} .remote-computers li`)
  })
  await shot('08-the-organizations-computers')
  R.make = await attempt('Create invite file', async () => {
    await page.click(button(tab, 'Create invite file...'))
    await page.waitFor('.orgtree-invite[aria-label="Create invite file"]', { timeout: 10000 })
    return text('.orgtree-invite')
  })
  await shot('09-create-invite-file')
  R.makeFull = await attempt('full access', async () => {
    await page.click('.access-choice label:nth-child(2) input')
    await page.waitFor('.access-sure')
    return { text: await text('.orgtree-invite'), waits: await page.eval(() => document.querySelector('.orgtree-invite button.primary')?.disabled === true) }
  })
  await shot('10-create-invite-file-full-access')
  return R
}

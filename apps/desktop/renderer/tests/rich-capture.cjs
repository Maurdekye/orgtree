// Offscreen Electron for the rich-messages fixture (tests/rich-visual.tsx): dark and light, muted, every
// permission denied (clipboard included), http(s) blocked. Records the Windows session of this process and
// the renderer (both must be 0 in Session 0). Writes dark.png, light.png and capture.json under
// RICH_CAPTURE_ROOT (a new folder of the caller's own) and exits 1 when a check fails.
const { app, BrowserWindow, session } = require('electron')
const fs = require('node:fs')
const path = require('node:path')
const { execFileSync } = require('node:child_process')
const root = process.env.RICH_CAPTURE_ROOT
if (!root || !fs.existsSync(path.join(root, 'fixture.html'))) throw Error('RICH_CAPTURE_ROOT must hold the built fixture.html')
app.commandLine.appendSwitch('mute-audio')
app.setPath('userData', path.join(root, 'user-data'))
app.disableHardwareAcceleration()
const sessionOf = pid => { try { return Number(execFileSync('powershell', ['-NoProfile', '-NonInteractive', '-Command', `(Get-Process -Id ${pid}).SessionId`], { encoding: 'utf8', windowsHide: true }).trim()) } catch { return null } }
app.whenReady().then(async () => {
  const requests = []
  const s = session.defaultSession
  s.setPermissionRequestHandler((_w, _p, cb) => cb(false)); s.setPermissionCheckHandler(() => false)
  s.webRequest.onBeforeRequest((details, next) => {
    if (/^https?:/.test(details.url)) { requests.push(details.url); next({ cancel: true }) } else next({})
  })
  const win = new BrowserWindow({ width: 900, height: 980, show: false, useContentSize: true, paintWhenInitiallyHidden: true,
    webPreferences: { contextIsolation: true, sandbox: true, nodeIntegration: false, offscreen: true, backgroundThrottling: false } })
  win.webContents.setAudioMuted(true)
  const receipts = []
  let failed = false
  try {
    await win.loadFile(path.join(root, 'fixture.html'))
    await win.webContents.executeJavaScript(`new Promise((resolve,reject)=>{const until=performance.now()+8000;const timer=setInterval(()=>{
      if(document.body.dataset.ready==='true'){clearInterval(timer);resolve(true)}else if(performance.now()>until){clearInterval(timer);reject(Error('fixture timeout'))}},20)})`)
    for (const theme of ['dark', 'light']) {
      win.webContents.invalidate()
      const state = await win.webContents.executeJavaScript(`new Promise(resolve=>{
        document.documentElement.classList.toggle('contrast-light',${theme === 'light'});
        document.fonts.ready.then(()=>requestAnimationFrame(()=>requestAnimationFrame(()=>setTimeout(()=>{
          const q=s=>document.querySelector(s), cs=e=>e&&getComputedStyle(e);
          const probe=v=>{const p=document.createElement('span');p.style.color=v;q('.md').appendChild(p);const c=getComputedStyle(p).color;p.remove();return c};
          const callouts=[...document.querySelectorAll('.md .callout')].map(c=>[c.className,cs(c).borderLeftColor,cs(c).backgroundColor,(c.querySelector('.callout-h')||{}).textContent]);
          const seven=['red','orange','yellow','green','blue','purple','gray'].map(c=>cs(q('.md span.rx-'+c))?.color);
          const hl=q('.md mark.rx-hl:not(.rx-red)'), redHl=q('.md mark.rx-red.rx-hl'), big=q('.md .rx-big'), small=q('.md span.rx-small:not(.rx-gray)'), base=cs(q('.md p'));
          const checks={
            callouts: callouts.length===5 && new Set(callouts.map(c=>c[1])).size===5 && callouts.every(c=>c[2]!=='rgba(0, 0, 0, 0)'),
            titles: callouts.map(c=>c[3]).join('|')==='Deploy freeze|Tip|Note|Important|Irreversible',
            icons: document.querySelectorAll('.md .callout-h svg path').length===5,
            warningIsWarn: callouts[0] && callouts[0][1]===probe('var(--warn)'),
            highlight: !!hl && cs(hl).backgroundColor!=='rgba(0, 0, 0, 0)' && cs(hl).color===cs(hl.parentElement).color,
            redHighlight: !!redHl && cs(redHl).backgroundColor!==cs(hl).backgroundColor,
            sevenColours: seven.every(Boolean) && new Set(seven).size===7 && seven[3]===probe('var(--ok)') && seven[0]===probe('var(--bad)'),
            sizes: !!big && !!small && parseFloat(cs(big).fontSize)>parseFloat(base.fontSize)*1.2 && parseFloat(cs(small).fontSize)<parseFloat(base.fontSize)*0.9,
            lookAlikes: document.body.innerText.includes('a == b, x==y==z, [x]{.pink}') && document.body.innerText.includes('<mark>typed</mark>') && q('.md code')?.textContent==='main',
            noStyleAttr: document.querySelectorAll('.md [style]:not(.katex *):not(.katex)').length===0,
            mathStill: document.querySelectorAll('.md .katex').length===1,
            noMarker: !document.body.innerText.includes('[!')
          };
          resolve({checks,callouts,seven,background:getComputedStyle(document.body).backgroundColor,width:document.documentElement.scrollWidth,height:document.documentElement.scrollHeight});
        },250))))})`)
      const image = await win.webContents.capturePage()
      if (image.isEmpty()) throw Error('Empty image')
      fs.writeFileSync(path.join(root, theme + '.png'), image.toPNG())
      const failedChecks = Object.entries(state.checks).filter(([, ok]) => !ok).map(([k]) => k)
      if (failedChecks.length) failed = true
      receipts.push({ theme, failedChecks, ...state })
    }
    if (receipts[0].background === receipts[1].background) { failed = true; receipts.push({ error: 'identical themes' }) }
    if (requests.length) { failed = true; receipts.push({ error: 'network', requests }) }
    const sess = { main: sessionOf(process.pid), renderer: sessionOf(win.webContents.getOSProcessId()) }
    if (sess.main !== 0 || sess.renderer !== 0) failed = true
    fs.writeFileSync(path.join(root, 'capture.json'), JSON.stringify({ passed: !failed, session: sess, receipts }, null, 2))
    console.log(JSON.stringify({ passed: !failed, session: sess, failed: receipts.map(r => [r.theme, r.failedChecks]) }))
  } finally { win.destroy() }
  return failed
}).then(failed => app.exit(failed ? 1 : 0), error => { console.error(error.stack || error); app.exit(2) })

// Offscreen Electron for the rich-everywhere fixture (tests/rich-everywhere-visual.tsx; copy of rich-capture.cjs, its own checks): dark and light, muted, every
// permission denied (clipboard included), http(s) blocked. Records the Windows session of this process and
// the renderer (both must be 0 in Session 0). Writes dark.png, light.png and capture.json under
// RICHEVERY_CAPTURE_ROOT (a new folder of the caller's own) and exits 1 when a check fails.
const { app, BrowserWindow, session } = require('electron')
const fs = require('node:fs')
const path = require('node:path')
const { execFileSync } = require('node:child_process')
const root = process.env.RICHEVERY_CAPTURE_ROOT
if (!root || !fs.existsSync(path.join(root, 'fixture.html'))) throw Error('RICHEVERY_CAPTURE_ROOT must hold the built fixture.html')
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
          const q=s=>document.querySelector(s), cs=e=>e&&getComputedStyle(e), clear='rgba(0, 0, 0, 0)';
          const probe=v=>{const p=document.createElement('span');p.style.color=v;document.body.appendChild(p);const c=getComputedStyle(p).color;p.remove();return c};
          const sv=n=>q('[data-surface="'+n+'"]');
          const co=sv('transcript').querySelector('.callout'), thl=sv('transcript').querySelector('mark.rx-hl');
          const ohl=sv('question').querySelector('.ask-option-description mark.rx-hl'), ogreen=sv('question').querySelector('.ask-option-description .rx-green');
          const raw=t=>/\\[!|==|\\{\\.|\\]\\{/.test(t||'');
          const mail=sv('mailrow').querySelector('.mail-preview-text')?.textContent, mention=sv('mentionrow').querySelector('.mail-preview-text')?.textContent;
          const checks={
            transcriptCallout: !!co && cs(co).backgroundColor!==clear && cs(co).borderLeftColor===probe('var(--warn)'),
            transcriptHighlight: !!thl && cs(thl).backgroundColor!==clear,
            optionHighlight: !!ohl && !!thl && cs(ohl).backgroundColor===cs(thl).backgroundColor, // the theme's highlight, not the browser's yellow
            optionColour: !!ogreen && cs(ogreen).color===probe('var(--ok)'),
            mailPreviewPlain: !!mail && !raw(mail) && mail.startsWith('Deploys frozen: until Monday'),
            mentionPreviewPlain: !!mention && !raw(mention) && mention.includes('please check this'),
            mathStill: sv('transcript').querySelectorAll('.katex').length===1
          };
          resolve({checks,mail,mention,background:getComputedStyle(document.body).backgroundColor,width:document.documentElement.scrollWidth,height:document.documentElement.scrollHeight});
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

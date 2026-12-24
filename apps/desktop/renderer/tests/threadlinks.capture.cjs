// threadlinks.capture.cjs — pictures of threadlinks.visual.tsx, dark (charcoal) and light: the transcript with a
// threaded message and the open `@thread:` list.
//
//   electron threadlinks.capture.cjs <outdir with index.html from threadlinks-build.mjs>
//
// Session 0 only, hidden offscreen window, muted, no network, clipboard refused and stubbed, input by script to its
// own window. Writes transcript-{dark,light}.png, list-{dark,light}.png and receipt.json into <outdir>.
const { app, BrowserWindow, session, clipboard } = require('electron')
const fs = require('node:fs'), path = require('node:path'), assert = require('node:assert/strict'), { execFileSync } = require('node:child_process')
const out = path.resolve(process.argv[2])
const sid = pid => Number(execFileSync('powershell.exe', ['-NoProfile', '-Command', `(Get-Process -Id ${Number(pid)}).SessionId`], { encoding: 'utf8', windowsHide: true }).trim())
assert.equal(sid(process.pid), 0, 'Session 0 required before creating a window')
app.setPath('userData', out + '/profile-' + process.pid); app.setPath('sessionData', out + '/session-' + process.pid)
app.disableHardwareAcceleration(); app.commandLine.appendSwitch('mute-audio')
let clipboardCalls = 0
for (const k of Object.keys(clipboard)) if (typeof clipboard[k] === 'function') clipboard[k] = () => { clipboardCalls++; return k === 'availableFormats' ? [] : k === 'has' ? false : '' }
async function within(p, ms) { let timer; try { return await Promise.race([p, new Promise((_r, j) => { timer = setTimeout(() => j(Error('Capture deadline')), ms) })]) } finally { clearTimeout(timer) } }
app.whenReady().then(async () => {
  const ses = session.fromPartition('thread-links-' + process.pid)
  ses.setPermissionCheckHandler(() => false); ses.setPermissionRequestHandler((_w, _p, done) => done(false))
  ses.webRequest.onBeforeRequest((d, done) => done({ cancel: !/^(file:|data:|blob:|devtools:)/.test(d.url) }))
  const win = new BrowserWindow({ width: 900, height: 640, show: false, frame: false,
    webPreferences: { session: ses, offscreen: true, backgroundThrottling: false, nodeIntegration: false, sandbox: true, contextIsolation: true } })
  const wc = win.webContents, errors = []
  wc.setAudioMuted(true); wc.setWindowOpenHandler(() => ({ action: 'deny' }))
  for (const k of ['copy', 'cut', 'paste', 'pasteAndMatchStyle']) wc[k] = () => { throw Error('Clipboard denied') }
  wc.on('console-message', (_e, level, message) => { if (level >= 2) errors.push(message) })
  const js = s => wc.executeJavaScript(s)
  const wait = s => js(`new Promise((resolve,reject)=>{const end=Date.now()+10000;function check(){if(${s})return resolve();if(Date.now()>end)return reject(Error('Wait: '+${JSON.stringify(s)}));setTimeout(check,50)}check()})`)
  const paint = () => js('new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(()=>setTimeout(r,150))))')
  const shot = async name => { await paint(); fs.writeFileSync(path.join(out, name), (await wc.capturePage()).toPNG()) }
  try {
    await within(win.loadFile(out + '/index.html'), 20000)
    await wait("window.threadLinksVisual && document.querySelectorAll('.turn-mail [data-object-nav=\"thread\"]').length===1")
    await wait("document.querySelectorAll('.tchip [data-object-nav=\"thread\"]').length===1")
    const transcript = await js(`(()=>({cards:document.querySelectorAll('.turn-mail').length,
      mailLinks:[...document.querySelectorAll('.turn-mail [data-object-nav="thread"]')].map(e=>({id:e.getAttribute('data-object-id'),text:e.textContent,cls:e.className})),
      sentLinks:[...document.querySelectorAll('.tchip [data-object-nav="thread"]')].map(e=>({id:e.getAttribute('data-object-id'),text:e.textContent}))}))()`)
    assert.equal(transcript.cards, 2, 'two mail cards: one of the thread, one of the main conversation')
    assert.equal(transcript.mailLinks[0].text, 'auth-fix')
    for (const [contrast, name] of [['charcoal', 'dark'], ['light', 'light']]) { await js(`window.threadLinksVisual.apply(${JSON.stringify(contrast)})`); await shot(`transcript-${name}.png`) }
    // the message box: type `@thread:` as a person does (value, input, caret, key release)
    await js(`(()=>{const box=document.querySelector('[data-fixture="agent-desk"] textarea');if(!box)throw Error('no message box');
      Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype,'value').set.call(box,'Please continue in @thread:');
      box.dispatchEvent(new Event('input',{bubbles:true}));box.focus();box.setSelectionRange(box.value.length,box.value.length);
      box.dispatchEvent(new Event('select',{bubbles:true}));box.dispatchEvent(new KeyboardEvent('keyup',{key:'ArrowLeft',bubbles:true}))})()`)
    await wait("document.querySelectorAll('.agent-mentions .agent-mention-item.mention-thread').length>=5")
    // drawn bottom-up: the best entry sits nearest the box
    const list = await js(`[...document.querySelectorAll('.agent-mentions .agent-mention-item')].reverse().map(e=>e.querySelector('.mention-thread-name')?.textContent ?? e.textContent)`)
    assert.deepEqual(list.slice(0, 2), ['launch-plan', 'auth-fix'], 'the threads the agent written to handles come first, the newest first')
    for (const [contrast, name] of [['charcoal', 'dark'], ['light', 'light']]) { await js(`window.threadLinksVisual.apply(${JSON.stringify(contrast)})`); await shot(`list-${name}.png`) }
    const result = { status: 'PASS', pid: process.pid, sessionId: sid(process.pid), rendererPid: wc.getOSProcessId(), rendererSessionId: sid(wc.getOSProcessId()),
      muted: wc.isAudioMuted(), clipboardCalls, clipboardPermissionsDenied: true, shown: win.isVisible(), transcript, list, errors }
    fs.writeFileSync(out + '/receipt.json', JSON.stringify(result, null, 2))
    console.log(JSON.stringify({ status: result.status, sessionId: result.sessionId, muted: result.muted, list, errors: errors.length }))
    app.exit(0)
  } catch (e) { console.error(e); fs.writeFileSync(out + '/failure.json', JSON.stringify({ error: String(e), errors }, null, 2)); app.exit(1) }
}).catch(e => { console.error(e); app.exit(1) })

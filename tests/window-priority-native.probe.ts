// Real Electron, real sandboxed page processes, the app's own configureWindow, preload and window-priority.ts: what
// priority class does WINDOWS say each page process has? Run by window-priority-native.run.mjs in Session 0.
import { app, BrowserWindow, ipcMain } from 'electron'
import { createServer } from 'node:http'
import os from 'node:os'
import path from 'node:path'
import { configureWindow } from '../apps/desktop/main/windows'
import { PAGE_VISIBLE_CHANNEL, prioritySwitches, WindowPriority } from '../apps/desktop/main/window-priority'

app.setPath('userData', path.join(process.env.PROBE_OUT!, 'profile'))
app.commandLine.appendSwitch('mute-audio')
for (const sw of prioritySwitches(process.platform)) app.commandLine.appendSwitch(sw)
const P = os.constants.priority, sleep = (ms: number) => new Promise(r => setTimeout(r, ms))
const reports: Array<[number, unknown]> = []
const priority = new WindowPriority({ platform: process.platform, setPriority: (pid, level) => os.setPriority(pid, level === 'normal' ? P.PRIORITY_NORMAL : P.PRIORITY_BELOW_NORMAL) })
ipcMain.on(PAGE_VISIBLE_CHANNEL, (event, visible) => { if (!event.senderFrame) return; reports.push([event.sender.id, visible]); priority.pageVisible(event.sender.id, visible) })
ipcMain.on('desktop:window-identity-sync', event => { event.returnValue = null })
const word = (n: number) => n === P.PRIORITY_NORMAL ? 'normal' : n === P.PRIORITY_BELOW_NORMAL ? 'below' : n === P.PRIORITY_LOW ? 'idle' : String(n)
const steps: Array<{ step: string; got: string; want: string; ok: boolean }> = []
setTimeout(() => { console.log(JSON.stringify({ ok: false, error: 'timeout', steps })); app.exit(2) }, 90_000)

void app.whenReady().then(async () => {
  const server = createServer((_q, r) => { r.setHeader('Content-Type', 'text/html'); r.end('<!doctype html><title>p</title><body>page') })
  await new Promise<void>(r => server.listen(0, '127.0.0.1', r))
  const origin = `http://127.0.0.1:${(server.address() as { port: number }).port}`
  const window = new BrowserWindow({ width: 700, height: 500, show: false, webPreferences: { preload: process.env.PROBE_PRELOAD!, contextIsolation: true, sandbox: true,
    nodeIntegration: false, additionalArguments: [`--orgtree-ui-origin=${origin}`] } })
  let popout: BrowserWindow | undefined
  priority.track(window)
  configureWindow(window, () => origin, true, undefined, undefined, undefined, (_name, child) => { popout = child; priority.track(child) })
  const see = async (step: string, want: string, w = window) => {
    await sleep(1200)
    const got = word(os.getPriority(w.webContents.getOSProcessId()))
    steps.push({ step, got, want, ok: got === want })
  }
  await window.loadURL(origin + '/')
  await see('loaded, not shown yet', 'normal')
  window.showInactive(); await see('shown', 'normal')
  window.minimize(); await see('minimized', 'below')
  window.restore(); await see('restored', 'normal')
  window.minimize(); await see('minimized again', 'below')
  window.maximize(); await see('minimized to maximized', 'normal')
  window.hide(); await see('hidden', 'below')
  await window.loadURL('data:text/html,<title>the engine is stopped</title>'); await see('hidden, on a page without a report', 'below')
  window.showInactive(); await see('shown on that page', 'normal')
  await window.loadURL(origin + '/'); await see('back on the app page', 'normal')
  // covered: Chromium does not see it in Session 0, so the page's own report is made by hand
  await window.webContents.executeJavaScript('0'); priority.pageVisible(window.webContents.id, false); await see('page says covered', 'below')
  await window.loadURL('data:text/html,<title>the engine is stopped</title>'); await see('covered, then a page without a report', 'normal')
  await window.loadURL(origin + '/'); await see('app page again', 'normal')
  await window.webContents.executeJavaScript("void window.open('about:blank', 'orgtree-popout-1', 'width=400,height=300')", true)
  for (let i = 0; i < 40 && !popout; i++) await sleep(100)
  if (popout) {
    const same = popout.webContents.getOSProcessId() === window.webContents.getOSProcessId()
    steps.push({ step: 'the pop-out shares the process', got: String(same), want: 'true', ok: same })
    popout.showInactive(); window.minimize(); await see('main minimized, pop-out visible', 'normal')
    popout.minimize(); await see('both minimized', 'below')
    popout.restore(); await see('pop-out back', 'normal', popout)
    popout.destroy(); await see('pop-out closed, main minimized', 'below')
    window.restore(); await see('main back', 'normal')
  } else steps.push({ step: 'the pop-out opened', got: 'none', want: 'a window', ok: false })
  const reported = reports.some(([id, v]) => id === window.webContents.id && v === true)
  steps.push({ step: 'the real preload reports', got: String(reported), want: 'true', ok: reported })
  console.log(JSON.stringify({ ok: steps.every(s => s.ok), steps, reports: reports.map(r => r[1]) })); server.close(); app.exit(0)
}).catch(error => { console.log(JSON.stringify({ ok: false, error: String(error?.stack ?? error), steps })); app.exit(1) })

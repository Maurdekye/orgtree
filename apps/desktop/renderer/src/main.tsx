// MUST be the first import: its top-level code (window error/rejection
// listeners) must be live before anything else — including React itself —
// gets a chance to throw. See crashReporter.ts for why.
import { flushPendingReports } from './crashReporter'
// SECOND, and before React: the stall tooling's React-commit hook has to exist before react-dom loads (stallwatch.ts)
import './stallhook'
import React from 'react'
import ReactDOM from 'react-dom/client'
import './mobile'   // D-125: stamp html.mobile before first paint
import App from './App'
import CrashBoundary, { CrashTestRenderTrigger } from './CrashBoundary'
import { installFreezeLog } from './freezelog'
import { installStallWatch } from './stallwatch'
import { installStallFixture } from './stallfixture'
import FreezeLogPage, { isFreezeLogPath } from './FreezeLogPage'
import './styles.css'
// the v3 shell's own sheet, deliberately separate from styles.css and loaded
// after it so a shell rule can layer over a shared one (see shell.css)
import './shell.css'
import { startThemeSync } from './themes'
import { startContrastSync } from './contrast'
import { startFrameThemeSync } from './frametheme'
import { startAgentColorSync } from './agentcolors'
import { startEpicSync } from './epic/sync'
import { startHeldEvents } from './events/heldbus'
import { startStreamerMode } from './streamer'
import { installSelectKeys } from './selectkeys'
import { watchMainWindow } from './mainwindow'

// ⚠ THE WINDOW'S FIRST CAPTURE LISTENER, so before React and before every effect that listens on the window: an open
// dropdown list must be the first to see its own keys, wheel and presses (selectkeys.ts).
installSelectKeys(window)

// ⚠ FIRST, AND BEFORE EVERY OTHER `onEvent` SUBSCRIPTION IN THIS DOCUMENT.
// The preload sends `desktop:events-listening` from inside `onEvent`, so
// whichever subscription attaches first is what ends native's holding — and
// whatever native then sends reaches only the listeners that already exist.
// `startThemeSync` below would otherwise be that first listener, and it cares
// about `preferences` alone: the four held types would be delivered, on time
// and correctly, to a document whose consumers for them are React effects that
// have not run yet. This keeps them instead. See events/heldbus.ts.
startHeldEvents()
startStreamerMode()
watchMainWindow()

startThemeSync()
startContrastSync()
// after both: HTML presentation windows start from the applied colors
startFrameThemeSync()
startAgentColorSync()
// EPIC Mode (Settings › Developer's secret switch): off, this is one
// preference subscription and nothing else — see epic/sync.ts
startEpicSync()

flushPendingReports()

// /debug/freezes shows the freeze log instead of the app; every other path
// runs the app with the recorder installed (see freezelog.ts)
const freezePage = isFreezeLogPath()
if (!freezePage) installFreezeLog()
if (!freezePage) { installStallWatch(); installStallFixture() }

ReactDOM.createRoot(document.getElementById('root')!).render(
  <React.StrictMode>
    <CrashBoundary>
      <CrashTestRenderTrigger />
      {freezePage ? <FreezeLogPage /> : <App />}
    </CrashBoundary>
  </React.StrictMode>,
)

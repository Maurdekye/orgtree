// copyfailurenotice.tsx: said once after an update that has no copy of the
// database from before it (docs/rust-engine/backups.md, "The copy before an
// update"). Without the copy nobody can go back, and the Backups tab alone
// would say so to someone who has no reason to open it.
import { useEffect, useState } from 'react'
import { copyFailureSeen, getCopyFailure } from './backups'
import type { CopyFailure } from './backups'
import { openAppSettings } from './canvas/settingskit'
import { useRemoteHere } from './remotehere'

export function CopyFailureNotice() {
  const [failure, setFailure] = useState<CopyFailure | null>(null)
  // a window of an organization on another computer: its App settings are that computer's, without Backups
  const away = !!useRemoteHere()
  useEffect(() => {
    if (away) return
    let alive = true
    // again when the window is used: another window may have answered
    const ask = () => { getCopyFailure().then((r) => { if (alive) setFailure(r.copy_failed) }, () => {}) }
    ask()
    window.addEventListener('focus', ask)
    return () => { alive = false; window.removeEventListener('focus', ask) }
  }, [away])
  if (!failure || away) return null
  const done = () => { setFailure(null); void copyFailureSeen().catch(() => {}) }
  return <div className="popout-restart" role="status">
    <span>Orgtree was updated to {failure.for} without a copy of the database from before: {failure.why}. You can&apos;t go back to the earlier version. A backup now would help if something goes wrong.</span>
    <button onClick={() => { done(); openAppSettings('backups') }}>Open Backups</button>
    <button onClick={done}>Dismiss</button>
  </div>
}

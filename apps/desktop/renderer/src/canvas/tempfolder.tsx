// canvas/tempfolder.tsx — Org settings: the size of the organization's shared temp folder, and emptying it. It is the
// only temp folder with a button (USER 2026-12-31 m7880d88e610a); the others are emptied by their agents.
import { useEffect, useRef, useState } from 'react'
import { SetGroup, SetRow } from './settingskit'
import { ConfirmModal } from './modals'
import { formatDataBytes } from './desktopsettings'
import { emptySharedTemp, getSharedTemp, type SharedTemp } from '../api'
import type { ToastFn } from '../types'

const AGAIN_MS = 2000

export function SharedTempFolder({ slug, active, toast }: { slug: string; active: boolean; toast: ToastFn }) {
  const [size, setSize] = useState<SharedTemp | null>(null)
  const [asking, setAsking] = useState(false)
  const [busy, setBusy] = useState(false)
  const [round, setRound] = useState(0)
  const here = useRef(true)
  useEffect(() => { here.current = true; return () => { here.current = false } }, [])
  useEffect(() => {
    if (!active) return
    let alive = true
    let timer: ReturnType<typeof setTimeout> | undefined
    // a large folder is measured in the background: ask until the number is there
    const ask = () => getSharedTemp(slug).then((s) => {
      if (!alive) return
      setSize(s)
      if (s.bytes === null) timer = setTimeout(ask, AGAIN_MS)
    }, () => {}) // an older engine on another computer has none: nothing is shown
    void ask()
    return () => { alive = false; clearTimeout(timer) }
  }, [slug, active, round])
  if (!size || !('bytes' in size)) return null
  const shown = size.bytes === null ? 'Measuring…' : size.files ? `${formatDataBytes(size.bytes) || '0 B'} in ${size.files === 1 ? '1 file' : `${size.files.toLocaleString('en-US')} files`}` : 'Empty'
  const empty = async () => {
    setBusy(true)
    try {
      const r = await emptySharedTemp(slug)
      toast([`${r.at_least ? 'At least ' : ''}${formatDataBytes(r.freed) || '0 B'} deleted${r.left ? '. Files that are in use stayed.' : ''}`])
    } catch (e) { toast([`error: ${e instanceof Error ? e.message : String(e)}`]) }
    if (here.current) { setBusy(false); setRound((n) => n + 1) }
  }
  return <SetGroup title="Shared temp folder">
    <SetRow label="Temporary files" hint={`${shown}. Agents keep build caches, logs and the like here for each other. Only you empty it.`}>
      <button type="button" disabled={busy || !size.files} onClick={() => setAsking(true)}>{busy ? 'Emptying…' : 'Empty…'}</button>
    </SetRow>
    {asking && <ConfirmModal title="Empty the shared temp folder?" confirmLabel="Empty" close={() => setAsking(false)} onConfirm={() => { void empty() }}
      body={<><p>{size.bytes === null ? 'Everything' : formatDataBytes(size.bytes)} in <code data-streamer-field="path">{size.path}</code> is deleted. It cannot be brought back.</p>
        <p>Agents that use these files right now may fail, and build caches have to be made again. The temp folders of teams and agents are not touched.</p></>} />}
  </SetGroup>
}

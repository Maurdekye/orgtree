// canvas/backups.tsx — App settings → Backups: where backups go, how often,
// what is in them, and bringing one back (docs/rust-engine/backups.md).
//
// Built from the settings rows, the provider dialogs' frame and the shared
// confirmation. A restore never writes over the data in use: it fills a new
// folder, and the switch to it is the data location's own.
import { useCallback, useEffect, useRef, useState, type ReactNode } from 'react'
import { SetBlock, SetGroup, SetRow, SetToggle } from './settingskit'
import { ConfirmModal } from './modals'
import { ProviderDialog } from './providerdialog'
import { formatDataBytes } from './desktopsettings'
import { desktop } from '../desktop'
import { initiatingDocument, popoutNameForDocument } from '../windowlife'
import { actOnBackup, browseBackup, forgetLastAct, getBackups, getRecoveryKey, goBack, listBackups, putBackupPlace, putBackups, startBackup, stopBackup,
  type Backup, type BackupEntry, type BackupJob, type BackupStatus } from '../backups'
import type { ToastFn } from '../types'

const message = (e: unknown): string => e instanceof Error ? e.message : String(e)
const when = (iso: string): string => {
  const at = new Date(iso)
  return Number.isNaN(at.getTime()) ? iso : at.toLocaleString([], { dateStyle: 'medium', timeStyle: 'short' })
}
const files = (n: number): string => n === 1 ? '1 file' : `${n.toLocaleString('en-US')} files`
export const whole = (problems: number): string => problems ? `complete except for ${files(problems)}` : 'complete'
const startedBy = (by: string): string => by === 'schedule' ? '' : by === 'user' ? ' · started by you' : ` · started by ${by}`
const POLL_MS = 2000

/** What a running job does now, in the words of the tab. */
export function jobWords(job: BackupJob): string {
  const part = job.now?.part ?? ''
  const doing = part.startsWith('database') ? 'the database' : part === 'sign-ins' ? 'sign-ins and conversations'
    : part === 'settings' ? 'settings' : part.startsWith('org ') ? part.slice(4) : ''
  const counted = job.now?.files ? ` · ${files(job.now.files)}, ${formatDataBytes(job.now.bytes)}` : ''
  if (part === 'check') return 'Checking what was saved'
  if (part === 'test') return 'Starting the saved database as a test'
  if (job.kind === 'backup') return `Saving ${doing || 'your data'}${counted}`
  return ({ check: 'Checking a backup', delete: 'Deleting a backup', files: 'Copying files out', restore: 'Restoring', 'go-back': 'Preparing the version before' })[job.kind] + counted
}

async function pickFolder(from?: string | null): Promise<string | null> {
  return await desktop()?.pickFolder?.(from, popoutNameForDocument(initiatingDocument())) ?? null
}

/** Which organizations a backup has: all but the unticked ones. */
function OrgsDialog({ status, title, first, confirm, busy, close, onConfirm }: {
  status: BackupStatus; title: string; first: string[]; confirm: string; busy: boolean; close: () => void; onConfirm: (leftOut: string[]) => void
}) {
  const [out, setOut] = useState<string[]>(() => first.filter((id) => status.orgs.some((o) => o.uuid === id)))
  return <ProviderDialog title={title} busy={busy} close={close}>
    <ul className="backup-orgs" aria-label="Organizations">
      {status.orgs.map((o) => <li key={o.uuid}>
        <label className="portable-tick">
          <input type="checkbox" checked={!out.includes(o.uuid)} disabled={busy}
            onChange={(e) => setOut((was) => e.target.checked ? was.filter((id) => id !== o.uuid) : [...was, o.uuid])} />
          <span>{o.name}</span>
        </label>
        <span className="dim">{o.bytes === null ? 'measuring…' : formatDataBytes(o.bytes)}</span>
      </li>)}
    </ul>
    <p className="dim">Unticked: this organization's files and its agents' conversations with their CLIs are not saved.
      Its chats, tickets and settings always are, because the database is saved as a whole.</p>
    <div className="dataloc-actions">
      <button type="button" disabled={busy} onClick={close}>Cancel</button>
      <button type="button" className="primary" disabled={busy} onClick={() => onConfirm(out)}>{confirm}</button>
    </div>
  </ProviderDialog>
}

/** The recovery key, shown when it is made and on request. */
function KeyDialog({ value, earlier, isNew, close, toast }: { value: string; earlier: string[]; isNew: boolean; close: () => void; toast: ToastFn }) {
  return <ProviderDialog title="Recovery key" busy={false} close={close}>
    <SetRow label="Recovery key">
      <span className="chip mono" data-streamer-field="secret">{value}</span>
      <button type="button" onClick={() => { navigator.clipboard.writeText(value)
        .then(() => toast(['Recovery key copied'])).catch(() => toast(['error: copy is unavailable; select the text and copy it'])) }}>Copy</button>
    </SetRow>
    <p>Keep it somewhere else than on this computer, for example in a password manager. Backups are encrypted: if this
      computer is lost, nobody can open them without this key.</p>
    {earlier.length > 0 && <SetRow label="Earlier keys" hint="The backups in earlier folders still need them.">
      {earlier.map((k) => <span key={k} className="chip mono" data-streamer-field="secret">{k}</span>)}
    </SetRow>}
    <div className="dataloc-actions"><button type="button" className="primary" onClick={close}>{isNew ? 'I have saved it' : 'Close'}</button></div>
  </ProviderDialog>
}

function EnterKeyDialog({ folder, close, onKey }: { folder: string; close: () => void; onKey: (key: string, replace: boolean) => Promise<void> }) {
  const [text, setText] = useState('')
  const [other, setOther] = useState(false)
  const [error, setError] = useState('')
  const [busy, setBusy] = useState(false)
  const go = async () => {
    setBusy(true); setError('')
    try { await onKey(text, other) } catch (e) {
      // the key fits, but it is not the one in use here: the user decides
      if (/another recovery key/.test(message(e))) setOther(true); else setError(message(e))
      setBusy(false)
    }
  }
  return <ProviderDialog title="This folder already has backups" busy={busy} close={close}>
    <p>Enter the recovery key of the backups in <code data-streamer-field="path">{folder}</code>.</p>
    <input aria-label="Recovery key" className="mono" data-streamer-field="secret" value={text} disabled={busy} autoComplete="off" spellCheck={false}
      onChange={(e) => { setText(e.target.value); setOther(false) }} onKeyDown={(e) => { if (e.key === 'Enter' && text.trim() && !other) void go() }} />
    {other && <p className="ask-warn" role="alert">This is not the recovery key you have used until now. From now on, new backups go into this folder and need this key.
      The earlier backups still need the earlier key; Orgtree keeps it and shows both under Recovery key.</p>}
    {error && <p className="ask-warn" role="alert">{error}</p>}
    <div className="dataloc-actions">
      <button type="button" disabled={busy} onClick={close}>Cancel</button>
      <button type="button" className="primary" disabled={busy || !text.trim()} onClick={() => { void go() }}>{busy ? 'Opening…' : other ? 'Use this folder and its key' : 'Use this folder'}</button>
    </div>
  </ProviderDialog>
}

/** Look into a backup and tick what to copy out. */
function FilesDialog({ backup, close, copy }: { backup: Backup; close: () => void; copy: (paths: string[], to: string) => void }) {
  const [path, setPath] = useState('')
  const [entries, setEntries] = useState<BackupEntry[] | null>(null)
  const [picked, setPicked] = useState<string[]>([])
  const [error, setError] = useState('')
  useEffect(() => {
    let alive = true
    setEntries(null); setError('')
    browseBackup(backup.run, path).then((r) => { if (alive) setEntries(r.entries) }, (e) => { if (alive) setError(message(e)) })
    return () => { alive = false }
  }, [backup.run, path])
  const steps = path ? path.split('/') : []
  const full = (name: string) => path ? `${path}/${name}` : name
  const choose = async () => {
    try { const to = await pickFolder(); if (to) copy(picked, to) } catch (e) { setError(message(e)) }
  }
  return <ProviderDialog title="Copy files out" busy={false} close={close}>
    <p className="dim">From the backup of {when(backup.info.started)}. The files in use are not touched.</p>
    <nav className="backup-path" aria-label="Folder">
      <button type="button" className="linklike" onClick={() => setPath('')}>Data folder</button>
      {steps.map((s, i) => <span key={i}> / <button type="button" className="linklike" onClick={() => setPath(steps.slice(0, i + 1).join('/'))}>{s}</button></span>)}
    </nav>
    {error && <p className="ask-warn" role="alert">{error}</p>}
    {!entries && !error && <p className="dim" role="status">Reading the backup…</p>}
    {entries && <ul className="backup-files" aria-label="Files and folders">
      {entries.length === 0 && <li className="dim">Nothing here.</li>}
      {entries.map((e) => <li key={e.name}>
        <input type="checkbox" aria-label={`Copy ${e.name}`} checked={picked.includes(full(e.name))}
          onChange={(x) => setPicked((was) => x.target.checked ? [...was, full(e.name)] : was.filter((p) => p !== full(e.name)))} />
        {e.dir ? <button type="button" className="linklike" onClick={() => setPath(full(e.name))}>{e.name}/</button> : <span>{e.name}</span>}
        <span className="dim">{e.dir ? '' : formatDataBytes(e.size)}</span>
      </li>)}
    </ul>}
    <div className="dataloc-actions">
      <button type="button" onClick={close}>Cancel</button>
      <button type="button" className="primary" disabled={!picked.length} onClick={() => { void choose() }}>
        {picked.length ? `Copy ${picked.length} to a folder…` : 'Copy to a folder…'}</button>
    </div>
  </ProviderDialog>
}

/** One backup: what it holds and everything the user can do with it. */
function BackupDialog({ backup, status, busy, close, act, look }: {
  backup: Backup; status: BackupStatus; busy: boolean; close: () => void; look: () => void
  act: (what: 'check' | 'restore' | 'database' | 'delete') => void
}) {
  const i = backup.info
  const tested = status.tested?.run === backup.run && !status.tested.error
  const folders = !!desktop()?.pickFolder
  return <ProviderDialog title={`Backup of ${when(i.started)}`} busy={false} close={close}>
    <p>{files(i.files)}, {formatDataBytes(i.bytes)} · {whole(i.problem_count)}{tested ? ` · tested on ${when(status.tested!.at)}` : ''} · Orgtree {i.version}{startedBy(i.by)}</p>
    {i.left_out.length > 0 && <p className="dim">Without the files of {i.left_out.join(', ')}.</p>}
    {i.problem_count > 0 && <details>
      <summary>{files(i.problem_count)} could not be read</summary>
      <ul className="dataloc-unreadable-list">
        {i.problems.map((p) => <li key={p.path}><code data-streamer-field="path">{p.path.replace(/^data\//, '')}</code> <span className="dim">({p.why})</span></li>)}
      </ul>
    </details>}
    <SetRow label="Check" hint="Reads back everything that is stored and starts the saved database as a test. This can take hours.">
      <button type="button" disabled={busy} onClick={() => act('check')}>Check</button>
    </SetRow>
    {folders && <SetRow label="Single files and folders" hint="Copies them into a folder you choose.">
      <button type="button" disabled={busy} onClick={look}>Copy files out…</button>
    </SetRow>}
    {folders && <SetRow label="Everything" hint={`Into a new folder, while Orgtree keeps running. It needs about ${formatDataBytes(i.bytes)}. You then decide when to switch to it.`}>
      <button type="button" disabled={busy} onClick={() => act('restore')}>Restore everything…</button>
    </SetRow>}
    <SetRow label="The database alone" hint="Chats, tickets, agents and settings as they were. The files stay as they are now.">
      <button type="button" disabled={busy} onClick={() => act('database')}>Restore the database…</button>
    </SetRow>
    <SetRow label="Delete" hint="Frees only the space that no other backup needs.">
      <button type="button" disabled={busy} onClick={() => act('delete')}>Delete…</button>
    </SetRow>
  </ProviderDialog>
}

/** How the last check, copy or restore ended, until the user has seen it. */
function LastAct({ status, busy, seen, onSwitch }: { status: BackupStatus; busy: boolean; seen: () => void; onSwitch: (folder: string) => void }) {
  const last = status.last_act
  if (!last) return null
  const missing = last.result?.problems ?? []
  const what: ReactNode = last.error ? null
    : last.do === 'check' ? 'The backup is sound, and its database starts.'
      : last.do === 'files' ? <>{files(last.result?.files ?? 0)} copied to <code data-streamer-field="path">{last.to}</code>.</>
        : last.do === 'restore' ? <>The backup is restored and checked in <code data-streamer-field="path">{last.to}</code>. Orgtree still uses the data it had.</>
          : 'The database is ready. Quit Orgtree and open it again to use it. All organizations start stopped.'
  const failed = { check: 'The check found a problem', files: 'The files were not copied', restore: 'The restore stopped', 'restore-database': 'The database was not restored' }[last.do]
  return <div className="dataloc-report" role="status">
    <p>{last.error ? <><strong>{failed}:</strong> {last.error}{last.do === 'restore' && ' Restoring into the same folder again goes on where it stopped.'}</> : what}</p>
    {missing.length > 0 && <ul className="dataloc-unreadable-list" aria-label="Files that did not come back">
      {missing.map((p) => <li key={p.path}><code data-streamer-field="path">{p.path}</code> <span className="dim">({p.why})</span></li>)}
    </ul>}
    <div className="dataloc-report-actions">
      <button type="button" disabled={busy} onClick={seen}>{last.do === 'restore' && !last.error ? 'Not now' : 'OK'}</button>
      {last.do === 'restore' && !last.error && last.to && desktop()?.moveDataLocation &&
        <button type="button" className="primary" disabled={busy} onClick={() => onSwitch(last.to!)}>Switch to it…</button>}
    </div>
  </div>
}

type Open = { kind: 'now' | 'nightly' } | { kind: 'go-back'; hubOff: string | null } | { kind: 'key'; value: string; earlier: string[]; isNew: boolean } | { kind: 'enter-key'; folder: string }
  | { kind: 'backup' | 'files' | 'delete' | 'database'; backup: Backup } | { kind: 'restore'; backup: Backup; folder: string } | { kind: 'switch'; folder: string }

export function BackupsSettings({ toast, active }: { toast: ToastFn; active: boolean }) {
  const [status, setStatus] = useState<BackupStatus | null>(null)
  const [list, setList] = useState<Backup[] | null>(null)
  const [error, setError] = useState('')
  const [busy, setBusy] = useState(false)
  const [open, setOpen] = useState<Open | null>(null)
  const alive = useRef(true)
  useEffect(() => { alive.current = true; return () => { alive.current = false } }, [])

  const load = useCallback(() => getBackups().then((s) => { if (alive.current) setStatus(s) }, (e) => { if (alive.current) setError(message(e)) }), [])
  useEffect(() => { if (active) void load() }, [active, load])
  const running = !!status?.running
  useEffect(() => {
    if (!active || !running) return
    const t = setInterval(() => { void load() }, POLL_MS)
    return () => clearInterval(t)
  }, [active, running, load])
  // the list is read when the tab opens, and again after each job that can change it
  const reachable = !!status?.place?.reachable
  useEffect(() => {
    if (!active || !reachable || running) return
    let here = true
    listBackups().then((l) => { if (here) setList(l.backups) }, (e) => { if (here) setError(message(e)) })
    return () => { here = false }
  }, [active, reachable, running, status?.place?.path, status?.last_good?.run])

  const doing = async (what: () => Promise<void>) => {
    if (busy) return
    setBusy(true); setError('')
    // the reason stands in the tab, where an open dialog would hide it
    try { await what() } catch (e) { if (alive.current) { setError(message(e)); setOpen(null) } } finally { if (alive.current) setBusy(false) }
  }
  const save = (patch: Parameters<typeof putBackups>[0]) => doing(async () => { setStatus(await putBackups(patch)) })
  const use = async (folder: string, key?: string, replace?: boolean) => {
    const made = await putBackupPlace(folder, key, replace)
    setList(null)
    setOpen(made.recovery_key ? { kind: 'key', value: made.recovery_key, earlier: [], isNew: true } : null)
    await load()
  }
  const tryPlace = async (folder: string) => {
    // the engine refuses a folder that already has backups until it gets their key
    try { await use(folder) } catch (e) { if (/recovery key/.test(message(e))) setOpen({ kind: 'enter-key', folder }); else throw e }
  }
  const choosePlace = () => doing(async () => {
    const folder = await pickFolder(status?.place?.path ?? status?.suggested)
    if (folder) await tryPlace(folder)
  })
  /** starts something long: its end shows in `last_act`, also when this window is gone by then */
  const long = (backup: Backup, what: Parameters<typeof actOnBackup>[1]) => {
    setOpen(null); setError('')
    actOnBackup(backup.run, what).then(() => { if (what.do === 'delete') setList((l) => l?.filter((b) => b.run !== backup.run) ?? null) },
      (e) => { if (alive.current && what.do === 'delete') setError(message(e)) }).finally(() => { if (alive.current) void load() })
    setTimeout(() => { if (alive.current) void load() }, 300)
  }
  const chooseRestoreFolder = (backup: Backup) => doing(async () => {
    const picked = await pickFolder()
    if (!picked) return
    // a folder that Orgtree could not use later is refused now, not after hours
    const checked = await desktop()?.prepareRestoreFolder?.(picked)
    if (checked && !checked.ok) throw new Error(checked.error ?? 'Orgtree cannot use this folder.')
    setOpen({ kind: 'restore', backup, folder: checked?.folder ?? picked })
  })
  const switchTo = (folder: string) => doing(async () => {
    setOpen(null)
    const r = await desktop()?.moveDataLocation?.({ targetPath: folder, deletePrevious: false, restored: true })
    if (r && !r.ok && !r.cancelled) throw new Error(r.error ?? 'Orgtree could not switch to the restored data.')
  })

  if (!status) return <SetGroup title="Backups">{error ? <p className="ask-warn" role="alert">{error}</p> : <p className="dim" role="status">Loading…</p>}</SetGroup>
  const names = (ids: string[]) => status.orgs.filter((o) => ids.includes(o.uuid)).map((o) => o.name)
  const without = names(status.left_out)
  const good = status.last_good
  const copy = status.copies_before_update[0]
  const p = status.place
  return <>
    <SetGroup title="Backups">
      {error && <p className="ask-warn" role="alert">{error}</p>}
      <LastAct status={status} busy={busy} seen={() => { void doing(async () => { setStatus(await forgetLastAct()) }) }} onSwitch={(folder) => setOpen({ kind: 'switch', folder })} />
      {!p && <SetRow label="Place" field="backup-place"
        hint="Orgtree then saves everything there every night, encrypted, while you and your agents keep working. Choose another disk than the one with your data: you still have the backups if that disk fails.">
        {status.suggested && <button type="button" className="primary" disabled={busy} onClick={() => { void doing(() => tryPlace(status.suggested!)) }}>
          Use <span data-streamer-field="path">{status.suggested}</span></button>}
        {desktop()?.pickFolder && <button type="button" disabled={busy} onClick={() => { void choosePlace() }}>Choose a folder…</button>}
      </SetRow>}
      {p && <>
        <SetRow label="Last backup" field="backup-last" hint={status.running ? jobWords(status.running)
          : good ? `${when(good.at)} · ${formatDataBytes(good.stored)} new · ${whole(good.problem_count)}${startedBy(good.by)}` : 'None yet.'}>
          {status.running ? <button type="button" onClick={() => { void stopBackup().then(load, (e) => setError(message(e))) }}>Stop</button>
            : <button type="button" className="primary" disabled={busy || !p.reachable} onClick={() => setOpen({ kind: 'now' })}>Back up now…</button>}
        </SetRow>
        {status.running && <div className="dataloc-meter indeterminate" role="progressbar" aria-label={jobWords(status.running)}><div className="dataloc-meter-fill" /></div>}
        {status.warning && <SetBlock><p className="ask-warn" role="alert">{good ? `The last good backup is from ${when(good.at)}.` : 'No backup has been made yet.'}
          {status.error && ` The last try failed: ${status.error}.`}</p></SetBlock>}
        {!status.warning && status.error && <SetBlock><p className="dim">The last try failed: {status.error}. Orgtree tries again within an hour.</p></SetBlock>}
        {status.tested?.error && <SetBlock><p className="ask-warn" role="alert">The saved database did not pass its test on {when(status.tested.at)}: {status.tested.error}.</p></SetBlock>}
        {good?.nothing_deleted && <SetBlock><p className="ask-warn">Old backups are not deleted: {good.nothing_deleted}.</p></SetBlock>}
        <SetRow label="Place" field="backup-place" hint={<><span className="mono" data-streamer-field="path">{p.path}</span>{p.reachable
          ? p.free !== null && ` · ${formatDataBytes(p.free)} free` : ' · can\'t be reached now'}</>}>
          {desktop()?.pickFolder && <button type="button" disabled={busy || running} onClick={() => { void choosePlace() }}>Change…</button>}
        </SetRow>
        {p.same_disk && <SetBlock><p className="ask-warn">This is the disk with your data. If it fails, the backups are gone too.</p></SetBlock>}
        <SetToggle label="Back up every night" checked={status.nightly_on} disabled={busy} onChange={(nightly) => { void save({ nightly }) }}
          hint="If the computer was off at that time, the backup is made when Orgtree runs again." field="backup-nightly"
          action={<input type="time" aria-label="Time of the nightly backup" value={status.at} disabled={busy || !status.nightly_on}
            onChange={(e) => { if (e.target.value) void save({ at: e.target.value }) }} />} />
        <SetRow label="Organizations" field="backup-orgs" hint={without.length ? `Every night, without the files of ${without.join(', ')}.` : 'Every night with all of them.'}>
          <button type="button" disabled={busy} onClick={() => setOpen({ kind: 'nightly' })}>Choose…</button>
        </SetRow>
        <SetRow label="Keep" field="backup-keep" hint="Older ones are deleted. When less than a tenth of the disk is free, the oldest go first, but never the last two.">
          <Count label="Daily backups to keep" value={status.keep_daily} disabled={busy} save={(keep_daily) => save({ keep_daily })} /> daily
          <Count label="Weekly backups to keep" value={status.keep_weekly} disabled={busy} save={(keep_weekly) => save({ keep_weekly })} /> weekly
        </SetRow>
        {status.has_key && <SetRow label="Recovery key" field="backup-key" hint="Opens the backups on another computer. Keep it somewhere else than on this one.">
          <button type="button" disabled={busy} onClick={() => { void doing(async () => { const k = await getRecoveryKey(); setOpen({ kind: 'key', value: k.recovery_key, earlier: k.earlier ?? [], isNew: false }) }) }}>Show…</button>
        </SetRow>}
        <SetBlock label="Not in a backup" hint="Project folders outside Orgtree's data folder, and sign-ins and conversations that a CLI keeps in your own user folder (your default login). Also left out: the temp folders of agents, teams and organizations, logs, and folders that programs make again, such as node_modules." />
      </>}
    </SetGroup>
    {p && list && <SetGroup title="Saved backups">
      <SetBlock>{list.length === 0 ? <p className="dim">None yet.</p> : <ul className="remote-people remote-computers" aria-label="Saved backups">
        {list.map((b) => <li key={b.run}>
          <span className="remote-computer-text">{when(b.info.started)}<span className="dim"> · {formatDataBytes(b.info.stored)} new · {whole(b.info.problem_count)}
            {b.info.left_out.length > 0 && ` · without ${b.info.left_out.join(', ')}`}{status.tested?.run === b.run && !status.tested.error && ' · tested'}{startedBy(b.info.by)}</span>
            {b.bad && <span className="ask-warn"> Damaged: {b.bad}</span>}</span>
          <button type="button" aria-label={`Open the backup of ${when(b.info.started)}`} onClick={() => setOpen({ kind: 'backup', backup: b })}>Open…</button>
        </li>)}
      </ul>}</SetBlock>
    </SetGroup>}
    <SetGroup title="Before an update">
      <SetToggle label="Copy the database before an update changes it" checked={status.copy_before_update} disabled={busy}
        onChange={(copy_before_update) => { void save({ copy_before_update }) }} field="backup-before-update"
        hint="So that you can return to the version before. The first start after such an update takes a little longer. The last two copies are kept in the data folder." />
      {status.copy_failed && <SetBlock><p className="ask-warn">There is no copy from before the update to {status.copy_failed.for}: {status.copy_failed.why}.</p></SetBlock>}
      {copy && desktop()?.goBackAndQuit && <SetRow label="The version before the update" hint={`${copy.version ? `Orgtree ${copy.version} · ` : ''}the database from ${when(copy.at)} · ${formatDataBytes(copy.bytes)}`}>
        <button type="button" disabled={busy || running} onClick={() => { void doing(async () => { setOpen({ kind: 'go-back', hubOff: (await goBack()).hub_off ?? null }) }) }}>{busy ? 'Preparing…' : 'Go back…'}</button>
      </SetRow>}
    </SetGroup>

    {open?.kind === 'now' && <OrgsDialog status={status} title="Back up now" first={status.last_choice} confirm="Back up now" busy={busy} close={() => setOpen(null)}
      onConfirm={(out) => { void doing(async () => {
        const r = await startBackup(out)
        setOpen(null)
        if (r.already_running) toast([`A ${r.already_running.kind} is running already`])
        await load()
      }) }} />}
    {open?.kind === 'nightly' && <OrgsDialog status={status} title="Organizations in the nightly backup" first={status.left_out} confirm="Save" busy={busy} close={() => setOpen(null)}
      onConfirm={(left_out) => { void save({ left_out }).then(() => setOpen(null)) }} />}
    {open?.kind === 'key' && <KeyDialog value={open.value} earlier={open.earlier} isNew={open.isNew} toast={toast} close={() => setOpen(null)} />}
    {open?.kind === 'enter-key' && <EnterKeyDialog folder={open.folder} close={() => setOpen(null)} onKey={(key, replace) => use(open.folder, key, replace)} />}
    {open?.kind === 'files' && <FilesDialog backup={open.backup} close={() => setOpen(null)} copy={(paths, to) => long(open.backup, { do: 'files', paths, to })} />}
    {open?.kind === 'backup' && <BackupDialog backup={open.backup} status={status} busy={busy || running} close={() => setOpen(null)}
      look={() => setOpen({ kind: 'files', backup: open.backup })}
      act={(what) => what === 'check' ? long(open.backup, { do: 'check' }) : what === 'restore' ? void chooseRestoreFolder(open.backup) : setOpen({ kind: what, backup: open.backup })} />}
    {open?.kind === 'delete' && <ConfirmModal title={`Delete the backup of ${when(open.backup.info.started)}?`} body={<p>It cannot be brought back. The other backups stay whole.</p>}
      confirmLabel="Delete" close={() => setOpen(null)} onConfirm={() => long(open.backup, { do: 'delete' })} />}
    {open?.kind === 'restore' && <ConfirmModal form title="Restore everything?" confirmLabel="Restore" close={() => setOpen(null)}
      body={<><p>The backup of {when(open.backup.info.started)} goes into <code data-streamer-field="path">{open.folder}</code>. This can take a long time; you and your agents keep working.</p>
        <p>When it is done and checked, Orgtree asks whether to switch to it. Your data stays where it is.</p></>}
      onConfirm={() => long(open.backup, { do: 'restore', to: open.folder })} />}
    {open?.kind === 'database' && <ConfirmModal title="Restore the database?" confirmLabel="Restore" close={() => setOpen(null)}
      body={<><p>Chats, tickets, agents and settings go back to {when(open.backup.info.started)}. What happened since is missing then. The files of your agents stay as they are now.</p>
        <p>It takes effect when Orgtree starts the next time. All organizations start stopped, and the database that is in use now is kept beside it.</p></>}
      onConfirm={() => long(open.backup, { do: 'restore-database' })} />}
    {open?.kind === 'switch' && <ConfirmModal title="Switch to the restored data?" confirmLabel="Switch" close={() => setOpen(null)}
      body={<><p>Orgtree closes its windows, starts again with the data in <code data-streamer-field="path">{open.folder}</code> and opens your windows. What happened since the backup is missing there.</p>
        <p>All organizations start stopped, so that no agent acts on old mail. The data in use now stays; you can delete it later under Runtime › Data location.</p></>}
      onConfirm={() => { void switchTo(open.folder) }} />}
    {open?.kind === 'go-back' && copy && <ConfirmModal title={`Go back to ${copy.version ? `Orgtree ${copy.version}` : 'the version before'}?`} confirmLabel="Go back and quit" close={() => setOpen(null)}
      body={<><p>First download the installer{copy.version ? <> of <a href={`https://github.com/Maurdekye/orgtree/releases/tag/v${copy.version}`} target="_blank" rel="noopener noreferrer">Orgtree {copy.version}</a></> : ''}.
        Then go on here: Orgtree puts the database from {when(copy.at)} back and quits. Install that version before you open Orgtree again; this version would update the database once more.</p>
        <p>What happened since the update is missing then. All organizations start stopped. The database that is in use now is kept beside it for 30 days.</p>
        {open.hubOff && <p className="ask-warn" role="alert">The mail hub on this computer stays off in that version: {open.hubOff}. Otherwise, apps connected to it could lose newer messages.
          Its mail is safe, and the hub starts again by itself when you install a newer version of Orgtree.</p>}</>}
      onConfirm={() => { void doing(async () => { await desktop()?.goBackAndQuit?.(copy.version) }) }} />}
  </>
}

/** A number that is saved when the field is left. */
function Count({ label, value, disabled, save }: { label: string; value: number; disabled: boolean; save: (n: number) => Promise<void> }) {
  const [text, setText] = useState(String(value))
  useEffect(() => setText(String(value)), [value])
  const done = () => {
    const n = Number(text)
    if (text.trim() && Number.isInteger(n) && n >= 0 && n <= 365) { if (n !== value) void save(n) } else setText(String(value))
  }
  return <input type="number" min={0} max={365} aria-label={label} value={text} disabled={disabled} onChange={(e) => setText(e.target.value)}
    onBlur={done} onKeyDown={(e) => { if (e.key === 'Enter') done() }} />
}

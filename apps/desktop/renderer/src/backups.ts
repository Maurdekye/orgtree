// backups.ts — what the Backups tab asks of the engine
// (docs/rust-engine/backups.md). The user's own requests: agents have a tool
// that starts a backup and reads the state, and nothing else.
import { req } from './api'

export interface BackupJob {
  kind: 'backup' | 'check' | 'delete' | 'files' | 'restore' | 'go-back'
  run: string
  by: string
  started: string
  now: { part?: string; files?: number; bytes?: number } | null
}
export interface BackupOrg { uuid: string; slug: string; name: string; bytes: number | null }
export interface LastAct {
  do: 'check' | 'files' | 'restore' | 'restore-database'
  run: string
  at: string
  to?: string
  error?: string
  result?: { files?: number; problems?: { path: string; why: string }[] }
}
export interface BackupStatus {
  set_up: boolean
  running: BackupJob | null
  last_good: { at: string; run: string; stored: number; bytes: number; problem_count: number; by: string
    /** made by hand without an organization that the nightly one has */ partial?: boolean
    /** why old backups stay in this folder */ nothing_deleted?: string | null } | null
  failures: number
  error: string | null
  warning: boolean
  tested: { at: string; run: string; error: string | null } | null
  last_act: LastAct | null
  place: { path: string; reachable: boolean; free: number | null; total: number | null; same_disk: boolean } | null
  suggested: string | null
  nightly_on: boolean
  at: string
  keep_daily: number
  keep_weekly: number
  /** organizations whose files are left out, by uuid: every night, and as last chosen by hand */
  left_out: string[]
  last_choice: string[]
  orgs: BackupOrg[]
  has_key: boolean
  copy_before_update: boolean
  copies_before_update: { version: string | null; at: string; bytes: number }[]
  copy_failed: { at: string; for: string; why: string } | null
}
export interface BackupInfo {
  started: string
  by: string
  version: string
  files: number
  bytes: number
  stored: number
  orgs: string[]
  left_out: string[]
  problem_count: number
  problems: { path: string; why: string }[]
}
/** `bad`: what a check by hand found wrong with it */
export interface Backup { run: string; finished: string; info: BackupInfo; bad?: string | null }
export interface BackupEntry { name: string; dir: boolean; size: number; modified: string | null }

const AT = '/api/desktop/backups'
const send = <T,>(method: string, path: string, body?: unknown, timeoutMs?: number): Promise<T> =>
  req<T>(AT + path, { method, headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body ?? {}) }, timeoutMs)

export const getBackups = (): Promise<BackupStatus> => req(AT)
export const putBackups = (patch: Partial<Pick<BackupStatus,
  'at' | 'keep_daily' | 'keep_weekly' | 'left_out' | 'copy_before_update'>> & { nightly?: boolean }): Promise<BackupStatus> => send('PUT', '', patch)
export const putBackupPlace = (folder: string, key?: string, replace_key?: boolean): Promise<{ recovery_key: string | null }> => send('PUT', '/place', { folder, key, replace_key })
export const getRecoveryKey = (): Promise<{ recovery_key: string; earlier?: string[] }> => req(AT + '/key')
export const startBackup = (left_out: string[]): Promise<{ started?: string; already_running?: BackupJob }> => send('POST', '/run', { left_out })
export const stopBackup = (): Promise<{ stopping: boolean }> => send('POST', '/stop')
export const listBackups = (): Promise<{ backups: Backup[] }> => req(AT + '/list')
export const browseBackup = (run: string, path: string): Promise<{ entries: BackupEntry[] }> =>
  req(`${AT}/list/${encodeURIComponent(run)}?path=${encodeURIComponent(path)}`)
/** Answers at the end, which can be hours away: `last_act` in the status tells a later window the same. */
export const actOnBackup = (run: string, act:
  { do: 'check' | 'delete' | 'restore-database' } | { do: 'restore'; to: string } | { do: 'files'; to: string; paths: string[] }): Promise<unknown> =>
  send('POST', `/list/${encodeURIComponent(run)}`, act, 0)
export const forgetLastAct = (): Promise<BackupStatus> => send('DELETE', '/last')
/** Readies going back and changes nothing yet. `hub_off`: why the mail hub on this computer will not start in that version. */
export const goBack = (): Promise<{ version: string | null; at: string; hub_off?: string | null }> => send('POST', '/go-back', {}, 0)
/** The database from before the update takes its place when Orgtree ends. */
export const confirmGoBack = (): Promise<unknown> => send('POST', '/go-back', { confirm: true })
export type CopyFailure = { at: string; for: string; why: string }
export const getCopyFailure = (): Promise<{ copy_failed: CopyFailure | null }> => req(AT + '?copy_failed=true')
export const copyFailureSeen = (): Promise<unknown> => send('PUT', '', { copy_failure_seen: true })

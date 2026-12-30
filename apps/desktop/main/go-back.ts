/** GOING BACK TO THE VERSION BEFORE AN UPDATE (docs/rust-engine/backups.md, "The copy before an update").
 *
 *  The window asks once the engine has readied the copy and the user has read what it means. The database can change
 *  places only when no engine runs, so it waits for the quit, and for THAT quit alone: declined (unsaved text), it is
 *  forgotten, or an ordinary quit days later would take the user back without a question. */
/** `execFile`, or the probe host's stand-in for it */
type Run = (file: string, args: readonly string[], options: { windowsHide: boolean; timeout: number; env: NodeJS.ProcessEnv },
  done: (error: Error | null, out: string, said: string) => void) => unknown

export interface GoBackDoes {
  /** `orgtree-engine backup go-back --ready` on the data folder; null: done, else why not */
  swap(): Promise<string | null>
  say(version: string | null, why: string): Promise<unknown>
  wait(ms: number): Promise<unknown>
}

/** PostgreSQL may take a moment longer to end than its engine. */
const TRIES = 5, BETWEEN_MS = 2000

export class GoBack {
  private wanted: { version: string | null } | null = null
  ask(version: unknown): void { this.wanted = { version: typeof version === 'string' && /^[\w.-]+$/.test(version) ? version : null } }
  /** The quit it was asked with does not happen. */
  forget(): void { this.wanted = null }
  /** The engine has ended. Never rejects: the quit goes on. */
  async finish(does: GoBackDoes): Promise<void> {
    const wanted = this.wanted
    this.wanted = null
    if (!wanted) return
    let why: string | null = null
    for (let n = 0; n < TRIES; n++) {
      if (n > 0) await does.wait(BETWEEN_MS)
      why = await does.swap().catch((e: unknown) => e instanceof Error ? e.message : String(e))
      if (why === null) return
    }
    await does.say(wanted.version, why!).catch(() => {})
  }
}

/** One `orgtree-engine backup go-back` on a data folder that no engine uses. */
export function goBackCommand(run: Run, binary: string, root: string, args: string[]): Promise<{ failed: string | null; told: string }> {
  return new Promise(resolve => run(binary, ['backup', 'go-back', ...args],
    { windowsHide: true, timeout: 600000, env: { ...process.env, ORGTREE_DATA: root } },
    (error, out, said) => resolve({ failed: error ? String(said).trim() || error.message : null, told: String(out) })))
}

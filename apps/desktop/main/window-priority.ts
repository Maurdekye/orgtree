// window-priority.ts - A WINDOW NOBODY SEES RUNS JUST BELOW NORMAL (Windows only).
//
// WHY. Chromium gives the page process of a hidden, covered or minimized window the lowest Windows priority class
// (idle). On a busy PC it then gets about a twentieth of its work done (measured 2026-12-25), its updates pile up, and
// coming back to it hangs until it has caught up: once 2.4 s and 7.7 s on the user's machine, up to 173 s behind.
// Ticket orgtree-canvas-keep-it-responsive-while-zooming-i. Ruling (@coordinator-opus 2026-12-25, m3cf8c3ef76db):
// below normal, not idle and not normal, so that a game or VR in front still goes first.
//
// HOW. `disable-renderer-backgrounding` makes Chromium leave the priority alone (its frame and timer throttling of
// hidden pages stays). This sets it instead: below normal when no window of a process is on screen, normal as soon as
// one is. A popped-out panel is drawn by its opener's process, so a process counts as seen while ANY of its windows is.
//
// ON SCREEN is the native window's own shown and not minimized, and for a window with our preload also what its page
// reports: `document.visibilityState` is the only sign that another window covers it. A popped-out window has no
// preload report and Chromium can leave its document "hidden" while it is visible (windows.ts), so for it the native
// state alone decides. Whatever is not known counts as seen: the mistake is then a normal priority, as before.
//
// Nothing here may break a window: every call into the system is guarded, and no state of ours decides anything else.

export const PRIORITY_SWITCH = 'disable-renderer-backgrounding'
export const PAGE_VISIBLE_CHANNEL = 'desktop:page-visible'
/** the command-line switch to append before the app is ready; nothing off Windows */
export const prioritySwitches = (platform: string): string[] => platform === 'win32' ? [PRIORITY_SWITCH] : []

export interface PriorityWindow {
  isDestroyed(): boolean
  isVisible(): boolean
  isMinimized(): boolean
  on(event: string, fn: () => void): unknown
  webContents: { id: number; isDestroyed(): boolean; getOSProcessId(): number; on(event: string, fn: () => void): unknown }
}
export interface PriorityDeps {
  platform: string
  /** os.setPriority with the classes' own values */
  setPriority(pid: number, level: 'normal' | 'below'): void
}

export class WindowPriority {
  private readonly windows = new Map<number, { window: PriorityWindow; page: boolean }>()
  constructor(private readonly deps: PriorityDeps) {}

  /** follow `window` until it closes */
  track(window: PriorityWindow): void {
    if (this.deps.platform !== 'win32') return
    const id = window.webContents.id
    if (this.windows.has(id)) return
    this.windows.set(id, { window, page: true })
    const apply = () => this.apply()
    for (const event of ['show', 'hide', 'minimize', 'restore']) window.on(event, apply)
    window.on('closed', () => { this.windows.delete(id); this.apply() })
    // a navigation or a reload after a crash can put the page into another process, which starts at normal
    window.webContents.on('did-finish-load', apply)
    apply()
  }

  /** what the page of the window with this webContents id says; any other sender, or anything but a boolean, is ignored */
  pageVisible(id: number, visible: unknown): void {
    const entry = this.windows.get(id)
    if (!entry || typeof visible !== 'boolean' || entry.page === visible) return
    entry.page = visible
    this.apply()
  }

  private apply(): void {
    const seen = new Map<number, boolean>()
    for (const { window, page } of this.windows.values()) {
      try {
        if (window.isDestroyed() || window.webContents.isDestroyed()) continue
        const pid = window.webContents.getOSProcessId()
        if (!(pid > 0)) continue
        seen.set(pid, seen.get(pid) || (page && window.isVisible() && !window.isMinimized()))
      } catch { /* a window on its way out */ }
    }
    // the ones that are seen first: the window the user just came back to waits for nothing
    for (const level of ['normal', 'below'] as const) for (const [pid, on] of seen) {
      if (on !== (level === 'normal')) continue
      try { this.deps.setPriority(pid, level) } catch { /* the process is gone, or Windows refused: it keeps what it had */ }
    }
  }
}

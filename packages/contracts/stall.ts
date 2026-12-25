// UI stall tooling (item ui-freezes-intermittently-for-several-seconds-at; spec ui-stall-tooling-spec rev 1.2).
// Shared by the renderer (rate cap before sending) and main (rate cap and the allowlist before writing).
// Pure: no DOM, no Node, no Electron.

/** the lines per minute one process may write or send; the overflow is counted in `dropped` */
export const STALL_RATE_PER_MIN = 30
/** a stall is a long animation frame (or a main-loop tick) of at least this many ms; shorter ones only count */
export const STALL_MIN_MS = 500

export const STALL_SRCS = ['renderer-loaf', 'renderer-ping', 'renderer-unresponsive', 'main-lag', 'sync-ipc', 'process-gone', 'attract', 'stall-trace', 'shader-warmup'] as const
export type StallSrc = typeof STALL_SRCS[number]

/** what a `shader-warmup` line may say happened (main/shader-warmup.ts) */
export const STALL_WARMUP_OUTCOMES = ['started', 'skipped-no-gpu', 'done', 'deadline', 'failed', 'stopped'] as const

/** what `canvas_bg.theme` may say: the mounted canvas background (contracts/canvas-background.ts), or none on screen */
export const STALL_CANVAS_BGS = ['dots', 'line-grid', 'hex-dots', 'hex-lines', 'checkerboard', 'square-tiles', 'triangle-tiles', 'hex-tiles', 'ascii', 'none'] as const

export const STALL_SCREENS = ['canvas', 'desk', 'homepage', 'create', 'settings', 'other'] as const
export const STALL_PANELS = ['mail', 'docket', 'files', 'apps', 'usage', 'hubchat', 'transcript', 'none'] as const
export type StallScreen = typeof STALL_SCREENS[number]
export type StallPanel = typeof STALL_PANELS[number]
/** What the app tells the stall recorder about the view: fixed enums only, never a name, id or title. */
export interface StallContext { screen: StallScreen; panel: StallPanel; popout: StallPanel | null }

/** What was going on when it stalled (renderer/src/stallactions.ts): fixed words only. */
export const STALL_ACTIONS = ['zoom-in', 'zoom-out', 'pan', 'open', 'close', 'window-shown', 'window-focus'] as const
/** the kinds of surface an `open` or `close` names: a desk, an app window, or a panel's kind without its target
 *  (renderer/src/modalkinds.ts). A panel missing here is recorded as `other`; tests/stallactions.test.tsx finds it. */
export const STALL_SURFACES = ['desk', 'app', 'add-secondary-account', 'advanced-org', 'agent-docket', 'agent-gallery', 'agent-list', 'agent-team',
  'app-settings', 'attention-desk', 'attention-queue', 'changelog', 'clear-account-mark', 'connections', 'data-location-move-result', 'defaults',
  'delete-previous-data-location', 'doc', 'doc-docket', 'docket', 'draft-project-settings', 'draft-scope', 'gallery', 'inbox', 'langserver-browser',
  'lineage', 'live-helpers', 'move-data-location', 'node-config', 'node-inbox', 'openrouter-picker', 'org-inbox', 'org-settings', 'project-desk',
  'project-listeners', 'project-slots', 'provider-configuration', 'team-docket', 'team-gallery', 'usage', 'usage-history', 'watchdog', 'other'] as const
/** the kinds of change that can make the page draw again */
export const STALL_TRIGGERS = ['records', 'runtime', 'stream', 'mail', 'docket', 'documents', 'app-feed', 'transcript', 'link-names', 'hub-threads',
  'hub-feeds', 'agent-refs', 'clock', 'other'] as const
export type StallAction = typeof STALL_ACTIONS[number]
export type StallSurface = typeof STALL_SURFACES[number]
export type StallTrigger = typeof STALL_TRIGGERS[number]

/** Counts the app registers getters for (null when nothing registered one). */
export interface StallCountGetters { agents?: () => number; projects?: () => number; watchdogs?: () => number; open_panels?: () => number }

/** A sliding one-minute cap. `take` says whether this line may go, and how many were dropped since the last allowed one. */
export class RateCap {
  private times: number[] = []
  private lost = 0
  constructor(private readonly limit = STALL_RATE_PER_MIN, private readonly windowMs = 60_000) {}
  take(now: number): { ok: boolean; dropped: number } {
    this.times = this.times.filter(t => now - t < this.windowMs)
    if (this.times.length >= this.limit) { this.lost++; return { ok: false, dropped: 0 } }
    this.times.push(now)
    const dropped = this.lost
    this.lost = 0
    return { ok: true, dropped }
  }
}

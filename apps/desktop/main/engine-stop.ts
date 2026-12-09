/** "STOP ENGINE" (docket let-the-user-stop-the-engine-or-back-up-for-a-co, USER
 *  2026-12-09 13:17:08Z m2757f120592f "just a"). The user stops the engine so
 *  the data folder can be copied consistently before an update; every agent
 *  stops until the engine starts again. While the user has it stopped nothing
 *  starts it on its own: not the desktop's recovery, not the poll's reattach,
 *  not an idle update. Only Start engine (which relaunches Orgtree, starting
 *  the engine as at launch), a relaunch of Orgtree or a reboot with Run on boot
 *  on bring it back.
 *
 *  Agents are NOT offered this (AGENT TOOL PARITY exception): it would stop
 *  every agent, the caller included, and nothing an agent could do would
 *  start it again. */
import type { EngineStatus } from '../../../packages/contracts/index'
import { holdingPageHtml } from './window-load-recovery'

/** The tray's Stop engine row: only while an engine is up to stop. */
export function trayStopEngineState(status: EngineStatus, stoppedByUser: boolean, busy: boolean, blocked: boolean) {
  const up = status.state === 'ready'
  return { label: 'Stop engine', visible: !stoppedByUser && status.state !== 'stopped' && status.state !== 'unavailable',
    enabled: up && !busy && !blocked && !stoppedByUser }
}

export const STOP_ENGINE_CONFIRM = {
  type: 'warning' as const,
  buttons: ['Stop engine', 'Cancel'],
  defaultId: 1,
  cancelId: 1,
  message: 'Stop the Orgtree engine?',
  detail: 'Every agent stops until you start the engine again. Running turns end now and pick up when it starts. '
    + 'Use this when you want to copy your data folder, for example before you update Orgtree. '
    + 'Nothing starts the engine again on its own: use Start engine in the tray or in any Orgtree window, or reopen Orgtree.',
}

/** Recovery that would bring a dead engine back by itself (the core-lifecycle
 *  recovery, the poll's reattach-or-spawn) stands down while the user has it stopped. */
export function automaticEngineRecoveryAllowed(stoppedByUser: boolean): boolean {
  return !stoppedByUser
}

/** What every Orgtree window shows while the user has the engine stopped: the
 *  reconnecting page's frame (self-contained, its window buttons wired by the
 *  preload), without its Refresh button (there is nothing to reload), and a
 *  Start engine button the preload wires to `desktop:engine-start`. */
export function stoppedPageHtml(): string {
  const base = holdingPageHtml('', true)
  const refresh = /<button type="button" class="window-control" aria-label="Refresh app view"[^]*?<\/button>/
  const main = /<main>[^]*<\/main>/
  if (!refresh.test(base) || !main.test(base) || !base.includes('<title>Orgtree — reconnecting</title>')) {
    throw new Error('the holding page changed shape; update stoppedPageHtml')
  }
  return base
    .replace('<title>Orgtree — reconnecting</title>', '<title>Orgtree — engine stopped</title>')
    .replace('</style>', '.start{margin-top:16px;padding:8px 16px;font:inherit;color:#111;background:#eee;border:0;border-radius:4px;cursor:pointer}'
      + '.start:hover{background:#fff}.start:disabled{opacity:.5;cursor:default}</style>')
    .replace(refresh, '')
    .replace(main, '<main><h2>The Orgtree engine is stopped</h2>'
      + '<p>You stopped the engine. No agent runs until you start it again; your agents and their work are safe on disk.</p>'
      + '<p class="d">If you stopped it to copy your data folder, finish the copy first.</p>'
      + '<button type="button" class="start" data-action="start-engine">Start engine</button></main>')
}

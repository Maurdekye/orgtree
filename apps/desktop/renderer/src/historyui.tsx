import { useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore } from 'react'
import { getUserHistory, applyUserHistory } from './historyapi'
import { bindHistory } from './historyregistry'
import { HistoryController } from './historycontroller'
import type { HistoryView } from './historycontroller'
import { historyShortcut, runLocalUndo } from './undokeys'
import { onLiveBump } from './livebus'
import { SurfaceDocumentOwner } from './popout'
import { ConfirmModal } from './canvas/modals'
import type { ToastFn } from './types'
import { ownOrigin } from './people'

const empty: HistoryView = { history: null, pending: false, confirmation: null, other: null }
const emptySnapshot = () => empty
const noSubscribe = () => () => {}

export function useUserHistory(slug: string | null, enabled: boolean, revision: number | undefined,
  toast: ToastFn, changed: () => void): HistoryController | null {
  const callbacks = useRef({ toast, changed }); callbacks.current = { toast, changed }
  const controller = useMemo(() => slug && enabled ? new HistoryController({
    read: () => getUserHistory(slug), apply: (dir, id, token) => applyUserHistory(slug, dir, id, token),
    report: lines => callbacks.current.toast(lines), changed: () => callbacks.current.changed(),
    own: ownOrigin,
  }) : null, [slug, enabled])
  // The owning App also redraws toast availability when the journal changes.
  useSyncExternalStore(controller?.subscribe ?? noSubscribe, controller?.getSnapshot ?? emptySnapshot, emptySnapshot)
  useEffect(() => {
    if (!slug || !controller) return
    controller.activate()
    const unbind = bindHistory(slug, controller)
    void controller.refresh()
    const remove = onLiveBump(() => { void controller.refresh() })
    return () => {
      remove(); controller.dispose()
      unbind()
    }
  }, [slug, controller])
  useEffect(() => { if (controller) void controller.refresh() }, [controller, revision])
  return controller
}

export function HistorySurface({ controller }: { controller: HistoryController | null }) {
  const [owner, setOwner] = useState<Document | null>(null)
  const view = useSyncExternalStore(controller?.subscribe ?? noSubscribe, controller?.getSnapshot ?? emptySnapshot, emptySnapshot)
  useLayoutEffect(() => {
    const win = owner?.defaultView
    if (!win || !controller) return
    const key = (event: KeyboardEvent) => {
      if (owner.hidden) return
      const direction = historyShortcut(event, owner)
      if (!direction) return
      // During a command or a confirmation, a repeated shortcut must not
      // fall through to an older transient toast's unrelated inverse.
      const current = controller.getSnapshot()
      if (current.pending || current.confirmation || current.other) { event.preventDefault(); return }
      if (direction === 'undo' && runLocalUndo(event, owner)) return
      if (!controller.can(direction)) return
      event.preventDefault(); void controller.run(direction)
    }
    // Owner discovery takes a second render, so a ToastStack can register
    // its bubbling listener first even when HistorySurface precedes it.
    // Durable history must arbitrate before transient inverses regardless
    // of effect/mount order; the shared classifier still preserves editors.
    win.addEventListener('keydown', key, true)
    return () => win.removeEventListener('keydown', key, true)
  }, [owner, controller])
  const confirm = view.confirmation
  const other = view.other
  const again = other?.direction === 'redo' ? 'Redo' : 'Undo'
  return <>
    <span hidden ref={el => { if (el) setOwner(el.ownerDocument) }} />
    {owner && controller && other && <SurfaceDocumentOwner owner={owner}>
      <ConfirmModal title={`${again}: ${other.label}`}
        body={<p>This was <span data-streamer-field="external">{other.name}</span>'s change. {again} it?</p>}
        confirmLabel={again} close={() => controller.cancelOther()}
        onConfirm={() => { void controller.confirmOther() }} />
    </SurfaceDocumentOwner>}
    {owner && controller && confirm && <SurfaceDocumentOwner owner={owner}>
      <ConfirmModal title={`Undo hire of ${confirm.agent}?`}
        body={`${confirm.agent} has started ${confirm.turns} turn${confirm.turns === 1 ? '' : 's'}. Undoing this hire retires the agent; its work and context remain archived.`}
        confirmLabel="Retire hired agent" close={() => controller.cancelConfirmation()}
        onConfirm={() => { void controller.run('undo', confirm.id, confirm.confirm) }} />
    </SurfaceDocumentOwner>}
  </>
}

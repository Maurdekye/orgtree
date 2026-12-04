import { ConfirmModal } from './modals'

/** Dropping a node on a THREAD CHIP where the App setting asks first (hubthreads.ts `threadChipDropAction` answers
 *  `ask`): make it the thread's binder, or, for an agent that has none there yet, give it a weak link. The same
 *  dialog, the same two answers and the same words as the org mailbox's own question below. */
export function ThreadDropConfirm({ id, thread, replaces, onBind, onWeak, close }: {
  id: string; thread: string; replaces: string | null; onBind: () => void; onWeak?: () => void; close: () => void
}) {
  const weak = onWeak ? ` Or give ${id} a weak link: it may write in the thread and gets the replies to its own messages, and new mail still goes to ${replaces ?? 'the org mailbox'}.` : ''
  return <ConfirmModal title={replaces ? `Replace ${replaces} as the binder of the thread ${thread} with ${id}?` : `Bind the thread ${thread} to ${id}?`}
    body={(replaces ? `A thread has one binder, so binding it to ${id} ends ${replaces}'s binding.` : `New mail in the thread then goes to ${id}.`) + weak}
    confirmLabel={replaces ? 'Replace' : 'Bind'} onConfirm={onBind} altLabel={onWeak ? 'Add a weak link' : undefined} onAlt={onWeak}
    close={close} />
}

/** Dropping a node on the org mailbox while only ONE holder is allowed would replace the current
 *  holder (spec rev 2 §4.2, USER 2026-11-03 mdf5da6c51202): ask first, for agents and projects alike.
 *  An engine with weak links (USER 2026-11-24 m020bbd1926c3) also offers an agent a WEAK link: it sends as the org
 *  and the holder keeps the arriving mail. `multi`: several holders allowed, so the choice is holder or weak link.
 *  `onWeak` is absent for a project, for an agent that already holds one, and on an older engine.
 *  `onThread` (4.9.0, hubthreads.ts `tileThreadChoice`): the fourth choice for an AGENT, "Open a thread…": it gets
 *  neither the mailbox nor a weak link, but a thread of its own with a contact, made in the window's Threads tab.
 *  `threadWhy` says why that is off (no hub of the org has threads yet). Absent for a project and on an older engine. */
export function InboxReplaceConfirm({ id, current, multi = false, onConfirm, onWeak, onThread, threadWhy, close }: {
  id: string; current: string; multi?: boolean; onConfirm: () => void; onWeak?: () => void
  onThread?: () => void; threadWhy?: string; close: () => void
}) {
  const third = onThread ? { thirdLabel: 'Open a thread…', onThird: onThread, thirdDisabled: !!threadWhy, thirdTitle: threadWhy } : {}
  const weak = onWeak ? ` Or give ${id} a weak link: it may send mail as the org, and new outside mail still goes to ${current}.` : ''
  if (multi) {
    return <ConfirmModal title={`Add ${id} to the org mailbox?`}
      body={`As a holder, ${id} reads and answers outside mail beside ${current}.${weak}`}
      confirmLabel="Add as holder" onConfirm={onConfirm} altLabel={onWeak ? 'Add a weak link' : undefined} onAlt={onWeak}
      {...third} close={close} />
  }
  return <ConfirmModal title={`Replace ${current} as the org mailbox's holder with ${id}?`}
    body={`Only one holder is allowed, so granting the org mailbox to this node revokes the current holder. Turn on multiple org-mailbox holders in the org's settings to keep both.${weak}`}
    confirmLabel="Replace" onConfirm={onConfirm} altLabel={onWeak ? 'Add a weak link' : undefined} onAlt={onWeak}
    {...third} close={close} />
}

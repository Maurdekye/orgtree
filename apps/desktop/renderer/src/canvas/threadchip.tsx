// canvas/threadchip.tsx — the hub thread a mail lies in, as its `@thread:` link, on the mail itself (USER 2026-12-24
// m51fca1668a3f "make it so threaded messages appearing in transcripts have a link to the thread itself").
//
// It is the app's one thread link (`RefChip` of a `@thread:` reference, reflinks.tsx): the same picture, hover,
// right-click menu (objectnavhost.tsx, kind `thread`) and click as a thread mention in running text, judged the same
// way (threadrefs.ts `threadRefAnswer`). So a thread the org no longer has reads as unavailable and one this window
// cannot open as "not from here", like any other reference; nothing stands in for it.

import { useMemo } from 'react'
import { threadRef } from './hubthreads'
import { RefChip, openThreadRef, resolveRef, useThreadRefs } from './reflinks'
import { useRefNames } from './refnames'

/** `peer`: the mail's hub contact (`@net:<address>` or the bare address); `name`: the thread's name. Nothing is drawn
 *  for a contact or a name no thread can have. */
export function MailThreadChip({ org, peer, name }: { org: string; peer: string; name: string }) {
  const refName = useRefNames(org)
  const thread = useThreadRefs(org, refName)
  const r = useMemo(() => {
    const ref = threadRef(org, peer, name)
    return ref ? resolveRef(ref, { org, refName, thread }) : null
  }, [org, peer, name, refName, thread])
  return r ? <RefChip r={r} onOpen={(x) => openThreadRef(x.ref)} /> : null
}

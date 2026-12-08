// canvas/mailchip.tsx — a specific mail as its @mail: link wherever a surface used to offer an "open" button for it (USER
// 2026-10-31 m4ad918885ce9 "also replace this open button with that new mail link", m53e1fd94c038 "this is in agent
// transcripts after orgtree_message tool calls", mf1a79901405e "but also all other places too").
//
// It is the app's one mail link (`RefChip` of a `@mail:` reference): the same mark, the first words of the message as its
// name, the same hover, right-click menu (Open, Copy message text, Copy reference) and click as a mail link in chat. The
// caller passes what the button did as `onOpen`, so a click does exactly what the button did. A mail its box does not hold
// reads as unavailable, like any other reference to nothing.

import { useMemo } from 'react'
import type { ReactNode } from 'react'
import type { MailIdentity } from './mailidentity'
import { mailRefLabel } from './mailrefs'
import { RefChip, resolveRef } from './reflinks'
import type { RefWorld } from './reflinks'
import { useRefNames } from './refnames'

/** `hint` is the message's text where the surface already holds it (a queue row's gist): it names the link until the message
 *  itself is read, so the link never reads as the generic "mail in …" for a message the surface knows. The message's own text
 *  replaces it, and a message the box does not hold is unavailable whatever the hint says. */
/** `full`: a surface that shows only the link's first words (a one-line table cell) puts the whole text in its hover,
 *  before the link's own words (docket project-desk-listeners-tab-table-rows-bunch-up-a). */
export function MailRefChip({ mail, onOpen, hint, full }: { mail: MailIdentity; onOpen: () => void; hint?: string | null; full?: string | null }) {
  const refName = useRefNames(mail.org)
  const hinted = hint ? mailRefLabel(hint) : null
  const r = useMemo(() => {
    const named: RefWorld['refName'] = hinted
      ? ref => { const a = refName(ref); return a?.outcome === 'ready' && a.label ? a : a?.outcome === 'absent' ? a : { outcome: 'ready', label: hinted } }
      : refName
    const resolved = resolveRef({ kind: 'mail', org: mail.org, box: mail.box, node: mail.node, id: mail.id }, { org: mail.org, refName: named })
    return full && resolved.outcome === 'ready'
      ? { ...resolved, hoverLead: `“${full}”`, why: `“${full}”${resolved.why ? '\n' + resolved.why : ''}` } : resolved
  }, [mail.org, mail.box, mail.node, mail.id, refName, hinted, full])
  return <RefChip r={r} onOpen={() => onOpen()} />
}

/** A mail known only by its id, as seen by one agent (an orgtree_react call's `message_id`; USER 2026-12-08 mf69622e58745
 *  "orgtree_react tool calls should have an inline link to the message they're reacting to"): the agent's own mailbox is
 *  asked first, then the org mailbox, and the box that holds it gives the link. Until one does, and when neither does,
 *  `plain` (the id as plain text) stands in its place, so an id nobody holds never reads as a link to nothing. */
export function MailIdChip({ org, agent, id, onOpen, plain }: { org: string; agent: string; id: string;
  onOpen: (to: string) => void; plain: ReactNode }) {
  const refName = useRefNames(org)
  const own = refName({ kind: 'mail', org, box: 'node', node: agent, id })
  const shared = own?.outcome === 'absent' ? refName({ kind: 'mail', org, box: 'org', id }) : undefined
  if (own?.outcome === 'ready') return <MailRefChip mail={{ org, id, box: 'node', node: agent }} onOpen={() => onOpen(agent)} />
  if (shared?.outcome === 'ready') return <MailRefChip mail={{ org, id, box: 'org' }} onOpen={() => onOpen('@org')} />
  return <>{plain}</>
}

// The one badge that tells the two kinds of access to another computer's Orgtree apart (USER 2026-12-29 m4ab046b47f0e): an
// icon and the words, never colour alone. In the lists of organizations and connections, in the owner's list of
// computers, in the invite window and on an invite's card.
import { FullAccessIcon, OrgAccessIcon } from '../icons'
import { ACCESS_WORD, type Access } from '../orgtreeinvites'

const WHAT: Record<Access, string> = {
  org: 'Org access: single organizations, and no app settings',
  full: 'Full access: all organizations, now and later, and the app settings',
}

export function AccessBadge({ access, title }: { access: Access; title?: string }) {
  // (`org` alone is the class of a row in the list of organizations)
  return <span className={`badge access-badge access-${access}`} title={title ?? WHAT[access]}>
    {access === 'full' ? <FullAccessIcon fontSize="inherit" /> : <OrgAccessIcon fontSize="inherit" />}{ACCESS_WORD[access]}
  </span>
}

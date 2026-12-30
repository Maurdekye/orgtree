// orgtreeinvites.ts: invite files to another computer's Orgtree (docs/rust-engine/orgtree-invites.md). `*.org-invite` lets this
// computer open single organizations there; `*.orgtree-invite` gives full access. The local engine reads a file and
// does everything with it: this module never takes the code out of one, and what a file says is always a stranger's text.
import { req } from './api'

export type Access = 'org' | 'full'
export const ACCESS_WORD: Record<Access, string> = { org: 'Org access', full: 'Full access' }

export const INVITE_ACCEPT = '.org-invite,.orgtree-invite'
export const INVITE_MAX_BYTES = 16 * 1024
/** Named as one of the two files. What it gives is decided by its content, in the engine. */
export const isOrgtreeInviteName = (name?: string | null): boolean => /\.(org|orgtree)-invite$/i.test((name ?? '').trim())

export interface InviteAddress { url: string; net: 'https' | 'tailscale' | 'private' | 'loopback'; encrypted: boolean }

/** What a file says, and how it stands as far as this computer knows. Asking for it asks nobody else. */
export interface InviteLook {
  install: { name: string; kind: 'desktop' | 'headless' }
  access: Access
  organizations: string[]
  addresses: InviteAddress[]
  expires_at: string
  expired: boolean
  note: string | null
  /** connected: the file names an install this computer has a connection to. That is what the file says, not proof. */
  standing: 'own' | 'connected' | 'new'
  own_state: 'open' | 'used' | 'revoked' | 'expired' | null
  remote: { id: string; name: string; access: Access; state: string } | null
}

export interface InviteDone {
  remote: { id: string; name: string; access?: Access }
  /** added: a new connection · more: organizations it lacked · upgraded: to full access · renewed: let in again · nothing */
  happened: 'added' | 'more' | 'upgraded' | 'renewed' | 'nothing'
  organizations: string[]
}

/** One of this computer's own invites that can still be used. */
export interface OpenInvite {
  id: string
  access: Access
  orgs: { slug: string; name: string }[]
  note: string | null
  created_at: string
  expires_at: string
}

const post = (body: unknown): RequestInit => ({ method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body) })

export const lookAtInvite = (content: string, fileName?: string): Promise<InviteLook> =>
  req('/api/remotes/invite/look', post({ content, ...(fileName ? { file_name: fileName } : {}) }), 15000, [], false)
/** Connect. Only ever called by the button of the window that explained the invite. */
export const acceptInvite = (content: string, fileName?: string): Promise<InviteDone> =>
  req('/api/remotes/invite', post({ content, ...(fileName ? { file_name: fileName } : {}) }), 90000, [], false)

export type Validity = '1h' | '1d' | '7d'
export interface InviteAsk { access: Access; orgs?: string[]; valid: Validity; note?: string; addresses?: string[] }
/** The file's text is in this answer and nowhere else: it is saved at once and not kept. */
export interface InviteMade { file_name: string; content: string; addresses: string[]; invite: OpenInvite }

export const makeInvite = (ask: InviteAsk): Promise<InviteMade> => req('/api/remote-access/invites', post(ask), 30000, [], false)
export const openInvites = (): Promise<{ invites: OpenInvite[] }> => req('/api/remote-access/invites', undefined, 30000, [], false)
export const revokeInvite = (id: string): Promise<{ invites: OpenInvite[] }> =>
  req(`/api/remote-access/invites/${encodeURIComponent(id)}`, { method: 'DELETE' }, 30000, [], false)

/** "Dec 30, 2026, 2:00 PM", in this computer's own way of writing it. */
export const inviteTime = (iso: string): string => {
  const at = new Date(iso)
  return Number.isNaN(at.getTime()) ? iso : at.toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' })
}

/** How the bytes travel, as Connection details names it. */
export const netWord = (address: InviteAddress): string => address.net === 'https' ? 'Encrypted (https)'
  : address.net === 'tailscale' ? 'Encrypted by Tailscale'
    : address.net === 'loopback' ? 'Through a tunnel on this computer' : 'Private network, not encrypted'

/** What the other person gets, in one sentence. */
export function givesSentence(look: Pick<InviteLook, 'access' | 'organizations' | 'install'>): string {
  const where = look.install.name
  if (look.access === 'full') return `This invite gives this computer full access to the Orgtree on ${where}: all its organizations, now and later, and its app settings with the provider sign-ins.`
  const n = look.organizations.length
  return `This invite lets this computer open ${n === 1 ? '1 organization that runs' : `${n} organizations that run`} on ${where}.`
}

/** What came of it, for the toast and the last page. */
export function doneSentence(done: InviteDone): string {
  const where = done.remote.name
  switch (done.happened) {
    case 'added': return `Connected to ${where}`
    case 'more': return `Added on ${where}: ${done.organizations.join(', ')}`
    case 'upgraded': return `This computer now has full access to ${where}`
    case 'renewed': return `Connected to ${where} again`
    case 'nothing': return done.remote.access === 'full' ? `You already have full access to ${where}. The invite was not used.`
      : `You already have these organizations on ${where}. The invite was not used.`
  }
}

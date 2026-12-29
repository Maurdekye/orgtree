// remotes.ts — remote engines: the connections this desktop keeps to standalone
// (headless) engines elsewhere, whose organizations open here like local ones
// (docs/rust-engine/remote-org.md).
//
// The list is a pushed app-feed value (`remotes`), so every window sees a
// state change at once and nothing polls. The local engine is the relay: this
// module never sees a remote's token, and a window never talks to a remote
// engine itself.
import { req } from './api'
import { appValueNow, useAppValue } from './appfeed'
import type { RemoteMark } from '../../../../packages/contracts/app-feed'

export type { RemoteMark }

export type RemoteState = 'connecting' | 'connected' | 'offline' | 'auth_failed' | 'refused' | 'paused'
export type RemoteTransport = 'https' | 'tailscale' | 'private-http' | 'loopback'

export interface RemoteOrgView {
  /** the slug this desktop uses for it (its window identity) */
  alias: string
  /** its slug on the remote engine */
  remote_slug: string
  name: string
  local_id: number
  /** the remote no longer lists it; its alias stays reserved */
  gone: boolean
}

/** One connection as `GET /api/remotes` and the `remotes` value give it. */
export interface RemoteView {
  id: string
  name: string
  tag: string
  url: string
  enabled: boolean
  state: RemoteState
  since: string
  next_attempt_at: string | null
  /** the remote engine's version, and this app's */
  version: string | null
  app_version: string
  version_differs: boolean
  transport: RemoteTransport | null
  /** the client token this desktop made there ("Orgtree desktop (<computer>)") */
  client_name: string | null
  own_token: boolean
  /** what the engine is: one that runs by itself, or another person's desktop
   *  that lets this computer open some of its organizations (absent from an
   *  engine before this) */
  mode?: 'standalone' | 'host'
  /** what this computer may do there: everything, or its organizations only */
  scope?: 'full' | 'member'
  /** the same in the words of the invites (orgtreeinvites.ts) */
  access?: 'org' | 'full'
  /** who this desktop is there: the origin its actions carry on that engine,
   *  and the name others see. `name` is null until the engine has said so; the
   *  whole value is null for a pasted token this desktop only borrowed, and
   *  absent from an engine that never says. */
  me?: { id: string; name: string | null } | null
  last_error: string | null
  error_code: string | null
  /** the sentence a change gets while this engine is not connected; null
   *  while it is (absent from an engine that does not say) */
  refusal?: string | null
  last_connected_at: string | null
  orgs: RemoteOrgView[]
}

const NONE: RemoteView[] = []

/** Every remote engine of this desktop, in the order they were added. */
export const useRemotes = (): RemoteView[] => useAppValue<RemoteView[]>('remotes') ?? NONE

/** The remote engine the organization `slug` (an alias) lives on, or null for
 *  a local organization. */
export function remoteOfOrg(remotes: readonly RemoteView[], slug: string | null | undefined): RemoteView | null {
  if (!slug) return null
  return remotes.find((r) => r.orgs.some((o) => o.alias === slug)) ?? null
}

/** What a change in the organization `slug` would be answered with right now,
 *  asked outside React by the handler that is about to make it: the engine's
 *  own sentence while the organization's remote engine is not connected, else
 *  null (a local organization, a connected engine, or a window that keeps no
 *  connection list). The engine refuses such a change anyway; asking first
 *  lets a composer keep its text instead of handing it to a send that cannot
 *  happen. */
export function remoteRefusalNow(slug: string | null | undefined): string | null {
  return remoteOfOrg(appValueNow<RemoteView[]>('remotes') ?? NONE, slug)?.refusal ?? null
}

/** What this computer may do there, also for an engine row from before the word existed. */
export const accessOf = (remote: Pick<RemoteView, 'access' | 'scope'>): 'org' | 'full' => remote.access ?? (remote.scope === 'member' ? 'org' : 'full')

const json = (method: string, body: unknown): RequestInit =>
  ({ method, headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body) })

/** Add a remote engine. The engine checks everything before it saves, makes
 *  this desktop's own token there and keeps only that. A refusal's message is
 *  the sentence to show. */
export const addRemote = (url: string, token: string, name: string): Promise<RemoteView> =>
  req('/api/remotes', json('POST', { url, token, ...(name.trim() ? { name: name.trim() } : {}) }), 60000, [], false)

export const patchRemote = (id: string, patch: { name?: string; enabled?: boolean; token?: string; url?: string }): Promise<RemoteView> =>
  req(`/api/remotes/${encodeURIComponent(id)}`, json('PATCH', patch), 60000, [], false)

export const removeRemote = (id: string): Promise<{ removed: string; revoked: boolean }> =>
  req(`/api/remotes/${encodeURIComponent(id)}`, { method: 'DELETE' }, 30000, [], false)

export const retryRemote = (id: string): Promise<RemoteView> =>
  req(`/api/remotes/${encodeURIComponent(id)}/retry`, { method: 'POST' }, 30000, [], false)

/** Someone on a remote engine, as its client list says. */
export interface PersonView {
  id: string
  /** the name others see */
  label: string
  /** the client's own name ("Orgtree desktop (<computer>)") */
  name: string
  connected: boolean
  since: string | null
  last_seen_at: string | null
  scope: string
  /** this desktop itself */
  you: boolean
}
/** `supported` is false for an engine that does not say who is connected. */
export interface PeopleView { supported: boolean; people: PersonView[] }

/** Who is connected to a remote engine (Connection details). Refused while the link is not connected. */
export const getPeople = (id: string): Promise<PeopleView> =>
  req(`/api/remotes/${encodeURIComponent(id)}/people`, undefined, 30000, [], false)

/** The name this desktop shows to others: one for every engine it connects to. */
export const getShownAs = (): Promise<string> =>
  req<{ me?: { name?: string } }>('/api/remotes', undefined, 30000, [], false).then((v) => v.me?.name ?? '')

/** Set it; blank goes back to the computer's name. The engine answers the name now in effect. */
export const setShownAs = (label: string): Promise<string> =>
  req<{ me: { name: string } }>('/api/remotes/shown-as', json('PUT', { label: label.trim() || null }), 30000, [], false).then((v) => v.me.name)

/** The word a list heading and a chip add when a connection is not connected. */
export function stateWord(state: RemoteState): string | null {
  switch (state) {
    case 'connected': return null
    case 'connecting': return 'connecting'
    case 'offline': return 'offline'
    case 'auth_failed': return 'sign-in needed'
    case 'refused': return 'can’t connect'
    case 'paused': return 'paused'
  }
}

/** How the bytes travel, named honestly. */
export function transportLabel(transport: RemoteTransport | null): string {
  switch (transport) {
    case 'https': return 'Encrypted (https)'
    case 'tailscale': return 'Tailscale'
    case 'private-http': return 'Private network, not encrypted (http)'
    case 'loopback': return 'This computer (forwarded port)'
    default: return 'Not connected'
  }
}

export type BannerAction = 'retry' | 'token' | 'details' | 'connect'

/** The banner an organization window shows while its remote engine is not
 *  connected: the sentence and the one thing to do about it. `null` while
 *  connected. `now` is injected so the countdown can be tested. */
export function remoteBanner(remote: RemoteView, now: number, clock: (iso: string) => string):
  { text: string; action: BannerAction | null; label: string | null } | null {
  switch (remote.state) {
    case 'connected': return null
    case 'connecting': return { text: `Connecting to ${remote.name}...`, action: null, label: null }
    case 'offline': {
      const next = remote.next_attempt_at ? Date.parse(remote.next_attempt_at) : NaN
      const seconds = Number.isFinite(next) ? Math.max(0, Math.ceil((next - now) / 1000)) : null
      return {
        text: `${remote.name} is offline since ${clock(remote.since)}. Showing the last known state; nothing can be changed.`
          + (seconds === null ? '' : seconds > 0 ? ` Reconnecting in ${seconds} s.` : ' Reconnecting now.'),
        action: 'retry', label: 'Retry now',
      }
    }
    case 'auth_failed':
      return { text: `${remote.name} no longer accepts this computer's token.`, action: 'token', label: 'Enter a new token' }
    case 'refused':
      return { text: remote.last_error || `Can't connect to ${remote.name}.`, action: 'details', label: 'Connection details' }
    case 'paused':
      return { text: `Disconnected from ${remote.name}.`, action: 'connect', label: 'Connect' }
  }
}

/** What was typed or pasted into the Add dialog's Address field: another
 *  desktop hands out its address and a one-time code as one line ("Both in
 *  one line"), which goes into the two fields. `null`: it is an address alone. */
export function addressWithCode(typed: string): { url: string; code: string } | null {
  const parts = typed.trim().split(/\s+/)
  return parts.length === 2 && /^https?:\/\//i.test(parts[0]!) && /^[0-9A-Za-z]{16,64}$/.test(parts[1]!)
    ? { url: parts[0]!, code: parts[1]! } : null
}

/** The port a standalone engine listens on unless it was given another
 *  (the container's `ORGTREE_PORT`, docs/standalone-engine.md). */
export const STANDALONE_PORT = 7430

/** An address as the Add dialog will try it: one typed without a port gets
 *  the standalone engine's (user request 2026-11-14: a bare host name went to
 *  port 80, where something else may answer). A typed port is kept. `https`
 *  has its own port, which a proxy answers on, so it is left alone. Anything
 *  this cannot read as an address is left as typed, for the engine to refuse. */
export function addressWithPort(typed: string): string {
  const address = typed.trim()
  const parts = /^(https?:\/\/)?(\[[0-9A-Fa-f:.]+\]|[^\s/:[\]]+)(:\d*)?(\/\S*)?$/i.exec(address)
  if (!parts) return address
  const [, scheme = '', host, port, path = ''] = parts
  if (/^https:/i.test(scheme) || port) return address
  return `${scheme}${host}:${STANDALONE_PORT}${path}`
}

/** Is this organization one its hosting desktop no longer shares? The link is
 *  up, the desktop is somebody's own, and its list no longer has the
 *  organization: the sentence is the hosting desktop's own (E16). */
export function noLongerShared(remote: Pick<RemoteView, 'name' | 'state' | 'mode' | 'orgs'>, alias: string): string | null {
  const org = remote.orgs.find((o) => o.alias === alias)
  return remote.mode === 'host' && remote.state === 'connected' && org?.gone ? `${remote.name} no longer shares this organization.` : null
}

/** The tooltip of a remote organization's row and of the window's chip. */
export function remoteTitle(remote: Pick<RemoteView, 'name' | 'url'>, mark?: Pick<RemoteMark, 'slug'> | null, alias?: string): string {
  const there = mark && alias && mark.slug !== alias ? ` · named ${mark.slug} there` : ''
  return `On ${remote.name} (remote engine) · ${remote.url}${there}`
}

// lib/inviteFile.ts — client-side parser, builder, and downloader for `.mailhub-invite`
// v1 files (and legacy 2.10.0 `invite create --json` fallback).
//
// Keeps invite secrets out of error strings and never logs them.

export const INVITE_FILE_FORMAT = 'orgtree-mailhub-invite'
export const INVITE_FILE_VERSION = 1
export const INVITE_FILE_MAX_BYTES = 16 * 1024
export const INVITE_FILE_MAX_HUBS = 8
export const INVITE_FILE_ACCEPT = '.mailhub-invite,.json,application/json'

export const isInviteFileName = (name?: string | null): boolean => /\.mailhub-invite$/i.test((name ?? '').trim())

/** A name, label or error that a stranger wrote, for display: no control characters, and none that turn the text
 *  direction around. */
export const strangersText = (raw: string): string =>
  raw.replace(/[\u0000-\u001f\u007f-\u009f]/g, ' ').replace(/[\u061c\u200e\u200f\u202a-\u202e\u2066-\u2069]/g, '').trim()

/** The file's `expires_at` in words, and whether it has passed; null without one. */
export function formatInviteExpiry(iso?: string): { text: string; at: number | null; expired: boolean } | null {
  if (!iso) return null
  const at = Date.parse(iso)
  if (!Number.isFinite(at)) return { text: strangersText(iso).slice(0, 64), at: null, expired: false }
  const when = new Date(at).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' }), expired = at <= Date.now()
  return { text: expired ? `Expired (${when})` : when, at, expired }
}

const originOf = (address: string): string => {
  try { return new URL(address).origin } catch { return address.trim().replace(/\/+$/, '').toLowerCase() }
}
/** Which of an organization's hubs an invite is for, by address ONLY: the hub id in a file is whatever its writer put there.
 *  `own`: the other addresses of this computer's hub, from its own settings; the organization uses it at the local one. */
export function hubOfInvite<H extends { id: string; address: string; connected: boolean }>(addresses: readonly string[], hubs: readonly H[], own: readonly string[] = []): { hub: H; address: string } | null {
  const mine = addresses.flatMap(address => {
    const at = originOf(address)
    const hub = hubs.find(h => originOf(h.address) === at) ?? (own.some(o => originOf(o) === at) ? hubs.find(h => h.id === 'local') : undefined)
    return hub ? [{ hub, address }] : []
  })
  return mine.find(x => x.hub.connected) ?? mine[0] ?? null
}

export interface ParsedInvitePreview {
  hubs: string[]
  hubName?: string
  hubId?: string
  label?: string
  expiresAt?: string
  legacyAdminJson: boolean
}

export function validateHubUrlString(raw: string): string | null {
  const trimmed = raw.trim()
  if (!trimmed || trimmed.length > 255 || /[\s\x00-\x1f\x7f]/.test(trimmed)) return null
  try {
    const u = new URL(trimmed)
    if (u.protocol !== 'http:' && u.protocol !== 'https:') return null
    if (!u.hostname || u.username || u.password || u.search || u.hash) return null
    return u.toString().replace(/\/+$/, '')
  } catch {
    return null
  }
}

/** Validate a `.mailhub-invite` (or legacy 2.10.0 `--json`) text payload without
 *  exposing the raw secret `mhi1_` code in the returned preview or error text. */
export function parseInviteFilePreview(text: string): { ok: true; preview: ParsedInvitePreview } | { ok: false; error: string; newer?: boolean } {
  const bytes = new TextEncoder().encode(text).length
  if (bytes > INVITE_FILE_MAX_BYTES) {
    return { ok: false, error: `Invite file is too large (maximum ${INVITE_FILE_MAX_BYTES / 1024} KiB).` }
  }
  const clean = text.replace(/^\uFEFF/, '')
  let raw: unknown
  try {
    raw = JSON.parse(clean)
  } catch {
    return { ok: false, error: 'This file is not valid JSON.' }
  }
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) {
    return { ok: false, error: 'Invite file must be a JSON object.' }
  }
  const obj = raw as Record<string, unknown>

  let legacyAdminJson = false
  if ('format' in obj && obj.format !== undefined) {
    if (obj.format !== INVITE_FILE_FORMAT) {
      return { ok: false, error: 'This file is not a Mail hub invite file.' }
    }
    const ver = obj.version
    if (typeof ver !== 'number' || !Number.isInteger(ver)) {
      return { ok: false, error: 'Invite file is missing a valid version.' }
    }
    if (ver > INVITE_FILE_VERSION) {
      return { ok: false, error: `This invite file uses newer version ${ver} — update Orgtree to open it.`, newer: true }
    }
    if (ver < 1) {
      return { ok: false, error: `Invalid invite file version ${ver}.` }
    }
  } else {
    if ('version' in obj && obj.version !== undefined) {
      return { ok: false, error: 'Invite file has a version without a format.' }
    }
    legacyAdminJson = true
  }

  const inv = typeof obj.invite === 'string' ? obj.invite.trim() : ''
  if (!inv.startsWith('mhi1_') || inv.length <= 5 || inv.length > 256 || /[\s\x00-\x1f\x7f]/.test(inv)) {
    return { ok: false, error: 'Invite file is missing a valid invite code.' }
  }

  const hubs: string[] = []
  if (!legacyAdminJson) {
    if ('hubs' in obj && obj.hubs !== undefined && obj.hubs !== null) {
      if (!Array.isArray(obj.hubs)) {
        return { ok: false, error: "Invite file 'hubs' must be a list of URLs." }
      }
      for (const item of obj.hubs) {
        if (typeof item !== 'string') return { ok: false, error: "Each entry in 'hubs' must be a URL." }
        const u = validateHubUrlString(item)
        if (!u) return { ok: false, error: 'Invite file contains an invalid hub URL.' }
        if (!hubs.includes(u)) {
          if (hubs.length >= INVITE_FILE_MAX_HUBS) {
            return { ok: false, error: `Invite file may list at most ${INVITE_FILE_MAX_HUBS} hub addresses.` }
          }
          hubs.push(u)
        }
      }
    } else if (typeof obj.hub === 'string' && obj.hub.trim()) {
      const u = validateHubUrlString(obj.hub)
      if (!u) return { ok: false, error: 'Invite file contains an invalid hub URL.' }
      hubs.push(u)
    }
  }

  const optStr = (k: string): string | undefined => {
    const v = obj[k]
    return typeof v === 'string' ? strangersText(v).slice(0, 128) || undefined : undefined
  }

  return {
    ok: true,
    preview: {
      hubs,
      hubName: legacyAdminJson ? undefined : optStr('hub_name'),
      hubId: legacyAdminJson ? undefined : optStr('hub_id'),
      label: optStr('label'),
      expiresAt: optStr('expires_at'),
      legacyAdminJson,
    },
  }
}

export function buildInviteFileJson(opts: {
  invite: string
  hubAddress?: string
  hubName?: string
  hubId?: string
  label?: string
  expiresAt?: string
}): string {
  const doc: Record<string, unknown> = {
    format: INVITE_FILE_FORMAT,
    version: INVITE_FILE_VERSION,
  }
  const addr = (opts.hubAddress ?? '').trim().replace(/\/+$/, '')
  if (addr) {
    doc.hubs = [addr]
  }
  doc.invite = opts.invite.trim()
  if (opts.hubName?.trim()) doc.hub_name = opts.hubName.trim()
  if (opts.hubId?.trim()) doc.hub_id = opts.hubId.trim()
  if (opts.label?.trim()) doc.label = opts.label.trim()
  if (opts.expiresAt?.trim()) doc.expires_at = opts.expiresAt.trim()
  return JSON.stringify(doc, null, 2) + '\n'
}

export function inviteFileName(label: string, id: string): string {
  const slug = label
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '')
    .slice(0, 40)
  const shortId = (id || 'invite').replace(/[^a-zA-Z0-9_-]/g, '').slice(0, 12)
  return slug ? `${slug}-${shortId}.mailhub-invite` : `${shortId}.mailhub-invite`
}

export function downloadInviteFile(owner: Document, filename: string, jsonText: string): void {
  const safeName = filename.replace(/[<>:"/\\|?*\x00-\x1f]/g, '_')
  const url = window.URL.createObjectURL(new Blob([jsonText], { type: 'application/json' }))
  const a = owner.createElement('a')
  a.href = url
  a.download = safeName
  owner.body.appendChild(a)
  try {
    a.click()
  } finally {
    a.remove()
    window.setTimeout(() => window.URL.revokeObjectURL(url), 30_000)
  }
}

export async function readBrowserInviteFile(file: File): Promise<{ ok: true; text: string } | { ok: false; error: string }> {
  if (file.size > INVITE_FILE_MAX_BYTES) {
    return { ok: false, error: `Invite file is too large (maximum ${INVITE_FILE_MAX_BYTES / 1024} KiB).` }
  }
  try {
    const text = await file.text()
    return { ok: true, text }
  } catch {
    return { ok: false, error: 'Could not read that invite file.' }
  }
}

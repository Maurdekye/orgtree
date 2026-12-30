// canvas/invitefiledialog.tsx — Confirm & address-first modal for opening a
// `.mailhub-invite` file, and the host both kinds of invite open through (`.org-invite` and `.orgtree-invite`:
// canvas/orgtreeinvite.tsx) (OS double-click via held `open-invite-file` event,
// or in-app import of an address-less invite file).
//
// USER rulings 2026-12-15 (mfe3078c9babc, mee4bf758c437, md7d75b5017b3;
// coordinator m8d6cf25545dc, m878c7699509f, m815b40f4c19c):
// - Address-less files prompt for the hub address FIRST (Step 1), then show
//   the confirm details + org picker (Step 2) and Join.
// - Files with hub address(es) go directly to the confirm screen.
// - Org picker is preselected when only 1 org exists; with several, starts on
//   the most recently opened/focused org and can be changed before Join.
// - Nothing is redeemed until the user clicks Join.

import { useEffect, useState } from 'react'
import { acceptHubInviteFile, listOrgs } from '../api'
import { onHeldEvent } from '../events/heldbus'
import { formatInviteExpiry, isInviteFileName, readBrowserInviteFile, parseInviteFilePreview, strangersText, type ParsedInvitePreview } from '../lib/inviteFile'
import type { OrgListEntry } from '../types'
import { SurfaceDocumentOwner } from '../popout'
import { ProviderDialog } from './providerdialog'
import { SetBlock, SetRow } from './settingskit'
import { isOrgtreeInviteName, INVITE_MAX_BYTES } from '../orgtreeinvites'
import { OrgtreeInviteDialog } from './orgtreeinvite'

export interface InviteFileDialogRequest {
  fileName?: string
  content?: string
  error?: string
  defaultOrg?: string | null
  /** Lock org picker to one org when opened from inside a specific org's Connections tab. */
  lockedOrg?: string | null
  onJoined?: (message: string) => void
  /** Joining started, or ended: with an error, or with the hub joined. */
  onTry?: (t: { busy: boolean; error?: string; joined?: string }) => void
  /** The window it was asked for in, when that is not the main one (a card in a popped-out desk). */
  owner?: Document
}

const OPEN_EVENT = 'orgtree:open-invite-file'

export function openInviteFileDialog(req: InviteFileDialogRequest): void {
  window.dispatchEvent(new CustomEvent<InviteFileDialogRequest>(OPEN_EVENT, { detail: req }))
}

/** What a file the user chose or dropped asks for: its text, or why it cannot be read. */
export async function requestOfFile(file: File): Promise<InviteFileDialogRequest> {
  if (file.size > INVITE_MAX_BYTES) return { fileName: file.name, error: `This invite file is too large (maximum ${INVITE_MAX_BYTES / 1024} KiB).` }
  const read = await readBrowserInviteFile(file)
  return read.ok ? { fileName: file.name, content: read.text } : { fileName: file.name, error: read.error }
}

export function InviteFileDialogHost({ defaultOrg, toast }: {
  defaultOrg: string | null
  toast?: (items: string[]) => void
}) {
  const [req, setReq] = useState<InviteFileDialogRequest | null>(null)
  useEffect(() => {
    const onCustom = (e: Event) => {
      const detail = (e as CustomEvent<InviteFileDialogRequest>).detail
      if (detail) setReq(detail)
    }
    window.addEventListener(OPEN_EVENT, onCustom)
    const stop = onHeldEvent('open-invite-file', (event) => {
      const data = (event.data ?? {}) as InviteFileDialogRequest
      setReq({ ...data, defaultOrg: data.defaultOrg ?? defaultOrg })
    })
    return () => {
      window.removeEventListener(OPEN_EVENT, onCustom)
      stop?.()
    }
  }, [defaultOrg])
  // an invite file dropped anywhere nothing else takes it (a composer attaches it) is opened
  useEffect(() => {
    const files = (e: DragEvent) => !e.defaultPrevented && !!e.dataTransfer?.types.includes('Files')
    const over = (e: DragEvent) => { if (files(e)) e.preventDefault() }
    const drop = (e: DragEvent) => {
      const file = files(e) && e.dataTransfer?.files.length === 1 ? e.dataTransfer.files[0] : null
      if (!file || !(isInviteFileName(file.name) || isOrgtreeInviteName(file.name))) return
      e.preventDefault()
      void requestOfFile(file).then(setReq)
    }
    window.addEventListener('dragover', over)
    window.addEventListener('drop', drop)
    return () => { window.removeEventListener('dragover', over); window.removeEventListener('drop', drop) }
  }, [])

  if (!req) return null
  const dialog = isOrgtreeInviteName(req.fileName) ? <OrgtreeInviteDialog request={{ fileName: req.fileName, content: req.content, error: req.error }} close={() => setReq(null)} toast={toast} />
    : <InviteFileDialog
    request={req}
    fallbackOrg={defaultOrg}
    onClose={() => setReq(null)}
    onJoined={(msg) => {
      req.onJoined?.(msg)
      toast?.([msg])
    }}
  />
  const owner = req.owner
  return owner && owner !== document && owner.defaultView && !owner.defaultView.closed
    ? <SurfaceDocumentOwner owner={owner}>{dialog}</SurfaceDocumentOwner> : dialog
}

export function InviteFileDialog({ request, fallbackOrg, onClose, onJoined }: {
  request: InviteFileDialogRequest
  fallbackOrg: string | null
  onClose: () => void
  onJoined?: (message: string) => void
}) {
  const initialParse = request.error
    ? { ok: false as const, error: request.error }
    : parseInviteFilePreview(request.content ?? '')

  const preview: ParsedInvitePreview | null = initialParse.ok ? initialParse.preview : null
  const parseError = initialParse.ok ? '' : initialParse.error
  const needsAddress = Boolean(preview && preview.hubs.length === 0)

  const [step, setStep] = useState<'address' | 'confirm'>(needsAddress ? 'address' : 'confirm')
  const [hubAddress, setHubAddress] = useState('')
  const [orgs, setOrgs] = useState<OrgListEntry[]>([])
  const [loadingOrgs, setLoadingOrgs] = useState(true)
  const [selectedOrg, setSelectedOrg] = useState<string>(request.lockedOrg ?? request.defaultOrg ?? fallbackOrg ?? '')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')

  useEffect(() => {
    let alive = true
    if (request.lockedOrg) {
      setSelectedOrg(request.lockedOrg)
      setLoadingOrgs(false)
      return () => { alive = false }
    }
    setLoadingOrgs(true)
    listOrgs()
      .then((list) => {
        if (!alive) return
        const items = Array.isArray(list) ? list : []
        setOrgs(items)
        const preferred = request.defaultOrg ?? fallbackOrg ?? ''
        if (items.length === 1) {
          setSelectedOrg(items[0]!.slug)
        } else if (preferred && items.some(o => o.slug === preferred)) {
          setSelectedOrg(preferred)
        } else if (items.length > 0) {
          setSelectedOrg(items[0]!.slug)
        }
      })
      .catch(() => {
        if (alive && !selectedOrg && (request.defaultOrg ?? fallbackOrg)) {
          setSelectedOrg((request.defaultOrg ?? fallbackOrg)!)
        }
      })
      .finally(() => { if (alive) setLoadingOrgs(false) })
    return () => { alive = false }
  }, [request.lockedOrg, request.defaultOrg, fallbackOrg])

  if (parseError || !preview) {
    return <ProviderDialog title="Open invite file" busy={false} close={onClose}>
      <div className="ls-add" role="group" aria-label="Invite file error">
        {request.fileName && <SetRow label="File"><span className="mono-sm">{request.fileName}</span></SetRow>}
        <p role="alert" className="ask-warn">{parseError || 'This invite file could not be opened.'}</p>
        <div className="row"><button type="button" className="primary" onClick={onClose}>Close</button></div>
      </div>
    </ProviderDialog>
  }

  // Step 1 for address-less invite files: ask for the hub address first.
  if (step === 'address') {
    return <ProviderDialog title="Enter hub address" busy={busy} close={onClose}>
      <form className="ls-add" role="group" aria-label="Enter hub address for invite file" onSubmit={e => {
        e.preventDefault()
        if (!hubAddress.trim()) return
        setError('')
        setStep('confirm')
      }}>
        <SetBlock hint="This invite file does not include a hub address. Enter the hub address you want to try it against first — nothing is redeemed until you confirm on the next step." />
        {preview.label && <SetRow label="Invite label"><span>{preview.label}</span></SetRow>}
        {preview.expiresAt && <SetRow label="Expires"><span>{formatInviteExpiry(preview.expiresAt)?.text}</span></SetRow>}
        <SetRow label="Hub address">
          <input
            aria-label="Hub address"
            placeholder="https://hub.example.com or http://host:7370"
            value={hubAddress}
            autoFocus
            onChange={e => { setHubAddress(e.target.value); setError('') }}
          />
        </SetRow>
        {error && <p role="alert" className="ask-warn">{error}</p>}
        <div className="row">
          <button type="submit" className="primary" disabled={!hubAddress.trim()}>Continue</button>
          <button type="button" onClick={onClose}>Cancel</button>
        </div>
      </form>
    </ProviderDialog>
  }

  const displayAddresses = preview.hubs.length > 0 ? preview.hubs : [hubAddress.trim()]
  const canJoin = Boolean(!busy && selectedOrg && (preview.hubs.length > 0 || hubAddress.trim()))

  const submitJoin = async () => {
    if (!canJoin || !request.content) return
    setBusy(true)
    setError('')
    request.onTry?.({ busy: true })
    try {
      const res = await acceptHubInviteFile(
        selectedOrg,
        request.content,
        needsAddress ? hubAddress.trim() : undefined,
      )
      const label = res.hub_name ? `${res.hub_name} (${res.address})` : res.address
      const msg = res.reenabled
        ? `Invite redeemed and re-enabled ${label}`
        : res.already_connected
          ? `Invite redeemed and updated access token for ${label}`
          : `Joined ${label}`
      request.onTry?.({ busy: false, joined: res.address })
      onJoined?.(msg)
      onClose()
    } catch (e) {
      // it can hold words of the stranger's hub
      const why = strangersText((e as Error).message)
      setError(why)
      request.onTry?.({ busy: false, error: why })
    } finally {
      setBusy(false)
    }
  }

  return <ProviderDialog title="Join secure mail hub" busy={busy} close={onClose}>
    <div className="ls-add" role="group" aria-label="Confirm mail hub invite">
      {preview.hubName && <SetRow label="Hub name"><b>{preview.hubName}</b></SetRow>}
      <SetRow label={displayAddresses.length > 1 ? 'Hub addresses' : 'Hub address'}>
        <span className="mono-sm" data-streamer-field="ip">{displayAddresses.join(', ')}</span>
      </SetRow>
      {preview.label && <SetRow label="Invite label"><span>{preview.label}</span></SetRow>}
      {preview.expiresAt && <SetRow label="Expires"><span>{formatInviteExpiry(preview.expiresAt)?.text}</span></SetRow>}
      {!request.lockedOrg && <SetRow label="Organization"
        hint="Hub access tokens are saved for this Orgtree installation — other organizations can add this hub later without a new invite.">
        {loadingOrgs ? <span>Loading organizations…</span>
          : orgs.length === 0 ? <span role="alert" className="ask-warn">Create an organization first before joining a hub.</span>
            : <select aria-label="Organization" value={selectedOrg} disabled={busy}
                onChange={e => setSelectedOrg(e.target.value)}>
                {orgs.map(o => <option key={o.slug} value={o.slug}>{o.name || o.slug}</option>)}
              </select>}
      </SetRow>}
      {error && <p role="alert" className="ask-warn">{error}</p>}
      <div className="row">
        <button type="button" className="primary" disabled={!canJoin} onClick={() => { void submitJoin() }}>
          {busy ? 'Joining…' : 'Join'}
        </button>
        {needsAddress && <button type="button" disabled={busy} onClick={() => { setError(''); setStep('address') }}>Back</button>}
        <button type="button" disabled={busy} onClick={onClose}>Cancel</button>
      </div>
    </div>
  </ProviderDialog>
}

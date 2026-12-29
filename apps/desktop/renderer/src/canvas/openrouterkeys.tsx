// Several OpenRouter keys at once (docket use-several-openrouter-keys-at-once,
// ruling 2026-10-11). Every key is alike (user 2026-10-14 18:00Z, docket
// openrouter-keys-are-all-equal-no-unnumbered-prim): no key is the original
// or the primary, and every id is numbered (`openrouter-N`). This file is
// what the OpenRouter section (openrouter.tsx) lists them with:
//
//  - a row per key, in the key list's order: its name, id, verdict and spend
//    line, and three icon buttons (re-check · edit · remove);
//  - the shared name, harness and optional replacement form every key uses
//    in settings (each key has its own harness, user 2026-10-13).
// The section header owns its single add action for first and subsequent keys.
//
// Each key is its own account: agents are placed on it, Org settings ›
// Accounts ticks it per org, and the usage window shows its own card. The
// prepaid balance is the OpenRouter ACCOUNT's, so every key of one account
// shows the same "account balance". A secret crosses the wire once, inward:
// the dialogs only ever send a key, never show one.
//
// The forms open in the shared ProviderDialog (providerdialog.tsx).

import { useState } from 'react'
import {
  getOpenRouter, removeOpenRouterKey, setOpenRouterKeyEnabled, updateOpenRouterKey,
} from '../api'
import { AutorenewIcon, DeleteIcon, EditIcon } from '../icons'
import type { OpenRouterDoc, OpenRouterHarness, OpenRouterHarnessOption, OpenRouterKey } from '../types'
import { ProviderDialog } from './providerdialog'
import { SetToggle } from './settingskit'
import { HarnessOptions, HarnessesLink, absentWhy } from './harnesses'

type Run = (p: Promise<OpenRouterDoc>, ok: string) => void

/** one key's app-wide switch (user 2026-10-11 22:50: every key is
 *  individually disableable from Providers; Org settings › Accounts narrows
 *  it per org but cannot turn on a key switched off here). Reversible:
 *  nothing is deleted. Compact like an account's (user 2026-10-12 20:22Z):
 *  "Active" beside the key, its full name kept as the switch's name. */
export function KeyActive({ k, busy, run }: { k: OpenRouterKey; busy: boolean; run: Run }) {
  return <>
    <SetToggle label={`${k.name} active`} labelContent="Active" checked={k.enabled} disabled={busy}
      title={k.enabled
        ? 'Active: serves turns. Clear it and this key serves no new turns.'
        : 'Inactive: serves no new turns. Check it to use this key again.'}
      onChange={(on) => run(setOpenRouterKeyEnabled(k.id, on), `${k.name} ${on ? 'active' : 'inactive'}`)} />
    {!k.enabled && <div className="dim account-note">
      Inactive: its agents wait until it is active again or they move to another key.</div>}
  </>
}

/** a key's spend line: the reading's own row label (spend, cap, account
 *  balance), or why there is none */
function standingOf(k: OpenRouterKey): string {
  const label = k.limits.map((l) => l.label).filter(Boolean).join(' · ')
  if (k.connected === false) {
    const reason = k.reason ?? 'refused at openrouter.ai'
    return label ? `${label} · ${reason}` : reason
  }
  if (label) return label
  return k.connected == null ? 'not read at openrouter.ai yet' : 'no spend reported'
}

/** a key dialog's harness row: the CLIs that can drive OpenRouter agents
 *  here, the key's stored harness, the backend's sentence when there is no
 *  live choice, and (an edit) its agents pinned to their own harness */
export interface KeyHarnessField {
  value: string
  options: OpenRouterHarnessOption[]
  explain: string
  pinned: number
}

export function keyHarness(h: OpenRouterHarness, value: string, pinned = 0): KeyHarnessField {
  return { value, options: h.harnesses, explain: h.explain, pinned }
}

/** a harness id as people name it */
export function harnessName(options: OpenRouterHarnessOption[], id: string | undefined): string {
  return options.find((o) => o.id === id)?.label ?? id ?? ''
}

/** the name, the harness (an older backend sends none: no row) and, for an
 *  edit, an optional replacement key of one key. `save` gets the harness
 *  chosen, or undefined with no harness row. */
export function OpenRouterKeyDialog({ title, keyRequired, initialName, harness, busy, close, save }: {
  title: string
  keyRequired: boolean
  initialName: string
  harness?: KeyHarnessField
  busy: boolean
  close: () => void
  save: (name: string, key: string, harness?: string) => void
}) {
  const [name, setName] = useState(initialName)
  const [key, setKey] = useState('')
  const [picked, setPicked] = useState(harness?.value)
  const ready = !busy && (!keyRequired || !!key.trim())
  // a harness not installed is never sent: the key keeps what it has (an
  // add gets the default)
  const submit = () => { if (ready) save(name.trim(), key.trim(), missing ? undefined : picked) }
  // every supported harness is listed, the installed ones first and the
  // others greyed out and disabled (user 2026-10-13 22:20Z); a saved one no
  // longer installed stays the value, saying so, until another is picked
  const live = (harness?.options ?? []).filter((o) => o.available).length > 1
  const chosen = harness?.options.find((o) => o.id === picked)
  const missing = !!harness && !chosen?.available
  const changed = !keyRequired && !!harness && picked !== harness.value
  return <ProviderDialog title={title} busy={busy} close={close}>
    <div className="provider-key-form">
      <label htmlFor="openrouter-key-name">Name (optional)</label>
      <input type="text" id="openrouter-key-name" maxLength={80} autoComplete="off"
        placeholder="E.g. team budget" aria-label="OpenRouter key name"
        value={name} disabled={busy} onChange={(e) => setName(e.target.value)}
        onKeyDown={(e) => { if (e.key === 'Enter') submit() }} />
      {harness && <>
        <label htmlFor="openrouter-key-harness">Harness</label>
        <select id="openrouter-key-harness" aria-label="OpenRouter key harness" value={picked ?? ''}
          disabled={busy || !harness.options.some((o) => o.available)}
          onChange={(e) => setPicked(e.target.value)}>
          <HarnessOptions choices={harness.options.map((o) => ({ id: o.id, label: o.label, installed: o.installed ?? o.available, enabled: o.available,
            problem: o.problem, problem_text: o.problem_text }))} />
        </select>
        {missing && <div className="ask-warn-inline">
          {absentWhy({ ...chosen, label: harnessName(harness.options, picked) })}: agents on this key
          refuse to start until it is {chosen?.problem === 'broken' ? 'repaired' : 'installed'} or another harness is chosen.</div>}
        <div className="dim account-note">
          {!live && harness.explain ? `${harness.explain} ` : ''}
          {keyRequired
            ? 'The CLI that runs agents on this key.'
            : changed
              ? `Its agents move to ${harnessName(harness.options, picked)} at their next turn, on a fresh session that starts with a summary.`
              : 'The CLI that runs agents on this key. A change reaches them at their next turn.'}
          {harness.pinned > 0 && ` ${harness.pinned} ${harness.pinned === 1 ? 'agent has a harness of its own and keeps it' : 'agents have a harness of their own and keep it'}.`}
        </div>
        <HarnessesLink />
      </>}
      <label htmlFor="openrouter-key-secret">{keyRequired ? 'API key' : 'Replace the API key (optional)'}</label>
      <input data-streamer-field="secret" type="password" id="openrouter-key-secret" autoComplete="off" spellCheck={false}
        placeholder={keyRequired ? 'Paste an OpenRouter API key (sk-or-…)' : 'Leave empty to keep the current key'}
        aria-label="OpenRouter API key" value={key} disabled={busy}
        onChange={(e) => setKey(e.target.value)}
        onKeyDown={(e) => { if (e.key === 'Enter') submit() }} />
      <div className="ls-actions">
        <button type="button" className="acct-secondary-btn" disabled={!ready} onClick={submit}>Save</button>
        <button type="button" className="acct-secondary-btn" disabled={busy} onClick={close}>Cancel</button>
      </div>
    </div>
    <div className="acct-provenance">
      <span>a key is stored on this machine, never shown again</span>
      <span>with no name, a key is called by the label it has at openrouter.ai</span>
    </div>
  </ProviderDialog>
}

/** every key's row and settings, alike; the section header owns adding */
export function OpenRouterKeys({ doc, busy, run }: { doc: OpenRouterDoc; busy: boolean; run: Run }) {
  const h = doc.harness
  const [editing, setEditing] = useState<OpenRouterKey | null>(null)
  return <>
    {(doc.keys ?? []).map((k) => <div className="acct-line" key={k.id}>
      <span className="acct-gutter" />
      <div className="acct-row orr-keyrow">
        <div className="acct-main">
          <span className="acct-grip acct-ghost">⠿</span>
          <span className="acct-email orr-standing" title={`${k.name} (${k.id}) · ${standingOf(k)}`}>
            {k.name}<span className="dim"> ({k.id})</span>
            <span className={k.connected === false ? 'ask-warn-inline' : 'dim'}>
              {' · '}{k.connected ? 'connected' : k.connected === false ? 'not connected' : 'not checked yet'}
              {k.enabled ? '' : ' · inactive'}
            </span>
            {h && k.harness && <span className={k.harness_installed === false ? 'ask-warn-inline' : 'dim'}>
              {' · '}{harnessName(h.harnesses, k.harness)}{k.harness_installed === false ? ' (not installed)' : ''}</span>}
          </span>
          <button className="acct-btn" title="Re-check every key and its credit standing at openrouter.ai"
            disabled={busy} onClick={() => run(getOpenRouter(true), '')}>
            <AutorenewIcon fontSize="inherit" /></button>
          <button className="acct-btn" title="Rename this key, choose its harness or replace it" disabled={busy}
            aria-haspopup="dialog" onClick={() => setEditing(k)}><EditIcon fontSize="inherit" /></button>
          <button className="acct-btn acct-del"
            title="Remove this key — each agent on it moves to another OpenRouter key it may run on, or waits until one is added"
            disabled={busy} onClick={() => run(removeOpenRouterKey(k.id), `${k.name} removed`)}>
            <DeleteIcon fontSize="inherit" /></button>
        </div>
        <div className="acct-provenance">
          <span className={k.connected === false ? 'acct-dead' : ''}>{standingOf(k)}</span>
        </div>
        <KeyActive k={k} busy={busy} run={run} />
      </div>
    </div>)}
    {editing && <OpenRouterKeyDialog title={`Edit ${editing.name}`} keyRequired={false} initialName={editing.label ?? ''}
      harness={h && editing.harness ? keyHarness(h, editing.harness, editing.pinned_seats) : undefined}
      busy={busy} close={() => setEditing(null)}
      save={(name, key, picked) => {
        const moved = picked && picked !== editing.harness ? { harness: picked } : {}
        run(updateOpenRouterKey(editing.id, key ? { label: name, key, ...moved } : { label: name, ...moved }),
          key ? `${editing.id} replaced` : moved.harness && h
            ? `${editing.id} now runs on ${harnessName(h.harnesses, moved.harness)}` : `${editing.id} renamed`)
        setEditing(null)
      }} />}
  </>
}

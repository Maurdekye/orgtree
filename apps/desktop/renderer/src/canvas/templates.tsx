// Organization templates outside the create window (docket
// create-organizations-from-agent-layout-templates, user ruling 2026-10-09
// 22:51Z): App settings gets "restore default templates" and "open
// templates folder" beside the charter controls (the folder is the only
// source: the engine writes each built-in into it once, ruling 2026-10-10), and Org settings gets "Save
// as template" — a modal with a name and checkboxes for what to copy, which
// writes the file into ~/.orgtree/templates and offers it as a download.
import { useState } from 'react'
import { openTemplatesFolder, populateTemplates, saveOrgTemplate } from '../api'
import type { SavedTemplate, TemplateInclude } from '../api'
import { quickChatSnapshot } from '../quickchat'
import { localFolder, remoteFolderText, useRemoteHere } from '../remotehere'
import type { TreeNode, TreePayload } from '../types'
import { presetLinksWords, threadPresetPreview } from './hubthreads'
import { ModalOverPins } from './modalpin'
import { SetGroup, SetRow } from './settingskit'
import { useEsc } from './shared'
import '../shell/templatepicker.css'

export function TemplateDocumentsSetting() {
  const [busy, setBusy] = useState(false)
  const [result, setResult] = useState<{ dir: string; created: string[]; existing: string[] } | null>(null)
  const [error, setError] = useState('')
  const [openBusy, setOpenBusy] = useState(false)
  const [openError, setOpenError] = useState('')
  const run = () => {
    setBusy(true)
    populateTemplates()
      .then(r => { setResult(r); setError('') })
      .catch((e: Error) => { setResult(null); setError(e.message) })
      .finally(() => setBusy(false))
  }
  const openFolder = () => {
    setOpenBusy(true)
    setOpenError('')
    // in a window of an organization on a remote engine the folder is on that engine's computer
    localFolder(openTemplatesFolder)
      .then(res => { if (!res.ok) setOpenError('remote' in res ? res.error : `Could not open the templates folder: ${res.error || 'unknown error'}`) })
      .catch((e: Error) => setOpenError(`Could not open the templates folder: ${e.message || 'unknown error'}`))
      .finally(() => setOpenBusy(false))
  }
  return <SetGroup title="Organization templates"
    note="Starting layouts for a new organization, in ~/.orgtree/templates">
    <SetRow label="Restore default templates"
      hint="Writes back the built-in templates (devteam (claude), devteam (codex), devteam (muse), devteam (antigravity), Heavy dev shop) missing from your templates folder, including ones you deleted. Files you already have are never changed.">
      <button onClick={run} disabled={busy}>
        {busy ? 'Restoring…' : 'Restore'}
      </button>
      <button onClick={openFolder} disabled={openBusy} aria-label="Open templates folder" title="Open templates folder">
        {openBusy ? 'Opening…' : 'Open folder'}
      </button>
    </SetRow>
    {error && <p role="alert">Templates were not restored: {error} — press again to retry.</p>}
    {openError && <p role="alert">{openError}</p>}
    {result && !error && (
      <p className="dim">
        {result.created.length
          ? `Restored ${result.created.length} template${result.created.length === 1 ? '' : 's'}`
          : 'Nothing missing'}
        {result.existing.length ? ` · ${result.existing.length} already present and untouched` : ''}
        {` · ${result.dir}`}
      </p>
    )}
  </SetGroup>
}

/** The groups "Save as template" offers. The tree, names and tiers are
 *  always saved; accounts and folders belong to this computer and start off. */
const GROUPS: { key: keyof TemplateInclude; label: string; hint?: string }[] = [
  { key: 'charters', label: 'Charters, team charters and project summary' },
  { key: 'credits', label: 'Credits', hint: "each agent's spare credits" },
  { key: 'effort', label: 'Effort, fast mode and harness pin' },
  { key: 'tools', label: 'Tool switches, visibility and permission mode' },
  { key: 'org_md', label: 'org.md' },
  { key: 'quick_chat', label: 'Quick chat defaults', hint: 'the superior, model and effort it starts with here' },
  { key: 'settings', label: 'Org defaults and project queue/event settings',
    hint: 'grant caps, new-agent defaults, compaction and resume, plus project queue and event policy; never folders, accounts or hubs' },
  { key: 'watchdogs', label: 'Include watchdogs', hint: 'standing watches; node targets follow the new layout; credentials are never saved' },
  { key: 'machine_watchdogs', label: 'Include machine-specific watchdogs', hint: 'files, commands, processes, streams, MQTT and WebSocket; recreated paused so you can check their targets' },
  { key: 'audiences', label: 'Include audiences', hint: 'explicit grants between saved nodes, plus user and outside-mail access; shown before creation' },
  { key: 'accounts', label: 'Account binding', hint: 'this computer only; used where it can run, otherwise picked automatically' },
  { key: 'folders', label: 'Folder scopes', hint: "this computer only; trimmed to the new organization's folders" },
  { key: 'standing_notes', label: 'Scratch AGENTS.md files',
    hint: 'off by default; copies shared, team/project and personal notes into this template file. Include only secret-free notes. 16,000 UTF-8 bytes per file, 128,000 total; recognizable credentials are refused, not a guarantee for arbitrary text.' },
]
export const DEFAULT_INCLUDE: TemplateInclude = {
  charters: true, credits: true, effort: true, tools: true, org_md: true, accounts: false, folders: false, quick_chat: true, settings: true, standing_notes: false,
  watchdogs: true, machine_watchdogs: false, audiences: true,
}

/** Hand the saved file to the browser's download, as documents are. */
export function downloadTemplate(owner: Document, saved: SavedTemplate) {
  const url = window.URL.createObjectURL(new Blob([saved.content], { type: 'application/json' }))
  const anchor = owner.createElement('a')
  anchor.href = url
  anchor.download = saved.file
  owner.body.appendChild(anchor)
  try { anchor.click() } finally {
    anchor.remove()
    window.setTimeout(() => window.URL.revokeObjectURL(url), 30_000)
  }
}

/** the live agents' names, for the Quick chat snapshot's superior check */
export function liveNames(tree: TreePayload | undefined): Set<string> {
  const out = new Set<string>()
  const pending: TreeNode[] = [...(tree?.roots ?? [])]
  while (pending.length) {
    const n = pending.pop()!
    if (n.state === 'live') out.add(n.id)
    for (const child of n.children) pending.push(child)
  }
  return out
}

export function SaveTemplateModal({ slug, orgName, tree, close }: { slug: string; orgName: string;
  tree?: TreePayload; close: () => void }) {
  useEsc(close)
  const remote = useRemoteHere()
  const [name, setName] = useState(`${orgName} layout`)
  const [description, setDescription] = useState('')
  const [include, setInclude] = useState<TemplateInclude>(DEFAULT_INCLUDE)
  // "Include threads" (hub-threads.md section 10): off unless ticked; presets carry a thread's name and its links,
  // never the contact
  const [includeThreads, setIncludeThreads] = useState(false)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const [exists, setExists] = useState(false)
  const [saved, setSaved] = useState<SavedTemplate | null>(null)
  const save = (replace: boolean) => {
    if (busy || !name.trim()) return
    setBusy(true); setError(''); setExists(false)
    const live = liveNames(tree)
    saveOrgTemplate(slug, name.trim(), include, replace, description.trim(),
      quickChatSnapshot(slug, tree?.quick_chat, (n) => live.has(n)), includeThreads)
      .then(setSaved)
      .catch((e: Error) => {
        setError(e.message)
        setExists(/already exists/.test(e.message))
      })
      .finally(() => setBusy(false))
  }
  // what "Include threads" would save, shown before the save (the engine decides; this is the same rule)
  const savedNames = includeThreads ? liveNames(tree) : null
  const threadPreview = savedNames ? threadPresetPreview(tree?.org_inbox, (n) => savedNames.has(n)) : null
  return (
    <ModalOverPins><div className="overlay" onClick={close} onPointerDown={(e) => e.stopPropagation()}>
      <div className="settings content-height save-template" role="dialog" aria-modal="true"
        aria-label="Save as template" onClick={(e) => e.stopPropagation()}>
        <h3>Save “{orgName}” as a template</h3>
        {!saved ? (<>
          <label className="field-label" htmlFor="save-template-name">Template name</label>
          <input id="save-template-name" autoFocus value={name}
            onChange={(e) => setName(e.target.value)}
            onKeyDown={(e) => { if (e.key === 'Enter') save(false) }} />
          <label className="field-label" htmlFor="save-template-description">Description
            <span className="dim"> · optional, shown in the list when you create an organization</span></label>
          <textarea id="save-template-description" rows={2} value={description}
            placeholder="What this layout is for"
            onChange={(e) => setDescription(e.target.value)} />
          <div className="field-label">Include</div>
          <div className="save-template-groups">
            <label className="row org-check"><input type="checkbox" checked disabled /> Tree, names and tiers
              <span className="dim"> · always</span></label>
            {GROUPS.map((g) => (
              <label className={`row org-check${g.key === 'machine_watchdogs' ? ' save-template-subchoice' : ''}`} key={g.key}>
                <input type="checkbox" checked={!!include[g.key]} disabled={g.key === 'machine_watchdogs' && !include.watchdogs}
                  onChange={(e) => setInclude((i) => ({ ...i, [g.key]: e.target.checked }))} />
                <span className="save-template-label">{g.label}{g.hint && <span className="dim"> · {g.hint}</span>}</span>
              </label>
            ))}
            <label className="row org-check">
              <input type="checkbox" checked={includeThreads} onChange={(e) => setIncludeThreads(e.target.checked)} />
              <span className="save-template-label">Include threads<span className="dim"> · off by default; each thread's
                name with its binder and weak links, as presets. Never the contact: a preset binds nobody until it is
                used with one</span></span>
            </label>
            {threadPreview && (
              <div className="save-template-threads dim" role="status">
                {threadPreview.presets.length === 0
                  ? 'No open thread has a binder or a weak link among these agents and projects, so no preset would be saved.'
                  : threadPreview.presets.map((p, i) => <div key={`${p.name}/${i}`}>{p.name} {presetLinksWords(p)}</div>)}
                {threadPreview.dropped > 0 && <div>{threadPreview.dropped} more would be left out: a template holds 25 presets.</div>}
              </div>
            )}
          </div>
          <p className="dim">Never saved: mail, docket items, transcripts or watchdog credentials.
            Anything unticked takes the normal hire defaults when the template is used.</p>
          {error && <div className="ask-warn" role="alert">{error}</div>}
          <div className="row">
            {exists
              ? <button className="primary" disabled={busy} onClick={() => save(true)}>Replace it</button>
              : <button className="primary" disabled={busy || !name.trim()} onClick={() => save(false)}>
                {busy ? 'Saving…' : 'Save template'}</button>}
            <button onClick={close}>Cancel</button>
          </div>
        </>) : (<>
          <p>Saved <b>{saved.file}</b> with {saved.agents} agent{saved.agents === 1 ? '' : 's'} to your templates
            folder. It is offered under Starting layout when you create an organization.</p>
          <p className="dim save-template-path">{saved.path}</p>
          <p className="dim">{saved.watchdogs ?? 0} watchdogs · {saved.audiences ?? 0} explicit audience grants
            {saved.thread_presets ? ` · ${saved.thread_presets} thread preset${saved.thread_presets === 1 ? '' : 's'}` : ''}</p>
          {!!saved.warnings?.length && <div className="ask-warn" role="alert">{saved.warnings.join('; ')}</div>}
          {saved.problems.length > 0 && (
            <div className="ask-warn" role="alert">This template cannot be used as saved: {saved.problems.join('; ')}</div>)}
          <div className="row">
            <button className="primary" onClick={(e) => downloadTemplate(e.currentTarget.ownerDocument, saved)}>
              Download {saved.file}</button>
            {/* saved on the remote engine's computer: the path above is where; this computer has no such folder */}
            <button disabled={!!remote} title={remote ? remoteFolderText(remote.name, saved.path) : undefined}
              onClick={() => { void localFolder(openTemplatesFolder) }}>Open templates folder</button>
          </div>
        </>)}
      </div>
    </div></ModalOverPins>
  )
}

export function SaveTemplateSetting({ slug, orgName, tree }: { slug: string; orgName: string; tree?: TreePayload }) {
  const [open, setOpen] = useState(false)
  return <SetGroup title="Templates" note="~/.orgtree/templates">
    <SetRow label="Save as template"
      hint="Saves this organization's agents (tree, names and tiers, plus what you choose) as a starting layout for new organizations.">
      <button onClick={() => setOpen(true)}>Save as template…</button>
    </SetRow>
    {open && <SaveTemplateModal slug={slug} orgName={orgName} tree={tree} close={() => setOpen(false)} />}
  </SetGroup>
}

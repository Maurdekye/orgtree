// canvas/localmcp.tsx — App settings -> Other programs: whether a program on
// this computer, such as Claude Code, may act as the user over MCP
// (docs/rust-engine/local-mcp.md). Built like Remote access beside it: the
// settings kit's rows, the provider dialogs' frame and the shared confirmation.
import { useEffect, useState } from 'react'
import { SetBlock, SetGroup, SetRow, SetToggle } from './settingskit'
import { ConfirmModal } from './modals'
import { ProviderDialog } from './providerdialog'
import { ageTitle } from './listage'
import { validPort } from '../remoteaccess'
import { getLocalMcp, newLocalMcpKey, REMOVE_COMMAND, setLocalMcp, stateWord, useLocalMcp, type LocalMcpView, type MadeKey } from '../localmcp'
import type { ToastFn } from '../types'

const message = (e: unknown): string => e instanceof Error ? e.message : String(e)
const moment = (iso: string): string => {
  const at = new Date(iso)
  return Number.isNaN(at.getTime()) ? iso
    : at.toLocaleString([], { year: 'numeric', month: 'short', day: 'numeric', hour: '2-digit', minute: '2-digit' })
}

/** Text to take along whole: a command is longer than a row's chip, so it wraps on lines of its own. */
function Line({ text, secret, copy }: { text: string; secret?: boolean; copy: () => void }) {
  return <div className="copy-line">
    <code className="filepre" data-streamer-field={secret ? 'secret' : undefined}>{text}</code>
    <button type="button" onClick={copy}>Copy</button>
  </div>
}

export function LocalMcpSettings({ toast }: { toast: ToastFn }) {
  const pushed = useLocalMcp()
  // when the key was last used is not pushed: it is read when the user looks
  const [read, setRead] = useState<LocalMcpView | null>(null)
  const [busy, setBusy] = useState(false)
  const [note, setNote] = useState('')
  const [port, setPort] = useState('')
  const [made, setMade] = useState<MadeKey | null>(null)
  const [replacing, setReplacing] = useState(false)
  const current = pushed?.port
  useEffect(() => { if (current !== undefined) setPort(String(current)) }, [current])
  const offered = !!pushed
  useEffect(() => {
    if (!offered) return
    let alive = true
    getLocalMcp().then((view) => { if (alive) setRead(view) }, () => { /* the pushed value stays */ })
    return () => { alive = false }
  }, [offered, pushed])
  if (!pushed) return null
  const act = async (what: () => Promise<LocalMcpView>, said?: string) => {
    if (busy) return
    setBusy(true); setNote('')
    try {
      const view = await what()
      setRead(view)
      if (view.made) setMade(view.made)
      else if (said) toast([said])
    } catch (e) { setNote(message(e)) } finally { setBusy(false) }
  }
  const copy = (value: string, said: string) => {
    navigator.clipboard.writeText(value)
      .then(() => toast([said]))
      .catch(() => toast(['error: copy is unavailable; select the text and copy it']))
  }
  const wanted = Number(port)
  const key = pushed.key
  const used = read?.key && key && read.key.created_at === key.created_at ? read.key.last_used_at : null
  return <SetGroup title="Other programs"
    subtitle="A program on this computer, such as Claude Code, can create organizations and work with their agents as you, without using Orgtree's window.">
    <SetToggle label="Let other programs control Orgtree" checked={pushed.on} disabled={busy}
      onChange={(on) => { void act(() => setLocalMcp({ on }), on ? 'Programs with the key can now control Orgtree' : 'Other programs can no longer control Orgtree') }}
      hint="Whoever has the key can do nearly everything you can, including hiring agents that run commands on this computer. Only programs on this computer can connect." />
    {note && <SetBlock><p className="ask-warn" role="alert">{note}</p></SetBlock>}
    {pushed.reason && <SetBlock><p className="ask-warn" role="status">{pushed.reason}</p></SetBlock>}
    <SetRow label="Now">
      <span className={'chip' + (pushed.state === 'on' ? ' ok' : pushed.state === 'blocked' ? ' bad' : '')}>{stateWord(pushed)}</span>
      {pushed.on && <>
        <span className="chip mono">{pushed.url}</span>
        <button type="button" onClick={() => copy(pushed.url, 'Address copied')}>Copy</button>
      </>}
    </SetRow>
    {key && <SetRow label="Key" hint={<>Made <span title={ageTitle(key.created_at)}>{moment(key.created_at)}</span>. {used
      ? <>Last used <span title={ageTitle(used)}>{moment(used)}</span>.</> : 'Not used since Orgtree started.'} It was shown when it was made and can't be shown again.</>}>
      <button type="button" disabled={busy} onClick={() => setReplacing(true)}>New key...</button>
    </SetRow>}
    <SetRow label="Port" hint={`A number from 1024 to 65535. It is ${pushed.default_port} unless another program has that one. After a change, set the programs up again with the new address.`}>
      <input type="number" aria-label="Port for other programs" min={1024} max={65535} value={port} disabled={busy}
        onChange={(e) => setPort(e.target.value)} />
      <button type="button" disabled={busy || !validPort(wanted) || wanted === pushed.port}
        onClick={() => { void act(() => setLocalMcp({ port: wanted }), 'Port changed') }}>Change</button>
    </SetRow>
    {replacing && <ConfirmModal title="Make a new key?"
      body={<p>The old key stops working at once. Every program that uses it needs the new one.</p>}
      confirmLabel="Make a new key" close={() => setReplacing(false)}
      onConfirm={() => { setReplacing(false); void act(newLocalMcpKey) }} />}
    {made && <ProviderDialog title="Connect a program" busy={false} close={() => setMade(null)}>
      <div className="ls-add remote-add" role="group" aria-label="Connect a program">
        <SetBlock hint="The key is shown only now. Copy it before you close this." />
        <SetBlock label="Claude Code" hint="Run this line in a terminal, then start a new Claude Code session.">
          <Line text={made.command} secret copy={() => copy(made.command, 'Command copied')} />
        </SetBlock>
        <SetBlock label="Set it up before?" hint="Claude Code keeps one connection per name. Run this first to remove the old one.">
          <Line text={REMOVE_COMMAND} copy={() => copy(REMOVE_COMMAND, 'Command copied')} />
        </SetBlock>
        <SetBlock label="Another program" hint="Add an MCP server of type HTTP with this address, and send the key as Authorization: Bearer.">
          <Line text={pushed.url} copy={() => copy(pushed.url, 'Address copied')} />
          <Line text={made.key} secret copy={() => copy(made.key, 'Key copied')} />
        </SetBlock>
        <div className="ls-actions">
          <button type="button" className="acct-secondary-btn" onClick={() => setMade(null)}>Done</button>
        </div>
      </div>
    </ProviderDialog>}
  </SetGroup>
}

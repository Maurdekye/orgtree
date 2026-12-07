// Mounted check of rich formatting everywhere (USER 2026-12-07 md62b9e1f38ea, @item:orgtree/rich-formatting-everywhere-orgtree-renders-markd):
// the app's own stylesheet with four surfaces side by side, read by rich-everywhere-capture.cjs in dark and light:
// an agent's turn text in the desk transcript, a question whose option descriptions carry rich formatting (outside
// .md: newly styled), a mail row and an Attention mention row (one-line previews: the words, no markup).
// Synthetic text only; no network.
import React from 'react'
import { createRoot } from 'react-dom/client'
import { Msg } from '../src/canvas/desk'
import { AskCard } from '../src/canvas/asks'
import { MailRowView } from '../src/canvas/mail'
import { MentionRowView } from '../src/attention/mentionrow'
import type { AskInfo, ChatMessage } from '../src/types'
import { ORG, refs } from './fixtures/richdata'
import '../src/styles.css'

const NL = String.fromCharCode(10)
const turn = [
  'Build report for @alpha:',
  '',
  '> [!WARNING] Deploy freeze',
  '> No merges until the ==signing fix== lands.',
  '',
  '**Builds:** [3 passed]{.green} · [1 failed]{.red .hl} · [2 queued]{.gray}, and $x^2$ still renders.',
].join(NL)
const ask = {
  id: 'q1', node: 'alpha', kind: 'question', status: 'open', question: 'Which channel should the build go to ==first==?',
  options: [
    { label: 'Alpha', description: '[this computer only]{.green} · ==fastest==' },
    { label: 'Beta', description: 'everyone who opted in, [slower]{.orange .small}' },
  ],
} as AskInfo
const mailBody = ['> [!WARNING] Deploys frozen', '> until **Monday**, see @alpha', '', 'after ==it== [done]{.green}'].join(NL)
const at = new Date(Date.now() - 3 * 60_000).toISOString()

function Fixture() {
  React.useEffect(() => { document.body.dataset.ready = 'true' }, [])
  return <main className="rx-everywhere" style={{ display: 'grid', gap: 14, padding: 14, width: 860 }}>
    <section data-surface="transcript" className="desk"><Msg m={{ role: 'assistant', text: turn, seq: 1 } as ChatMessage} slug={ORG} nid="alpha" refs={refs} /></section>
    <section data-surface="question"><AskCard ask={ask} slug={ORG} toast={() => {}} refs={refs} /></section>
    <section data-surface="mailrow"><MailRowView m={{ id: 'rx-mail', from: 'alpha', kind: 'message', at, body: mailBody }} view={null} selected={false} party="alpha" onClick={() => {}} /></section>
    <section data-surface="mentionrow"><MentionRowView mention={{ id: '1:0', blurb: '==please== check [this]{.red} @user now', at }} party="alpha" selected={false} onClick={() => {}} /></section>
  </main>
}
createRoot(document.getElementById('root')!).render(<Fixture />)

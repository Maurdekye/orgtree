// Rich formatting in previews (USER 2026-12-07 md62b9e1f38ea, @item:orgtree/rich-formatting-everywhere-orgtree-renders-markd):
// a one-line preview shows a body's words without its markup, rich formatting included. A callout reads as its title
// (its kind's name when it has none), ==x== as x, [x]{.green} as x: never "[!WARNING]", "==" or "{.green" as typed.
// Rows that render Markdown on the one line (a folded question) keep their inline formatting but drop the callout marker.
import { mountView } from './harness'
import test from 'node:test'
import assert from 'node:assert/strict'
import { MailRowView } from '../src/canvas/mail'
import { MentionRowView } from '../src/attention/mentionrow'
import { oneLine } from '../src/attention/feed'
import { firstLine } from '../src/canvas/askfold'
import { RICH_CALLOUT } from './fixtures/richformat'
import { mailRefLabel } from '../src/canvas/mailrefs'
import { forwardBrief } from '../src/canvas/forwardmail'
import { authoredUserLabel } from '../src/events/segments'
import { mailRow, requestEvent } from './youpreview-fixture'

const RAW = /\[!(note|tip|important|warning|caution)\]|==|\{\.|\]\{/i

function plainOk(text: string | null | undefined, what: string) {
  assert.ok(text, `${what}: some text`)
  assert.ok(!RAW.test(text!), `${what}: no rich markup as typed: ${JSON.stringify(text)}`)
}

test('a mail row preview drops rich markup: the callout reads as its title', async t => {
  const v = await mountView(<MailRowView m={{ id: 'rx-mail', from: 'lead', kind: 'message', at: new Date().toISOString(), body: RICH_CALLOUT }}
    view={null} selected={false} party="lead" onClick={() => {}} />, el => el)
  t.after(() => v.unmount())
  const text = v.el.querySelector('.mail-preview-text')?.textContent
  plainOk(text, 'mail row')
  assert.ok(text!.startsWith('Deploys frozen: until Monday, see @alpha after it done'), JSON.stringify(text))
})

test('an Attention mention row drops rich markup around @user', async t => {
  const v = await mountView(<MentionRowView mention={{ id: '1:0', blurb: '==please== check [this]{.red} @user now', at: new Date().toISOString() }}
    party="worker-a" selected={false} onClick={() => {}} />, el => el)
  t.after(() => v.unmount())
  const text = v.el.querySelector('.mail-preview-text')?.textContent
  plainOk(text, 'mention row')
  assert.equal(text, 'please check this @user now')
})

test('Attention rows (oneLine) drop rich markup', () => {
  plainOk(oneLine(RICH_CALLOUT), 'oneLine')
  assert.equal(oneLine('> [!NOTE]\n> body text'), 'Note: body text', 'a callout with no title reads as its kind')
  assert.equal(oneLine('a [b]{.nope} c'), 'a [b]{.nope} c', 'a span with an unknown class stays as typed, as it renders')
})

test('a folded question keeps its inline Markdown but drops the callout marker', () => {
  assert.equal(firstLine(RICH_CALLOUT), 'Deploys frozen')
  assert.equal(firstLine('> [!TIP]\n> try **this**'), 'Tip')
  assert.equal(firstLine('Ship ==today== [ok]{.green}'), 'Ship ==today== [ok]{.green}', 'inline rich formatting stays for inlineMd()')
})

// ---- bounce (@agy-stall-neon 2026-12-07, m13cd57eaa54a): three more one-line previews read the body through plainMd
const NL = String.fromCharCode(10)
const CALLOUT_FIRST = '> [!WARNING] Deploys frozen' + NL + '> until ==Monday== [ok]{.green}'

test('a @mail: link label drops rich markup: a callout reads as its title', () => {
  for (const [body, label] of [
    [CALLOUT_FIRST, 'Deploys frozen: unti…'],
    ['==urgent== [fix]{.red} now', 'urgent fix now'],
    ['[3 passed]{.green} and ==ok==', '3 passed and ok'],
  ] as const) {
    const got = mailRefLabel(body)
    plainOk(got, 'mail label')
    assert.equal(got, label, JSON.stringify(body))
  }
})

test('a forward\'s row line drops rich markup in the forwarded text', () => {
  const item = { id: 'm1', box: 'user', from: 'lead', to: '@user', at: '2026-11-20T10:00:00.000Z', kind: 'message', text: CALLOUT_FIRST, files: 0 }
  const got = forwardBrief({ forward: { note: '', items: [item] } })
  plainOk(got, 'forward brief')
  assert.equal(got, 'Forwarded: Deploys frozen: until Monday ok')
})

test('the pinned "you:" chip reads the user\'s message without rich markup, a callout first or after an intro', () => {
  const label = (body: string) => authoredUserLabel([{ kind: 'mail', rows: [mailRow(requestEvent(body), 'r-' + body.length)] }], 'operator')
  assert.equal(label(CALLOUT_FIRST), 'Deploys frozen: until Monday ok')
  assert.equal(label('Intro line' + NL + NL + CALLOUT_FIRST), 'Intro line Deploys frozen: until Monday ok')
})

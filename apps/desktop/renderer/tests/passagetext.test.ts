// passagetext.test.ts — a quote never hides or changes the words somebody picked (review of the passage quotes, 2026-12-31:
// a quoted code block read "[code]", `__init__.py` read "init.py", an opened list ran together in one line).
import './harness'   // a page for the selection map, and the shared guard
import test from 'node:test'
import assert from 'node:assert/strict'
import { passageLine, passageText } from '../src/canvas/passagetext'
import { selectedSourceRange } from '../src/canvas/selectionmap'
import { md } from '../src/canvas/shared'
import { selectionSnapshot } from '../src/replySelection'

const snap = (part: string, excerpt: string, prefix = '', suffix = '') => ({ version: 1 as const, revision: 1, excerpt, prefix, suffix,
  state: 'exact' as const, selector: { part, projection: 'source-v1' as const, unit: 'unicode-scalar' as const, expected_sha256: 'a'.repeat(64), start: 0, end: 1 } })

test('a quoted code block shows its code, with its lines and indentation', () => {
  const code = snap('mail.body', 'Run this:\n\n```python\nfor x in y:\n    print(x)\n```')
  assert.equal(passageText(code), 'Run this:\n\nfor x in y:\n    print(x)')
  assert.equal(passageLine(code), 'Run this: for x in y: print(x)')
})

test('tool details and titles are plain text: unchanged, indentation and underscores included', () => {
  const out = '    __init__.py\n    **not bold**\n\n\n  # not a heading'
  for (const part of ['tool.result', 'tool.input', 'document.title', 'work_item.title']) assert.equal(passageText(snap(part, out)), out)
  assert.equal(passageLine(snap('tool.result', out)), '__init__.py **not bold** # not a heading')
})

test('paragraphs and lists keep their lines; only the marks go', () => {
  const text = '## Two **steps**\n\nFirst *read* it.\nThen `run` it.\n\n- one\n- two\n  - nested\n\n3. three\n4. four'
  assert.equal(passageText(snap('document.body', text)), 'Two steps\n\nFirst read it.\nThen run it.\n\n• one\n• two\n  • nested\n\n3. three\n4. four')
})

test('a piece of a code block or of an inline code is code, although its marks were not picked', () => {
  assert.equal(passageText(snap('text', 'a**b**c', 'Look:\n```js\nconst x = ', '\n```\n')), 'a**b**c')
  assert.equal(passageText(snap('text', 'a**b**c', 'x'.repeat(200), ' + 1\n```\nDone.')), 'a**b**c', 'the opening fence is further up')
  assert.equal(passageText(snap('text', '*args', 'call it with `f(', ')` instead')), '*args')
  assert.equal(passageText(snap('text', '**bold**', '```\ncode\n```\n', ' and more')), 'bold', 'after a closed block it is Markdown again')
})

test('nothing is lost: names with underscores, HTML, link addresses of their own, tables, formulas', () => {
  for (const [source, shown] of [['see __init__.py now', 'see __init__.py now'], ['a <b>tag</b>', 'a <b>tag</b>'], ['[ref]: https://example.invalid', '[ref]: https://example.invalid'],
    ['| a | b |\n| --- | --- |\n| 1 | 2 |', 'a | b\n1 | 2'], ['so $x^2$ is', 'so $x^2$ is'], ['read [the plan](https://example.invalid)', 'read the plan'], ['---', '---'],
    ['- [x] done\n- [ ] open', '• [x] done\n• [ ] open']] as const) {
    assert.equal(passageText(snap('text', source)), shown)
  }
})

// A passage may start or end inside a mark: picking from the first bold word on starts after its "**" (found in the real app,
// 2026-12-31: "Board density:** Should starter puzzles…"). The saved text around it says so.
for (const mark of ['**', '__', '*', '_', '~~', '`']) test(`no half of ${mark} is left when a passage starts or ends inside it`, () => {
  const line = `Before ${mark}Board density:${mark} should it be ${mark}easy or hard${mark} at first.`
  const pick = (from: string, to: string) => {
    const start = line.indexOf(from), end = line.indexOf(to) + to.length
    return passageText(snap('text', line.slice(start, end), 'Intro.\n\n' + line.slice(0, start), line.slice(end) + '\n\nNext part.'))
  }
  assert.equal(pick('Board density:', 'should it be'), 'Board density: should it be', 'starts inside')
  assert.equal(pick('should it be', 'easy or'), 'should it be easy or', 'ends inside')
  assert.equal(pick('density:', 'easy'), 'density: should it be easy', 'both, inside two different ones')
  assert.equal(pick('density', 'density'), 'density', 'wholly inside one')
})

test('marks that were picked whole, or are no marks at all, are treated as before', () => {
  assert.equal(passageText(snap('text', '**Board:** yes', 'Is it ', ' then?')), 'Board: yes')
  assert.equal(passageText(snap('text', '**"Quoted"**', 'He said ', ' twice.')), '"Quoted"')
  assert.equal(passageText(snap('text', 'see __init__.py', 'Please ', ' first.')), 'see __init__.py')
  assert.equal(passageText(snap('text', '__init__.py', 'Please see ', ' first.')), '__init__.py')
  assert.equal(passageText(snap('text', 'src/*', 'Look in ', ' for it.')), 'src/*')
  assert.equal(passageText(snap('text', '* 3 = 6', 'And 2 ', ' is right.')), '* 3 = 6')
  assert.equal(passageText(snap('text', 'a_b_c', 'The name ', ' stays.')), 'a_b_c')
})

test('a passage that starts inside bold text of a list item keeps the items after it', () => {
  assert.equal(passageText(snap('document.body', 'Scope:** trim it\n- **Sound:** later', '1. x\n\n- **', ' on')), 'Scope: trim it\n• Sound: later')
  assert.equal(passageText(snap('document.body', '- one\n- **two', 'List:\n\n', '** more\n- three')), '• one\n• two')
})

test('whatever words the reader marks, the quote shows exactly those (every word range, through the real selection map)', () => {
  const sources = ['**Board density:** Should *starter puzzles* open with ~~clustered~~ pairs or `scattered obstacles`?',
    'One **bold *and italic* inside** and __under *mixed* lines__ here.', 'Read [the **whole** plan](https://example.invalid/a_b) or `a*b*c` first, then ==go on== now.',
    'Plain start **"quoted":** then (**in brackets**) and _done_.', '- **Scope:** trim it today\n- Sound `off` at *start* only', '## A **big** heading here']
  let checked = 0
  for (const source of sources) {
    const root = document.createElement('div'); root.innerHTML = md(source).__html; document.body.append(root)
    const words: [Text, number, number][] = [], walker = document.createTreeWalker(root, 4)
    for (let n = walker.nextNode() as Text | null; n; n = walker.nextNode() as Text | null) for (const m of n.data.matchAll(/\S+/g)) words.push([n, m.index, m.index + m[0].length])
    for (let a = 0; a < words.length; a++) for (let b = a; b < words.length; b++) {
      const range = document.createRange(); range.setStart(words[a]![0], words[a]![1]); range.setEnd(words[b]![0], words[b]![2])
      const at = selectedSourceRange(root, source, range)
      if (!at) continue
      const selector = { part: 'text', projection: 'source-v1' as const, unit: 'unicode-scalar' as const, expected_sha256: 'a'.repeat(64), ...at }
      const same = (text: string) => text.replace(/[•\s]+/g, ' ').trim()
      assert.equal(same(passageText(selectionSnapshot(source, selector, 1))), same(range.toString()), `${source} [${at.start}, ${at.end}]`)
      checked++
    }
    root.remove()
  }
  assert.ok(checked > 300, `${checked} ranges checked`)
})

test('an indented paragraph or inner list of a list item is no code block', () => {
  const of = (source: string, from: string, to: string, near = 256) => {
    const start = source.indexOf(from), end = source.indexOf(to, start) + to.length
    return passageText(snap('text', source.slice(start, end), source.slice(Math.max(0, start - near), start), source.slice(end, end + near)))
  }
  const steps = '1. First step\n\n    **Fix:** change the `limit` first, then **save** it\n    and **restart** the app.\n\n2. Second step'
  assert.equal(of(steps, 'Fix:', 'change the'), 'Fix: change the')
  assert.equal(of(steps, 'first,', 'save** it'), 'first, then save it')
  assert.equal(of(steps, 'change the', 'restart'), 'change the limit first, then save it\nand restart')
  const inner = '- Outer\n\n    - **Sound:** later\n    - **Theme:** now\n\nEnd.'
  assert.equal(of(inner, 'Sound:', 'now'), 'Sound: later\n• Theme: now')
  // the saved text is cut at 256 bytes, here just before the indentation: the list above is out of sight
  const long = `1. ${'word '.repeat(60)}\n\n    ${'x'.repeat(230)} **Fix:** change the limit.`
  assert.equal(of(long, 'Fix:', 'change', 256), 'Fix: change')
  // indented code stays as typed when nothing above makes it part of a list
  assert.equal(of('Look:\n\n    a = b**2 + c**2\n\nDone.', 'b**2', 'c**2'), 'b**2 + c**2')
})

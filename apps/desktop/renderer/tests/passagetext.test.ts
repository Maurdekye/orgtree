// passagetext.test.ts — a quote never hides or changes the words somebody picked (review of the passage quotes, 2026-12-31:
// a quoted code block read "[code]", `__init__.py` read "init.py", an opened list ran together in one line).
import './testguard.mjs'
import test from 'node:test'
import assert from 'node:assert/strict'
import { passageLine, passageText } from '../src/canvas/passagetext'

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

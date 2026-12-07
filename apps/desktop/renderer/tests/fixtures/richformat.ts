// Node half of the shared fixture: the data lives in richdata.ts (browser-safe), the assertion helper here.
import assert from 'node:assert/strict'
export { ORG, RICH, RICH_CALLOUT, RICH_DISPLAY, world, opened, onOpen, refs } from './richdata'

/** Assertions (a)-(d) of spec §6 on a rendered surface. `mentions` limits the
 *  chip check to the kinds the surface supports (default: agent, item, doc). */
export function expectRich(root: Element, opts: { mentions?: string[] } = {}) {
  assert.ok(root.querySelector('strong'), '(a) Markdown: a <strong> exists')
  assert.ok(root.querySelector('.katex'), '(b) LaTeX: the inline formula rendered as .katex')
  const text = root.textContent ?? ''
  assert.ok(text.includes('$5'), '(b) a literal $5 stays text')
  assert.ok(text.includes('${HOME}'), '(b) a literal ${HOME} stays text')
  const tokens = [...root.querySelectorAll('[data-ref-token]')].map(c => c.getAttribute('data-ref-token'))
  for (const t of opts.mentions ?? ['@alpha', '@proj-one', '@item:t/sample-item', '@doc:t/sample-doc']) {
    assert.ok(tokens.includes(t), `(c) a chip for ${t}; chips present: ${tokens.join(', ') || 'none'}`)
  }
  const code = [...root.querySelectorAll('code')].find(c => c.textContent?.includes('@agent-in-code'))
  assert.ok(code, '(c) the code span keeps its text')
  assert.ok(!code!.querySelector('[data-ref-token]') && !code!.querySelector('.katex'),
    '(c) no chip and no formula inside the code span')
  assert.ok(text.includes('a < b & "c"'), '(d) the literal `a < b & "c"` is visible')
  assert.ok(!text.includes('&lt;') && !text.includes('&amp;'), '(d) no escaped entity text is visible')
  expectRichFormat(root)
}

/** (e) rich formatting: ==marked== is a highlight and [ok]{.green .big} a coloured span, inside an
 *  element of class `md` (the theme's rich-formatting rules are scoped to it), and none of the
 *  markup is left as typed. */
export function expectRichFormat(root: Element) {
  const mark = [...root.querySelectorAll('mark.rx-hl')].find(m => m.textContent === 'marked')
  assert.ok(mark, '(e) ==marked== renders as <mark class="rx rx-hl">')
  const span = [...root.querySelectorAll('span.rx-green.rx-big')].find(m => m.textContent === 'ok')
  assert.ok(span, '(e) [ok]{.green .big} renders as a green, big span')
  for (const el of [mark!, span!]) assert.ok(el.closest('.md, .rx-scope'), `(e) the ${el.tagName.toLowerCase()} sits inside .md or .rx-scope (every RefMdBody), where its theme rules apply`)
  const text = root.textContent ?? ''
  assert.ok(!text.includes('==marked==') && !text.includes('{.green'), '(e) no rich markup left as typed')
}

/** (f) a callout (RICH_CALLOUT): a tinted box with its title, its body rendered, inside .md. */
export function expectCallout(root: Element) {
  const box = root.querySelector('.callout.co-warning')
  assert.ok(box, '(f) the callout renders as .callout.co-warning')
  assert.ok(box!.closest('.md, .rx-scope'), '(f) the callout sits inside .md or .rx-scope, where its theme rules apply')
  assert.equal(box!.querySelector('.callout-h')?.textContent, 'Deploys frozen', '(f) its title')
  assert.ok(box!.querySelector('strong'), '(f) its body is Markdown')
  const text = root.textContent ?? ''
  assert.ok(!text.includes('[!WARNING]'), '(f) the marker is not left as typed')
  assert.ok([...root.querySelectorAll('mark.rx-hl')].some(m => m.textContent === 'it'), '(f) and the highlight after it')
}

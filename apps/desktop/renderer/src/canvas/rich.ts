// Rich messages: structure and emphasis in any Markdown body, the same for people and agents,
// written as plain text so a reader without this still shows something legible. No new format.
//   > [!WARNING] Optional title      a callout (GitHub's alert syntax): NOTE TIP IMPORTANT WARNING CAUTION
//   ==text==                          a highlight
//   [text]{.red .big}                 a span from a closed list of classes (pandoc's bracketed span)
// SHARED RULES: a copy of Hubchat's src/lib/rich.ts (orgtree-hubchat, taken in from Itamar's patch at
// d9d17bd), kept identical in behaviour so both apps render a body the same way; change both together
// (docs/rich-messages.md). Pure rules, no DOM: markdownmath.ts registers them with marked.

export const CALLOUTS = ['note', 'tip', 'important', 'warning', 'caution'] as const
export type Callout = (typeof CALLOUTS)[number]
export const CALLOUT_LABEL: Record<Callout, string> = { note: 'Note', tip: 'Tip', important: 'Important', warning: 'Warning', caution: 'Caution' }

/** The only classes a span may name: theme colours, a highlight and two sizes. Anything else
 *  leaves the whole span as typed, so a typo shows rather than vanishing. */
export const SPAN_COLORS = ['red', 'orange', 'yellow', 'green', 'blue', 'purple', 'gray'] as const
export const SPAN_CLASSES: ReadonlySet<string> = new Set([...SPAN_COLORS, 'hl', 'big', 'small'])

// ---- cost rule -------------------------------------------------------------
// marked calls an extension's `start` once per text token on the REST of the body. A `start` is
// therefore only a cheap hint (the first plausible place) and never validates later candidates:
// validating there made one 32 KB message take 26 s to render in Hubchat. The tokenizers decide,
// and each costs at most about the distance to what it finds (a highlight looks at most HL_MAX
// characters ahead). tests/richmessages.test.ts bounds every rule on 64 KB of adversarial text.

// ---- code spans keep their precedence ----------------------------------------
// A highlight or span never ends inside a code span. Code spans pair backtick runs of EQUAL
// length (`` a ` b `` is one span), so the state is the length of the run that opened the span
// still open, or 0. A run that never closes keeps the state open: such text stays as typed.
const tickStep = (open: number, run: number): number => open === 0 ? run : open === run ? 0 : open

/** The open code-span run length after `s` (0: every code span in it is closed). Linear. */
export function openTicks(s: string): number {
  let open = 0
  for (let i = 0; i < s.length; i++) {
    if (s[i] !== '`') continue
    let j = i
    while (s[j + 1] === '`') j++
    open = tickStep(open, j - i + 1)
    i = j
  }
  return open
}

// ---- callouts -------------------------------------------------------------

export interface CalloutMatch { raw: string; kind: Callout; title: string; body: string }

// the marker line, then every following line that is still quoted (no lazy continuation)
const CALLOUT_RE = /^ {0,3}> ?\[!(note|tip|important|warning|caution)\][^\S\n]*([^\n]*)(?:\n|$)((?: {0,3}>[^\n]*(?:\n|$))*)/i

/** A callout at the very start of `src`, or undefined. */
export function calloutAt(src: string): CalloutMatch | undefined {
  const m = CALLOUT_RE.exec(src)
  if (!m) return undefined
  const body = m[3]!.split('\n').map(l => l.replace(/^ {0,3}> ?/, '')).join('\n').replace(/\n+$/, '')
  return { raw: m[0], kind: m[1]!.toLowerCase() as Callout, title: m[2]!.trim(), body }
}

/** Where the next callout may start (a `[!KIND]` marker at the start of a quote line). A hint. */
export function calloutStart(src: string): number | undefined {
  for (let at = src.indexOf('[!'); at !== -1; at = src.indexOf('[!', at + 2)) {
    // the quote prefix is at most 5 characters, so look back no further (a long line of `[!` stays linear)
    const from = Math.max(0, at - 6)
    const q = /(^|\n) {0,3}> ?$/.exec(src.slice(from, at))
    if (q && (q[1] || from === 0) && /^\[!(?:note|tip|important|warning|caution)\]/i.test(src.slice(at, at + 12))) return from + q.index + q[1]!.length
  }
  return undefined
}

// ---- highlight: ==text== --------------------------------------------------
// Text right inside both marks; the closing mark is not followed by a word character or another
// `=`, so `a == b`, `x==y==z` and `===` stay text. At most HL_MAX characters, on one line, and it
// never ends inside a code span (the closing mark after it wins, or it stays as typed).

export const HL_MAX = 1000

export interface HighlightMatch { raw: string; text: string }
export function highlightAt(src: string): HighlightMatch | undefined {
  if (!src.startsWith('==') || src.length < 5 || /[\s=]/.test(src[2]!)) return undefined
  const limit = Math.min(src.length, 2 + HL_MAX)
  let open = 0
  for (let i = 2; i < limit; i++) {
    const c = src[i]!
    if (c === '\n') return undefined
    if (c === '`') {
      let j = i
      while (src[j + 1] === '`') j++
      open = tickStep(open, j - i + 1)
      i = j
    }
    // the text's last character is src[i]: not blank, `=` or a backslash; then `==`, then no word or `=`
    if (open === 0 && !/[\s=\\]/.test(src[i]!) && src[i + 1] === '=' && src[i + 2] === '=' && !/[=\w]/.test(src[i + 3] ?? '')) {
      const text = src.slice(2, i + 1)
      return { raw: '==' + text + '==', text }
    }
  }
  return undefined
}

/** Where the next highlight may start: a `==` not escaped or glued to a word or another `=`
 *  before it, with text right after it. A hint: it never looks for the closing mark. */
export function highlightStart(src: string): number | undefined {
  for (let at = src.indexOf('=='); at !== -1; at = src.indexOf('==', at + 1)) {
    const before = at > 0 ? src[at - 1]! : ''
    const after = src[at + 2] ?? ''
    if (before === '\\' || /[=\w]/.test(before) || after === '' || /[\s=]/.test(after)) continue
    return at
  }
  return undefined
}

// ---- span: [text]{.class ...} --------------------------------------------

export interface SpanMatch { raw: string; text: string; classes: string[] }

// one level of brackets inside, so `[see [1]]{.gray}` works; no line breaks
const SPAN_RE = /^\[((?:[^[\]\n\\]|\\.|\[[^[\]\n]*\])+)\]\{((?:[^\S\n]*\.[a-z]+)+)[^\S\n]*\}/

export function spanAt(src: string): SpanMatch | undefined {
  const m = SPAN_RE.exec(src)
  if (!m) return undefined
  const classes = m[2]!.trim().split(/\s+/).map(c => c.slice(1))
  if (!classes.every(c => SPAN_CLASSES.has(c)) || openTicks(m[1]!) !== 0) return undefined
  return { raw: m[0], text: m[1]!, classes: [...new Set(classes)] }
}

/** Where the next span may start: an unescaped `[`. A hint (marked's own text already stops at
 *  every bracket); spanAt decides, so links and unknown classes stay as they were. */
export function spanStart(src: string): number | undefined {
  for (let at = src.indexOf('['); at !== -1; at = src.indexOf('[', at + 1)) if (at === 0 || src[at - 1] !== '\\') return at
  return undefined
}

/** The CSS classes a span renders with: `rx` plus `rx-<class>`, in a fixed order. */
export function spanClassName(classes: string[]): string {
  return ['rx', ...[...SPAN_CLASSES].filter(c => classes.includes(c)).map(c => 'rx-' + c)].join(' ')
}

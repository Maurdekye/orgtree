import { Marked, type Token, type TokenizerAndRendererExtension, type TokenizerExtension, type Tokens } from 'marked'
import katex from 'katex'
import { CALLOUT_LABEL, calloutAt, calloutStart, highlightAt, highlightStart, spanAt, spanClassName, spanStart, type Callout } from './rich'

const escapeHtml = (text: string) => text.replace(/&/g, '&amp;').replace(/</g, '&lt;')
  .replace(/>/g, '&gt;').replace(/"/g, '&quot;').replace(/'/g, '&#39;')

interface MathToken extends Tokens.Generic { type: 'mathInline' | 'mathBlock'; raw: string; text: string; display: boolean }

// Called by Markdown's lexer, so fenced/indented code and backtick spans retain
// their ordinary precedence. Unfinished delimiters remain normal Markdown.
function mathToken(src: string, block: boolean): MathToken | undefined {
  const open = block ? (src.startsWith('$$') ? '$$' : src.startsWith('\\[') ? '\\[' : '')
    : src.startsWith('$$') ? '$$' : src.startsWith('\\[') ? '\\['
      : src.startsWith('\\(') ? '\\(' : src.startsWith('$') ? '$' : ''
  if (!open) return
  const display = open === '$$' || open === '\\['
  const close = open === '\\[' ? '\\]' : open === '\\(' ? '\\)' : open
  if (open === '$' && (!src[1] || /[\s$]/.test(src[1]!))) return
  if (open === '$' && /[({]/.test(src[1]!)) return // shell ${VAR} and $(command)
  let end = open.length
  for (; end < src.length; end++) {
    if (!display && /[\r\n]/.test(src[end]!)) return
    if (!src.startsWith(close, end)) continue
    // A dollar escaped with an odd number of backslashes is part of LaTeX.
    if (close[0] === '$') {
      let slashes = 0
      for (let i = end - 1; i >= 0 && src[i] === '\\'; i--) slashes++
      if (slashes % 2) continue
    }
    break
  }
  if (end >= src.length) return
  const text = src.slice(open.length, end)
  if (!text.trim()) return
  if (open === '$') {
    if (/\s/.test(text.at(-1)!) || /[\w$]/.test(src[end + 1] ?? '')) return
    // Bare amounts and shell identifiers are deliberately conservative. Use
    // explicit \(...\) for uppercase identifiers or numeric-only formulas.
    if (/^\d[\d.,]*(?:\s|$)/.test(text) || /^[A-Z_][A-Z0-9_]*$/.test(text)) return
  }
  const raw = src.slice(0, end + close.length)
  if (block && src.slice(raw.length).match(/^[^\S\n]*\S/)) return
  return { type: block ? 'mathBlock' : 'mathInline', raw, text, display }
}

const renderMath = (token: MathToken) => {
  // escapeAngles has already escaped prose '<'. Restore that one transform
  // for the LaTeX parser; generated output still passes through DOMPurify.
  const text = token.text.replace(/&lt;/g, '<')
  try {
    return katex.renderToString(text, { displayMode: token.display, output: 'htmlAndMathml',
      throwOnError: true, trust: false, strict: 'error', maxExpand: 1000, maxSize: 20,
      macros: {} })
  } catch {
    return escapeHtml(token.raw.replace(/&lt;/g, '<'))
  }
}

const inline: TokenizerExtension = {
  name: 'mathInline', level: 'inline',
  // A cheap HINT (rich.ts, cost rule): marked calls this once per text token on the rest of the
  // body, so it never validates candidates with mathToken: that made 64 KB of " $a *b*" take 7 s.
  // It returns the first plausible opener; the tokenizer decides, and text it declines is merged back.
  start(src) {
    // Do not stop Markdown text at an embedded shell/currency marker (US$5).
    for (const m of src.matchAll(/\$|\\[([]/g)) {
      if (m.index! > 0 && /[\w\\]/.test(src[m.index! - 1]!)) continue
      if (m[0] === '$' && (src[m.index! + 1] === undefined || /[\s$({]/.test(src[m.index! + 1]!))) continue
      return m.index
    }
  },
  tokenizer(src) { return mathToken(src, false) },
}
const block: TokenizerExtension = {
  name: 'mathBlock', level: 'block',
  start(src) { const m = /(?:^|\n)(?=\$\$|\\\[)/.exec(src); return m ? m.index + m[0].length : undefined },
  tokenizer(src) { return mathToken(src, true) },
}

// Rich messages (rich.ts, docs/rich-messages.md): callouts, ==highlight== and [text]{.class}
// spans, the same rules and markup as Hubchat's md.ts. Every class comes from the renderer (a
// closed list), never from the body, and DOMPurify still sees all of it.
// Callout icons: Material's info, lightbulb, feedback, warning, report (Hubchat's).
const CALLOUT_ICON: Record<Callout, string> = {
  note: 'M11 7h2v2h-2zm0 4h2v6h-2zm1-9C6.48 2 2 6.48 2 12s4.48 10 10 10 10-4.48 10-10S17.52 2 12 2zm0 18c-4.41 0-8-3.59-8-8s3.59-8 8-8 8 3.59 8 8-3.59 8-8 8z',
  tip: 'M9 21c0 .55.45 1 1 1h4c.55 0 1-.45 1-1v-1H9v1zm3-19C8.14 2 5 5.14 5 9c0 2.38 1.19 4.47 3 5.74V17c0 .55.45 1 1 1h6c.55 0 1-.45 1-1v-2.26c1.81-1.27 3-3.36 3-5.74 0-3.86-3.14-7-7-7zm2.85 11.1l-.85.6V16h-4v-2.3l-.85-.6C7.8 12.16 7 10.63 7 9c0-2.76 2.24-5 5-5s5 2.24 5 5c0 1.63-.8 3.16-2.15 4.1z',
  important: 'M20 2H4c-1.1 0-1.99.9-1.99 2L2 22l4-4h14c1.1 0 2-.9 2-2V4c0-1.1-.9-2-2-2zm0 14H5.17L4 17.17V4h16v12zM11 5h2v6h-2zm0 8h2v2h-2z',
  warning: 'M1 21h22L12 2 1 21zm12-3h-2v-2h2v2zm0-4h-2v-4h2v4z',
  caution: 'M15.73 3H8.27L3 8.27v7.46L8.27 21h7.46L21 15.73V8.27L15.73 3zM19 14.9L14.9 19H9.1L5 14.9V9.1L9.1 5h5.8L19 9.1v5.8zM11 7h2v6h-2zm0 8h2v2h-2z',
}
const callout: TokenizerAndRendererExtension = {
  // before marked's blockquote, which would read it as a quote whose first words are "[!WARNING]"
  name: 'callout', level: 'block',
  start: src => calloutStart(src),
  tokenizer(src) {
    const c = calloutAt(src)
    if (!c) return undefined
    return { type: 'callout', raw: c.raw, kind: c.kind, title: this.lexer.inlineTokens(c.title), tokens: this.lexer.blockTokens(c.body, []) }
  },
  renderer(t) {
    const kind = t.kind as Callout
    const title = (t.title as Token[]).length ? this.parser.parseInline(t.title as Token[]) : escapeHtml(CALLOUT_LABEL[kind])
    return '<div class="callout co-' + kind + '"><div class="callout-h"><svg class="ic" viewBox="0 0 24 24" aria-hidden="true"><path d="'
      + CALLOUT_ICON[kind] + '"/></svg><span>' + title + '</span></div>' + this.parser.parse(t.tokens as Token[]) + '</div>'
  },
}
const highlight: TokenizerAndRendererExtension = {
  name: 'highlight', level: 'inline',
  start: src => highlightStart(src),
  tokenizer(src) {
    const h = highlightAt(src)
    return h ? { type: 'highlight', raw: h.raw, tokens: this.lexer.inlineTokens(h.text) } : undefined
  },
  renderer(t) { return '<mark class="rx rx-hl">' + this.parser.parseInline(t.tokens as Token[]) + '</mark>' },
}
const rspan: TokenizerAndRendererExtension = {
  // [text]{.red .big}: only the classes rich.ts lists, else plain text
  name: 'rspan', level: 'inline',
  start: src => spanStart(src),
  tokenizer(src) {
    const m = spanAt(src)
    return m ? { type: 'rspan', raw: m.raw, classes: m.classes, tokens: this.lexer.inlineTokens(m.text) } : undefined
  },
  renderer(t) {
    const classes = t.classes as string[]
    const tag = classes.includes('hl') ? 'mark' : 'span'
    return '<' + tag + ' class="' + spanClassName(classes) + '">' + this.parser.parseInline(t.tokens as Token[]) + '</' + tag + '>'
  },
}

// An isolated parser avoids changing marked's global extension registry.
export const mathMarkdown = new Marked({ extensions: [
  callout,
  { ...inline, renderer: token => renderMath(token as MathToken) },
  { ...block, renderer: token => renderMath(token as MathToken) },
  highlight,
  rspan,
] })

// ---- plain one-line text, for previews ------------------------------------------------------
// The words of a body without its Markdown: a row, a tooltip or a node's status line shows them
// where the full body would not fit. The same lexer as md(), so what renders as formatting is
// exactly what disappears here (a typo'd span or unknown callout stays as typed in both).
// Mirrors Hubchat's plain() in src/lib/md.ts: a callout reads "Title: words" (its kind's name
// when it has no title), a formula reads as its source, a code block as "[code]".
function flat(ts: Token[] | undefined): string {
  let out = ''
  for (const tok of ts ?? []) {
    if (tok.type === 'mathInline') { out += tok.raw; continue }
    if (tok.type === 'mathBlock') { out += ' ' + tok.raw + ' '; continue }
    if (tok.type === 'callout') {
      const g = tok as Tokens.Generic
      const title = flat(g.title as Token[]).trim()
      out += ' ' + (title || CALLOUT_LABEL[g.kind as Callout]) + ': ' + flat(g.tokens) + ' '
      continue
    }
    const t = tok as Tokens.Generic
    switch (t.type) {
      case 'code': out += ' [code] '; break
      case 'codespan': out += String(t.text ?? ''); break
      case 'html': out += t.raw; break
      case 'image': out += String(t.text ?? ''); break
      case 'hr': case 'br': case 'space': out += ' '; break
      case 'def': case 'checkbox': break
      case 'table': {
        const tb = t as unknown as Tokens.Table
        out += ' ' + [tb.header, ...tb.rows].map(r => r.map(c => flat(c.tokens)).join(' ')).join(' ') + ' '
        break
      }
      case 'list': out += ' ' + (t as unknown as Tokens.List).items.map(i => flat(i.tokens)).join(' ') + ' '; break
      case 'paragraph': case 'heading': case 'blockquote': out += ' ' + flat(t.tokens) + ' '; break
      default: out += t.tokens ? flat(t.tokens) : String(t.text ?? t.raw ?? '')
    }
  }
  return out
}

const plainCache = new Map<string, string>()
/** The words of a Markdown body on one line, without the Markdown (rich formatting included). */
export function plainMd(src: string | null | undefined): string {
  // a preview shows one line: the first 4000 characters are plenty, and a 64 KB body is not lexed per row
  const s = String(src ?? '').slice(0, 4000)
  const hit = plainCache.get(s)
  if (hit !== undefined) return hit
  const out = flat(mathMarkdown.lexer(s.replace(/\r\n?/g, '\n'))).replace(/\s+/g, ' ').trim()
  if (plainCache.size > 400) plainCache.clear()
  plainCache.set(s, out)
  return out
}

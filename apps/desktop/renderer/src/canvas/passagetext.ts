// canvas/passagetext.ts — the words of a quoted passage as the reader picked them. `plainMd` is made for one-line previews: it
// says "[code]" for a code block and joins lines, which hides or changes what somebody quoted. Here nothing is dropped:
// plain-text parts stay as saved, and Markdown parts lose only their marks and keep their lines and their code.
import type { Token, Tokens } from 'marked'
import { mathMarkdown } from './markdownmath'
import { CONTEXT_BYTES, utf8Size } from '../replySelection'
import type { SelectionSnapshot } from '../replySelection'

/** the parts picked as plain text (`format: 'plain'` where they are drawn: tool details, titles) */
const isPlain = (part: string) => part.startsWith('tool.') || part === 'document.title' || part === 'work_item.title'

const FENCE = /^ {0,3}(?:`{3,}|~{3,})/gm
const odd = (text: string, mark: RegExp) => (text.match(mark)?.length ?? 0) % 2 === 1
/** A passage picked inside a code block or an inline code has no code marks of its own; the text around it tells. */
function insideCode(snapshot: SelectionSnapshot): boolean {
  const { prefix, suffix } = snapshot
  if (odd(prefix, FENCE) || (!prefix.match(FENCE) && odd(suffix, FENCE))) return true
  if (snapshot.excerpt.includes('`')) return false   // the marks are in the passage: `inContext` below pairs them
  return odd(prefix.slice(prefix.lastIndexOf('\n') + 1), /`/g) && odd(suffix.split('\n', 1)[0]!, /`/g)
}

/** The passage's two edges while it is read in its context: private-use characters, which no mark's rules notice. */
const START = '\uE000', END = '\uE001'
const LAST_FENCE = /(?:^|\n) {0,3}(?:`{3,}|~{3,}) *$/   // a closed code block ends the passage: nothing on that line to complete
const RUN = '[*_~`]+'
interface Edges { source: string; open: string; close: string }
const LIST_ITEM = /^ *(?:[-*+]|\d+[.)]) /m
/** The indentation to take off the passage's block. Read without the list item above it, a paragraph or inner list indented by
 *  four spaces would count as a code block and keep all its marks. It is one only when the saved text reaches far enough up
 *  to show that no list item stands there. */
function indentation(prefix: string, blockStart: number): number {
  const lead = prefix.slice(blockStart).match(/^ */)![0].length, all = utf8Size(prefix) < CONTEXT_BYTES - 3
  return lead < 4 || (all && !LIST_ITEM.test(prefix.slice(0, blockStart))) ? 0 : lead
}
/** A PASSAGE MAY START OR END INSIDE A MARK: picking from the first bold word on starts after its `**`, and the closing one
 *  would be left over. So it is read together with the saved text around it, the rest of its own block, and cut out again
 *  between two edge characters. A run of marks at an edge stays outside the edge character, so that it still counts as one. */
function inContext(passage: string, prefix: string, suffix: string): Edges {
  const block = prefix.lastIndexOf('\n\n') + 2, blockStart = block < 2 ? 0 : block
  const lead = indentation(prefix, blockStart), dedent = (text: string) => lead ? text.replace(new RegExp(`\n {1,${lead}}`, 'g'), '\n') : text
  const before = dedent(prefix.slice(blockStart + lead)), excerpt = dedent(passage), after = dedent(suffix.split('\n\n', 1)[0]!)
  // at a line's start or end there is nothing to complete, and an edge character would hide a list's dash or a code fence
  const joinStart = before !== '' && !before.endsWith('\n'), joinEnd = after !== '' && !after.startsWith('\n') && !excerpt.endsWith('\n') && !LAST_FENCE.test(excerpt)
  const open = joinStart ? excerpt.match(new RegExp('^' + RUN))?.[0] ?? '' : '', close = joinEnd ? excerpt.slice(open.length).match(new RegExp(RUN + '$'))?.[0] ?? '' : ''
  return { open, close, source: (joinStart ? before + open + START : '') + excerpt.slice(open.length, excerpt.length - close.length)
    + (joinEnd ? END + close + after : close) }
}
/** What stands between the edges. A run of marks that turned out to be plain text belongs to the passage again. */
function cut(text: string, { open, close }: Edges): string {
  const from = text.indexOf(START), to = text.indexOf(END)
  return (from >= 0 && open && text.slice(0, from).endsWith(open) ? open : '') + text.slice(from + 1, to < 0 ? undefined : to)
    + (to >= 0 && close && text.startsWith(close, to + 1) ? close : '')
}

const indent = (text: string) => text.replace(/\n/g, '\n  ')
function words(tokens: Token[] | undefined, edges?: Edges): string {
  let out = ''
  for (const token of tokens ?? []) {
    const t = token as Tokens.Generic
    switch (t.type) {
      case 'code': out += String(t.text ?? '') + '\n\n'; break
      case 'br': out += '\n'; break
      case 'space': break
      case 'paragraph': case 'heading': case 'blockquote': out += words(t.tokens, edges).trimEnd() + '\n\n'; break
      case 'list': {
        const list = t as unknown as Tokens.List
        out += list.items.map((item, i) => (list.ordered ? `${Number(list.start || 1) + i}. ` : '• ')
          + (item.task ? (item.checked ? '[x] ' : '[ ] ') : '') + indent(words(item.tokens, edges).trimEnd())).join('\n') + '\n\n'
        break
      }
      case 'table': {
        const table = t as unknown as Tokens.Table
        out += [table.header, ...table.rows].map(row => row.map(cell => words(cell.tokens, edges)).join(' | ')).join('\n') + '\n\n'
        break
      }
      case 'callout': {
        const title = words(t.title as Token[], edges).trim()
        out += (title ? title + '\n' : '') + words(t.tokens, edges).trimEnd() + '\n\n'
        break
      }
      case 'checkbox': break
      // `__init__` reads as bold in Markdown; its underscores stay, so a name never changes
      case 'strong': out += NAME.test(t.raw) ? dunder(t, edges) : words(t.tokens, edges); break
      case 'codespan': case 'escape': out += String(t.text ?? t.raw); break
      case 'image': out += String(t.text || t.raw); break
      case 'html': case 'def': case 'hr': case 'mathInline': case 'mathBlock': out += t.raw; break
      // a list item's text keeps a line of its own before a nested list
      case 'text': out += t.tokens ? words(t.tokens, edges) + (tokens!.at(-1) === token ? '' : '\n') : String(t.text ?? t.raw); break
      default: out += t.tokens ? words(t.tokens, edges) : String(t.text ?? t.raw ?? '')
    }
  }
  return out
}

const NAME = /^__[\w\uE000\uE001]+__$/
/** Such a name as typed when the passage holds both ends of it; without its marks when it holds only one. */
function dunder(t: Tokens.Generic, edges?: Edges): string {
  const { open = '', close = '' } = edges ?? {}, raw = t.raw
  const whole = (!raw.includes(START) || (open && raw.startsWith(open + START))) && (!raw.includes(END) || (close && raw.endsWith(END + close)))
  return whole ? raw : words(t.tokens, edges)
}

/** A passage's own words, with its lines. */
export function passageText(snapshot: SelectionSnapshot): string {
  const { excerpt, selector } = snapshot
  if (isPlain(selector.part) || insideCode(snapshot)) return excerpt
  const plain = (text: string) => text.replace(/\r\n?/g, '\n')
  const read = (edges: Edges) => ({ edges, text: words(mathMarkdown.lexer(edges.source), edges) })
  let { edges, text } = read(inContext(plain(excerpt), plain(snapshot.prefix), plain(snapshot.suffix)))
  // an edge that got lost (inside something that draws no words) cannot be cut at: the passage is read by itself then
  if ([START, END].some(edge => edges.source.includes(edge) && !text.includes(edge))) ({ edges, text } = read({ source: plain(excerpt), open: '', close: '' }))
  return cut(text, edges).replace(/\n{3,}/g, '\n\n').replace(/^\n+|\s+$/g, '') || excerpt
}

/** The same on one line, for a row among several. */
export const passageLine = (snapshot: SelectionSnapshot): string => passageText(snapshot).replace(/\s+/g, ' ').trim()

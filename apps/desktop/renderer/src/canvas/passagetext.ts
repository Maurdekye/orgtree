// canvas/passagetext.ts — the words of a quoted passage as the reader picked them. `plainMd` is made for one-line previews: it
// says "[code]" for a code block and joins lines, which hides or changes what somebody quoted. Here nothing is dropped:
// plain-text parts stay as saved, and Markdown parts lose only their marks and keep their lines and their code.
import type { Token, Tokens } from 'marked'
import { mathMarkdown } from './markdownmath'
import type { SelectionSnapshot } from '../replySelection'

/** the parts picked as plain text (`format: 'plain'` where they are drawn: tool details, titles) */
const isPlain = (part: string) => part.startsWith('tool.') || part === 'document.title' || part === 'work_item.title'

const FENCE = /^ {0,3}(?:`{3,}|~{3,})/gm
const odd = (text: string, mark: RegExp) => (text.match(mark)?.length ?? 0) % 2 === 1
/** A passage picked inside a code block or an inline code has no code marks of its own; the text around it tells. */
function insideCode({ prefix, suffix }: SelectionSnapshot): boolean {
  if (odd(prefix, FENCE) || (!prefix.match(FENCE) && odd(suffix, FENCE))) return true
  return odd(prefix.slice(prefix.lastIndexOf('\n') + 1), /`/g) && odd(suffix.split('\n', 1)[0]!, /`/g)
}

const indent = (text: string) => text.replace(/\n/g, '\n  ')
function words(tokens: Token[] | undefined): string {
  let out = ''
  for (const token of tokens ?? []) {
    const t = token as Tokens.Generic
    switch (t.type) {
      case 'code': out += String(t.text ?? '') + '\n\n'; break
      case 'br': out += '\n'; break
      case 'space': break
      case 'paragraph': case 'heading': case 'blockquote': out += words(t.tokens).trimEnd() + '\n\n'; break
      case 'list': {
        const list = t as unknown as Tokens.List
        out += list.items.map((item, i) => (list.ordered ? `${Number(list.start || 1) + i}. ` : '• ')
          + (item.task ? (item.checked ? '[x] ' : '[ ] ') : '') + indent(words(item.tokens).trimEnd())).join('\n') + '\n\n'
        break
      }
      case 'table': {
        const table = t as unknown as Tokens.Table
        out += [table.header, ...table.rows].map(row => row.map(cell => words(cell.tokens)).join(' | ')).join('\n') + '\n\n'
        break
      }
      case 'callout': {
        const title = words(t.title as Token[]).trim()
        out += (title ? title + '\n' : '') + words(t.tokens).trimEnd() + '\n\n'
        break
      }
      case 'checkbox': break
      // `__init__` reads as bold in Markdown; the underscores stay, so a name never changes
      case 'strong': case 'em': out += t.raw.startsWith('_') ? t.raw : words(t.tokens); break
      case 'codespan': case 'escape': out += String(t.text ?? t.raw); break
      case 'image': out += String(t.text || t.raw); break
      case 'html': case 'def': case 'hr': case 'mathInline': case 'mathBlock': out += t.raw; break
      // a list item's text keeps a line of its own before a nested list
      case 'text': out += t.tokens ? words(t.tokens) + (tokens!.at(-1) === token ? '' : '\n') : String(t.text ?? t.raw); break
      default: out += t.tokens ? words(t.tokens) : String(t.text ?? t.raw ?? '')
    }
  }
  return out
}

/** A passage's own words, with its lines. */
export function passageText(snapshot: SelectionSnapshot): string {
  const { excerpt, selector } = snapshot
  if (isPlain(selector.part) || insideCode(snapshot)) return excerpt
  return words(mathMarkdown.lexer(excerpt.replace(/\r\n?/g, '\n'))).replace(/\n{3,}/g, '\n\n').replace(/^\n+|\s+$/g, '') || excerpt
}

/** The same on one line, for a row among several. */
export const passageLine = (snapshot: SelectionSnapshot): string => passageText(snapshot).replace(/\s+/g, ' ').trim()

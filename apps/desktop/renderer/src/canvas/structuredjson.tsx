import { TranscriptSelection } from './transcriptselection'
import type { SourcePart } from '../replySelection'
import { useMemo, useState, type ReactNode } from 'react'

// Structured view of a tool call's JSON input/output (docket item
// structured-rendering-of-tool-call-json-input-and): objects as key/value
// rows, nested containers indented and foldable, arrays as lists, strings
// with newlines as text blocks, a small "Raw" toggle for the JSON itself.
// Payloads over ROW_LIMIT rows or BYTE_LIMIT bytes start collapsed past the
// first level so a huge result never mounts a huge DOM.

export const ROW_LIMIT = 200
export const BYTE_LIMIT = 64 * 1024

type Json = unknown
export type JsonSelectionSource = { org:string; agent:string; eventId?:string; part:SourcePart }
const pointerKey=(key:string)=>key.replace(/~/g,"~0").replace(/\//g,"~1")
function SelectScalar({source,pointer,role,text,children}:{source?:JsonSelectionSource;pointer:string;role?:"key"|"value";text:string;children:ReactNode}) {
  return source ? <TranscriptSelection {...source} part={{...source.part,pointer,...(role?{role}:{})}} text={text} format="plain">{children}</TranscriptSelection> : children
}

const isContainer = (v: Json): v is Record<string, Json> | Json[] =>
  v !== null && typeof v === 'object'

const PARSE_LRU_MAX = 64
const PARSE_MAX_BYTES = 131_072
const strictParseCache = new Map<string, Json | undefined>()
const repairParseCache = new Map<string, Json | undefined>()

/** True when `text`'s UTF-8 encoding is at most `maxBytes` bytes.
 *  Fast O(1) bounds skip scanning whenever UTF-16 length alone decides the cap
 *  (each UTF-16 code unit encodes to 1..3 UTF-8 bytes; surrogate pairs are 2 -> 4). */
function fitsUtf8ByteLimit(text: string, maxBytes: number): boolean {
  if (text.length > maxBytes) return false
  if (text.length * 3 <= maxBytes) return true
  let bytes = 0
  for (let i = 0; i < text.length; i++) {
    const c = text.charCodeAt(i)
    if (c < 0x80) bytes += 1
    else if (c < 0x800) bytes += 2
    else if (c >= 0xd800 && c <= 0xdbff && i + 1 < text.length) {
      const next = text.charCodeAt(i + 1)
      if (next >= 0xdc00 && next <= 0xdfff) { bytes += 4; i++ }
      else bytes += 3
    } else bytes += 3
    if (bytes > maxBytes) return false
  }
  return true
}

/** Close a JSON text the engine clipped (tool results are cut at a few KB):
 *  keep everything up to the last point where the open containers can be
 *  closed, drop the dangling piece. Undefined when nothing parses. */
function closeTruncated(s: string): Json | undefined {
  const stack: string[] = []
  const marks: { end: number; closers: string }[] = []
  let inStr = false, esc = false
  for (let i = 0; i < s.length; i++) {
    const c = s[i]
    if (inStr) { if (esc) esc = false; else if (c === '\\') esc = true; else if (c === '"') inStr = false; continue }
    if (c === '"') inStr = true
    else if (c === '{') { stack.push('}'); marks.push({ end: i + 1, closers: stack.slice().reverse().join('') }) }
    else if (c === '[') { stack.push(']'); marks.push({ end: i + 1, closers: stack.slice().reverse().join('') }) }
    else if (c === '}' || c === ']') stack.pop()
    else if (c === ',') marks.push({ end: i, closers: stack.slice().reverse().join('') })
  }
  for (let k = marks.length - 1, tries = 0; k >= 0 && tries < 8; k--, tries++) {
    try {
      const v = JSON.parse(s.slice(0, marks[k].end) + marks[k].closers)
      return isContainer(v) ? v : undefined
    } catch { /* cut further back */ }
  }
  return undefined
}

/** Parse tool output text; only an object or array counts as structured.
 *  `repair`: the text was clipped, so a cut-off tail is closed instead of
 *  refusing the whole thing. Memoised in a bounded 64-entry LRU per mode
 *  (skipping payloads over 131,072 UTF-8 bytes so they cannot evict hot tool chips). */
export function parseStructured(text: string | undefined | null, repair = false): Json | undefined {
  if (!text) return undefined
  const cache = repair ? repairParseCache : strictParseCache
  if (text.length <= PARSE_MAX_BYTES && cache.has(text)) {
    const hit = cache.get(text)
    cache.delete(text)
    cache.set(text, hit)
    return hit
  }
  const s = text.trim()
  let value: Json | undefined
  if (s[0] === '{' || s[0] === '[') {
    try {
      const v = JSON.parse(s)
      value = isContainer(v) ? v : undefined
    } catch { value = repair ? closeTruncated(s) : undefined }
  }
  if (fitsUtf8ByteLimit(text, PARSE_MAX_BYTES)) {
    if (cache.size >= PARSE_LRU_MAX) {
      const oldest = cache.keys().next().value
      if (oldest !== undefined) cache.delete(oldest)
    }
    cache.set(text, value)
  }
  return value
}

/** Rows a full expansion would mount (stops counting once past the limit). */
export function countRows(v: Json, cap = ROW_LIMIT + 1): number {
  let n = 0
  const walk = (x: Json) => {
    if (n > cap) return
    if (isContainer(x)) {
      for (const c of Array.isArray(x) ? x : Object.values(x)) { n++; walk(c) }
    }
  }
  walk(v)
  return n
}

function Scalar({ v }: { v: Json }) {
  if (v === null) return <span className="sj-null">null</span>
  if (typeof v === 'number') return <span className="sj-num">{String(v)}</span>
  if (typeof v === 'boolean') return <span className="sj-bool">{String(v)}</span>
  const s = String(v)
  if (s.includes('\n')) return <pre className="sj-text">{s}</pre>
  return <span className="sj-str">{s === '' ? '""' : s}</span>
}

function summary(v: Json): string {
  if (Array.isArray(v)) return `[${v.length}]`
  return `{${Object.keys(v as object).length}}`
}

function Row({ name, v, depth, collapseFrom, source, pointer, keySource }: {
  source?:JsonSelectionSource; keySource?:JsonSelectionSource; pointer:string; name: string; v: Json; depth: number; collapseFrom: number
}) {
  const container = isContainer(v)
  const empty = container && (Array.isArray(v) ? v.length === 0 : Object.keys(v).length === 0)
  const [open, setOpen] = useState(depth < collapseFrom)
  if (!container || empty) {
    const multi = typeof v === 'string' && v.includes('\n')
    return <div className={'sj-row' + (multi ? ' sj-block' : '')}>
      <SelectScalar source={keySource} pointer={pointer} role="key" text={name}><span className="sj-key">{name}</span></SelectScalar>
      {empty ? <span className="dim">{Array.isArray(v) ? '[]' : '{}'}</span> : <SelectScalar source={source} pointer={pointer} text={typeof v==='string'?v:JSON.stringify(v)}><Scalar v={v} /></SelectScalar>}
    </div>
  }
  return <div className="sj-group">
    <div className="sj-row sj-fold" onClick={() => setOpen(o => !o)} role="button"
      aria-expanded={open} title={open ? 'collapse' : 'expand'}>
      <span className="sj-caret">{open ? '▾' : '▸'}</span>
      <SelectScalar source={keySource} pointer={pointer} role="key" text={name}><span className="sj-key">{name}</span></SelectScalar>
      <span className="dim">{summary(v)}</span>
    </div>
    {open && <Children v={v} depth={depth + 1} collapseFrom={collapseFrom} source={source} pointer={pointer} />}
  </div>
}

function Children({ v, depth, collapseFrom, source, pointer="" }: { v: Json; depth: number; collapseFrom: number;source?:JsonSelectionSource;pointer?:string }) {
  const entries: [string, Json][] = Array.isArray(v)
    ? v.map((x, i) => [String(i), x]) : Object.entries(v as object)
  return <div className="sj-children">
    {entries.map(([k, x]) => <Row key={k} name={k} v={x} depth={depth} collapseFrom={collapseFrom} source={source} keySource={Array.isArray(v)?undefined:source} pointer={`${pointer}/${pointerKey(k)}`} />)}
  </div>
}

/** Structured view with the Raw toggle. `raw` is what Raw shows. */
export function StructuredJson({ value, raw, rawText, note, selection }: {
  value: Json; raw?: string; rawText?: () => string; note?: string;selection?:JsonSelectionSource
}): ReactNode {
  const [showRaw, setShowRaw] = useState(false)
  const big = useMemo(() => {
    const rows = countRows(value)
    if (rows > ROW_LIMIT) return true
    return (raw?.length ?? JSON.stringify(value).length) > BYTE_LIMIT
  }, [value, raw])
  // normal payloads open every level; big ones only the first
  const collapseFrom = big ? 1 : Infinity
  return <div className="sj">
    <button className={'sj-raw' + (showRaw ? ' on' : '')} aria-pressed={showRaw}
      title={showRaw ? 'show structured view' : 'show raw JSON'}
      onClick={e => { e.stopPropagation(); setShowRaw(r => !r) }}>Raw</button>
    {showRaw
      ? <SelectScalar source={selection} pointer="" text={typeof value==='string'?value:JSON.stringify(value,null,2)}><pre className="filepre respre sj-rawpre">{raw ?? rawText?.() ?? JSON.stringify(value, null, 2)}</pre></SelectScalar>
      : !isContainer(value) ? <SelectScalar source={selection} pointer="" text={typeof value==='string'?value:JSON.stringify(value)}><Scalar v={value} /></SelectScalar>
        : Object.keys(value).length === 0 ? <span className="dim">{Array.isArray(value) ? '[]' : '{}'}</span>
          : <Children v={value} depth={0} collapseFrom={collapseFrom} source={selection} />}
    {note && !showRaw && <div className="dim">{note}</div>}
  </div>
}

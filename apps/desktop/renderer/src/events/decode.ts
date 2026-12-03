import schema from '../generated/events.schema.json'
import type { Event } from '../generated/events'
import { projectLifecycleNotice } from './projectnotice'

export type EventProfile = 'operator'
export type DecodeResult<T> =
  | { kind: 'known'; event: T; fallback: string }
  | { kind: 'legacy'; fallback: string }
  | { kind: 'unsupported'; fallback: string; code: 'version' | 'variant' | 'invalid' }

type Shape = {
  $ref?: string; type?: string; const?: unknown; enum?: readonly unknown[]
  oneOf?: readonly Shape[]; anyOf?: readonly Shape[]
  properties?: Readonly<Record<string, Shape>>; required?: readonly string[]
  additionalProperties?: boolean; items?: Shape; minItems?: number
}
// This is the generated schema's vocabulary, not an event cast. Unknown
// schema keywords fail closed so a generator change cannot weaken validation.
const defs: Readonly<Record<string, Shape>> = schema.$defs
const keywords = new Set(['$ref', 'type', 'const', 'enum', 'oneOf', 'anyOf',
  'properties', 'required', 'additionalProperties', 'items', 'minItems'])
const own = (o: object, k: string) => Object.prototype.hasOwnProperty.call(o, k)
export function record(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value)
}

/** Delivery metadata wins; older mail encoded passive delivery in its kind. */
export function isNoticeRow(row: unknown): boolean {
  if (!record(row)) return false
  if (typeof row.notice === 'boolean') return row.notice
  return row.kind === 'notice' || (record(row.ev) && row.ev.variant === 'ordinary.notice')
}

function matches(value: unknown, shape: Shape | undefined, budget: { left: number }, depth = 0): boolean {
  if (!shape || --budget.left < 0 || depth > 96) return false
  if (Object.keys(shape).some(k => !keywords.has(k))) return false
  if (shape.$ref) {
    if (!shape.$ref.startsWith('#/$defs/')) return false
    return matches(value, defs[shape.$ref.slice(8)], budget, depth + 1)
  }
  if (shape.oneOf) return shape.oneOf.filter(s => matches(value, s, budget, depth + 1)).length === 1
  if (shape.anyOf) return shape.anyOf.some(s => matches(value, s, budget, depth + 1))
  if (own(shape, 'const')) return value === shape.const
  if (shape.enum) return shape.enum.some(v => value === v)
  switch (shape.type) {
    case 'null': return value === null
    case 'string': return typeof value === 'string'
    case 'boolean': return typeof value === 'boolean'
    case 'number': return typeof value === 'number' && Number.isFinite(value)
    case 'integer': return typeof value === 'number' && Number.isSafeInteger(value)
    case 'array': return Array.isArray(value) && value.length >= (shape.minItems ?? 0)
      && value.every(v => matches(v, shape.items, budget, depth + 1))
    case 'object': {
      if (!record(value) || !shape.properties || shape.additionalProperties !== false) return false
      if (shape.required?.some(k => !own(value, k))) return false
      return Object.keys(value).every(k => own(shape.properties!, k)
        && matches(value[k], shape.properties![k], budget, depth + 1))
    }
    default: return false
  }
}

function indexLeaves(name: 'Event') {
  const leaves = new Map<string, Shape>()
  for (const branch of defs[name]?.oneOf ?? []) {
    const leaf = branch.$ref && defs[branch.$ref.slice(8)]
    const variant = leaf && leaf.properties?.variant?.const
    if (leaf && typeof variant === 'string') leaves.set(variant, leaf)
  }
  return leaves
}
const privateLeaves = indexLeaves('Event')
export function isEvent(value: unknown): value is Event {
  return record(value) && typeof value.variant === 'string'
    && matches(value, privateLeaves.get(value.variant), { left: 200000 })
}
interface DecodeCacheEntry {
  hasEv: boolean; ev: unknown; evV: unknown; evVariant: unknown; evObject: unknown; evBody: unknown
  hasEvError: boolean; evError: unknown; hasEvRaw: boolean; evRaw: unknown
  from: unknown; body: unknown; text: unknown
  result: DecodeResult<Event>
}
const decodeCache = new WeakMap<object, DecodeCacheEntry>()

export function decodeEventRow(row: unknown, _profile: EventProfile): DecodeResult<Event> {
  if (!record(row)) return { kind: 'unsupported', fallback: '', code: 'invalid' }
  const hasEv = own(row, 'ev')
  const ev = hasEv ? row.ev : undefined
  const evObj = record(ev) ? ev : null
  const evV = evObj ? evObj.v : undefined
  const evVariant = evObj ? evObj.variant : undefined
  const evObject = evObj ? evObj.object : undefined
  const evBody = evObj ? evObj.body : undefined
  const hasEvError = own(row, 'ev_error')
  const evError = hasEvError ? row.ev_error : undefined
  const hasEvRaw = own(row, 'ev_raw')
  const evRaw = hasEvRaw ? row.ev_raw : undefined
  const from = row.from, body = row.body, text = row.text
  const cached = decodeCache.get(row)
  if (cached && cached.hasEv === hasEv && cached.ev === ev && cached.evV === evV
    && cached.evVariant === evVariant && cached.evObject === evObject && cached.evBody === evBody
    && cached.hasEvError === hasEvError && cached.evError === evError
    && cached.hasEvRaw === hasEvRaw && cached.evRaw === evRaw
    && cached.from === from && cached.body === body && cached.text === text) {
    return cached.result
  }
  const fallback = typeof body === 'string' ? body : typeof text === 'string' ? text : ''
  let result: DecodeResult<Event>
  if (!hasEv) {
    result = hasEvError || hasEvRaw
      ? { kind: 'unsupported', fallback, code: 'invalid' } : { kind: 'legacy', fallback }
  } else if (!evObj) {
    result = { kind: 'unsupported', fallback, code: 'invalid' }
  } else if (evV !== 1) {
    result = { kind: 'unsupported', fallback, code: 'version' }
  } else if (typeof evVariant !== 'string' || !privateLeaves.has(evVariant)) {
    result = { kind: 'unsupported', fallback, code: 'variant' }
  } else {
    // Historical project notices carried a NodeRef where ordinary.notice permits
    // only null. Repair this one engine shape in a copy, then validate normally.
    // isEvent remains strict; all other schema errors still fail closed.
    let value: Record<string, unknown> = evObj
    if (evVariant === 'ordinary.notice' && (evObj.engine_authored === true || from === '@system')
      && typeof evBody === 'string' && projectLifecycleNotice(evBody)
      && matches(evObject, defs.NodeRef, { left: 200000 }, 0)) {
      value = { ...evObj, object: null }
    }
    result = isEvent(value) ? { kind: 'known', event: value, fallback }
      : { kind: 'unsupported', fallback, code: 'invalid' }
  }
  decodeCache.set(row, { hasEv, ev, evV, evVariant, evObject, evBody, hasEvError, evError, hasEvRaw, evRaw, from, body, text, result })
  return result
}

/** Transport sender USER also carries engine work; only explicit origin is authorship. */
export function isAuthoredUser(event: Event): boolean {
  return event.actor.kind === 'user'
}

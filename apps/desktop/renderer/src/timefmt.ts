// frontend/src/timefmt.ts — THE ONE PLACE A STORED INSTANT BECOMES A TIME A
// PERSON READS.
//
// The rule (user ruling 2026-09-04, assignment 19): every timestamp this
// application generates and then shows the user is rendered in the USER'S
// LOCAL TIMEZONE. There are no visible UTC timestamps.
//
// ⚠ WHAT THIS FILE IS NOT. It is not a change to what we store. Every instant
// on the wire and on disk stays UTC ISO-8601 with a trailing `Z` — that is
// what makes ordering, comparison and interop work, and nothing here touches
// it. This module is the DISPLAY BOUNDARY: canonical instant in, local text
// out. If you find yourself wanting to store what these functions return, you
// have crossed the boundary the wrong way.
//
// ⚠ WHAT THE OLD CODE DID. It never called a date library — it sliced the
// string: `(at ?? '').slice(5, 16).replace('T', ' ')`. That never throws and
// looks exactly like a time, and it is UTC, because slicing a UTC ISO string
// can only yield UTC. Nine sites did it. If you are reaching for `.slice(` on
// a timestamp, use this file instead.
//
// No branch here formats in UTC. A zone the browser cannot load falls through
// to the browser's own zone (`Intl`'s default), which is still local.

/** The IANA zone the user is actually in, as the browser reports it —
 *  `Intl.DateTimeFormat().resolvedOptions().timeZone`, e.g. "Asia/Jerusalem".
 *
 *  The browser is the only authority on this. Nothing is persisted anywhere:
 *  server-written prose carries the instant and is rendered here on read. */
export const browserZone = (): string => {
  try {
    return Intl.DateTimeFormat().resolvedOptions().timeZone || ''
  } catch {
    return ''
  }
}

/** Test-only zone override. Production never sets this; the suites set it to
 *  drive Asia/Jerusalem, a DST boundary and a date rollover through the very
 *  same functions the screen uses, rather than through a parallel copy that
 *  could agree with itself while disagreeing with the app. */
type Parts = Record<string, string>
let override: string | null = null
let zoneKnown = false
let resolvedZone: string | undefined
const ZONE_TTL_MS = 30_000
let zoneCheckedAt = 0
let zoneOffset = NaN
let zoneListenersBound = false
const invalidateZone = () => { zoneKnown = false }
const bindZoneListeners = () => {
  if (zoneListenersBound) return
  zoneListenersBound = true
  if (typeof window !== 'undefined' && typeof window.addEventListener === 'function') {
    window.addEventListener('focus', invalidateZone)
  }
  if (typeof document !== 'undefined' && typeof document.addEventListener === 'function') {
    document.addEventListener('visibilitychange', () => {
      if (document.visibilityState === 'visible') invalidateZone()
    })
  }
}
const formatters = new Map<Intl.DateTimeFormatOptions, Intl.DateTimeFormat>()
let formatterZone: string | undefined
// ⚠ FORMATTED PARTS ARE CACHED (4.8.1 perf fix 5). Every row re-render formatted its stamps again —
// `formatToParts` plus a fresh object per call — for timestamps that had not moved: `timefmt.ts` was
// 6.9% of the user's blocked time (perf check 4.8.0). Keyed by the options OBJECT (this module's
// fixed shapes, see the constants below) and minute/second-bucketed instant; cleared with the
// formatters on a zone change, and wholesale when it reaches PARTS_MAX so it never grows without bound.
const PARTS_MAX = 4096
// Every IANA timezone on Earth switched to whole-minute UTC offsets by May 1972
// (Africa/Monrovia held UTC-00:44:30 until 1972). Bucket only modern instants
// (>= 1980-01-01T00:00:00Z) in millisecond space (`Math.floor(ms / step) * step`)
// so modern bucket keys (>= WHOLE_MIN_EPOCH) are strictly disjoint from exact
// historical millisecond keys (< WHOLE_MIN_EPOCH) and can never collide.
const WHOLE_MIN_EPOCH = Date.UTC(1980, 0, 1)
const partsCache = new Map<Intl.DateTimeFormatOptions, Map<number, Readonly<Parts>>>()
let partsSize = 0
let todayMin = NaN
let todayZone: string | undefined
let todayYmd = ''
const clearParts = () => {
  partsCache.clear()
  partsSize = 0
  todayMin = NaN
  todayZone = undefined
  todayYmd = ''
}
export const setDisplayZone = (tz: string | null): void => {
  override = tz
  zoneKnown = false
  zoneCheckedAt = 0
  zoneOffset = NaN
  formatters.clear()
  clearParts()
}

/** The zone every formatter below resolves against.
 *
 *  An override the browser cannot load is dropped, not honoured. `undefined`
 *  hands `Intl` its own default — the browser's local zone. Still local. */
export const displayZone = (): string | undefined => {
  if (override === null) {
    bindZoneListeners()
    const now = Date.now()
    const off = new Date(now).getTimezoneOffset()
    if (zoneKnown && off === zoneOffset && now >= zoneCheckedAt && (now - zoneCheckedAt) < ZONE_TTL_MS) {
      return resolvedZone
    }
    zoneKnown = true
    zoneCheckedAt = now
    zoneOffset = off
    const tz = browserZone()
    resolvedZone = tz || undefined
    return resolvedZone
  }
  if (zoneKnown) return resolvedZone
  zoneKnown = true
  resolvedZone = undefined
  const tz = override
  if (!tz) return undefined
  try {
    // does this browser actually know the zone? constructing is the only
    // honest test — a name check would accept "Mars/Olympus" and throw later
    new Intl.DateTimeFormat('en-US', { timeZone: tz }).format(0)
    return (resolvedZone = tz)
  } catch {
    return undefined
  }
}

/** Parse a canonical instant. Accepts the ISO strings the API serves and the
 *  epoch-seconds/-milliseconds numbers a few payloads use.
 *
 *  Null for anything unparseable; every caller turns that into "". A stamp we
 *  cannot read is one we must not draw — printing the raw field back is how a
 *  UTC string reached the screen before. */
const parse = (at: string | number | null | undefined): Date | null => {
  if (at == null || at === '') return null
  const d = typeof at === 'number'
    // seconds vs milliseconds: anything below ~1e11 is seconds (1e11 ms is
    // 1973; 1e11 s is the year 5138) — the same split the payloads use
    ? new Date(Math.abs(at) < 1e11 ? at * 1000 : at)
    : new Date(at)
  return Number.isFinite(d.getTime()) ? d : null
}

const partsOf = (d: Date, opts: Intl.DateTimeFormatOptions): Readonly<Parts> => {
  const zone = displayZone()
  if (zone !== formatterZone) {
    formatters.clear()
    clearParts()
    formatterZone = zone
  }
  const ms = d.getTime()
  const step = opts === NUM_FULL ? 1000 : 60_000
  const bucket = ms >= WHOLE_MIN_EPOCH ? Math.floor(ms / step) * step : ms
  let byInstant = partsCache.get(opts)
  const hit = byInstant?.get(bucket)
  if (hit) return hit
  // Only this module's fixed format shapes enter the cache. Retain one
  // zone's formatters, not a growing history of zones or formatted dates.
  let fmt = formatters.get(opts)
  if (!fmt) {
    fmt = new Intl.DateTimeFormat('en-US', { ...opts, timeZone: zone })
    formatters.set(opts, fmt)
  }
  const out: Parts = {}
  for (const p of fmt.formatToParts(d)) out[p.type] = p.value
  if (partsSize >= PARTS_MAX) { clearParts(); byInstant = undefined }
  if (!byInstant) { byInstant = new Map(); partsCache.set(opts, byInstant) }
  byInstant.set(bucket, Object.freeze(out)); partsSize++
  return out
}

// ⚠ WHY `formatToParts` AND NOT A LOCALE STRING. `toLocaleString` renders in
// the user's LOCALE as well as their zone, so the same instant is "9/5/2026"
// in one browser and "05/09/2026" in another — ambiguous for exactly the
// leading nine days of a month where it matters most. The shapes below are
// assembled by hand from parts so the zone varies and the layout does not.
const NUM: Intl.DateTimeFormatOptions = {
  year: 'numeric', month: '2-digit', day: '2-digit',
  hour: '2-digit', minute: '2-digit', hourCycle: 'h23',
}
// the other fixed shapes, as constants: the parts cache is keyed by the options object
const NUM_FULL: Intl.DateTimeFormatOptions = { ...NUM, second: '2-digit', timeZoneName: 'short' }
const CLOCK12: Intl.DateTimeFormatOptions = { hour: 'numeric', minute: '2-digit', hour12: true }
const MONTH_DAY: Intl.DateTimeFormatOptions = { month: 'short', day: 'numeric' }
const YMD: Intl.DateTimeFormatOptions = { year: 'numeric', month: '2-digit', day: '2-digit' }
const HM24: Intl.DateTimeFormatOptions = { hour: '2-digit', minute: '2-digit', hourCycle: 'h23' }
const YEAR_MONTH: Intl.DateTimeFormatOptions = { year: 'numeric', month: 'short' }

/** `2026-09-05 04:11` — the everyday absolute stamp, local.
 *  Replaces `at.slice(0, 16).replace('T', ' ')`. */
export const fmtStamp = (at: string | number | null | undefined): string => {
  const d = parse(at)
  if (!d) return ''
  const p = partsOf(d, NUM)
  return `${p.year}-${p.month}-${p.day} ${p.hour}:${p.minute}`
}

/** `09-05 04:11` — the same thing without the year, for dense rows.
 *  Replaces `at.slice(5, 16).replace('T', ' ')`. */
export const fmtShort = (at: string | number | null | undefined): string => {
  const d = parse(at)
  if (!d) return ''
  const p = partsOf(d, NUM)
  return `${p.month}-${p.day} ${p.hour}:${p.minute}`
}

/** `2026-09-05 04:11:27 IDT` — the full form, with the zone said out loud.
 *
 *  This replaces the sites that printed a raw ISO string ending in `Z`. The
 *  `Z` at least said which zone it meant, so the label keeps the trade
 *  positive rather than swapping one ambiguity for another.
 *
 *  ⚠ The label comes from `Intl` for THIS instant, so a winter instant reads
 *  IST and a summer one IDT. Deriving it from "now" would stamp every
 *  historical instant with the current season's abbreviation. */
export const fmtFull = (at: string | number | null | undefined): string => {
  const d = parse(at)
  if (!d) return ''
  const p = partsOf(d, NUM_FULL)
  return `${p.year}-${p.month}-${p.day} ${p.hour}:${p.minute}:${p.second}`
    + `${p.timeZoneName ? ` ${p.timeZoneName}` : ''}`
}

/** `4:11 AM` — wall-clock only, for a row that already says which day it is.
 *
 *  ⚠ The spacing and case are deliberately the OLD ones — `accounts.tsx` and
 *  `App.tsx` already rendered "4:11 AM" via `toLocaleTimeString`. Restyling
 *  surfaces that were already local is a visible change nobody asked for.
 *  `acctstate.test.tsx` §1.3 pins it. */
export const fmtClock = (at: string | number | null | undefined): string => {
  const d = parse(at)
  if (!d) return ''
  const p = partsOf(d, CLOCK12)
  return `${p.hour}:${p.minute}${p.dayPeriod ? ` ${p.dayPeriod}` : ''}`
}

/** `Sep 5` — a calendar day in the user's zone.
 *
 *  ⚠ The rollover is why this is done in the zone, not on the string:
 *  2026-09-04T22:30Z is the 4th in UTC, the 5th in Jerusalem and the 4th in
 *  New York. A slice gets that wrong every evening east of Greenwich. */
export const fmtDay = (at: string | number | null | undefined): string => {
  const d = parse(at)
  if (!d) return ''
  const p = partsOf(d, MONTH_DAY)
  return `${p.month} ${p.day}`
}

const ymdOf = (d: Date): string => {
  const p = partsOf(d, YMD)
  return `${p.year}-${p.month}-${p.day}`
}
const isTodayDate = (d: Date): boolean => {
  const zone = displayZone()
  const now = Date.now()
  if (now < WHOLE_MIN_EPOCH) return ymdOf(d) === ymdOf(new Date(now))
  const min = Math.floor(now / 60_000)
  if (min !== todayMin || zone !== todayZone) {
    todayYmd = ymdOf(new Date(min * 60_000))
    todayMin = min
    todayZone = zone
  }
  return ymdOf(d) === todayYmd
}

/** "today in the user's zone?" — `toDateString()` reads the browser's zone,
 *  which ignores an override (including in the tests).
 *
 *  ⚠ Its answer CHANGES AT LOCAL MIDNIGHT, which is why anything caching a
 *  `clock` rendering must key on the rendered text (see `md()`). */
export const isToday = (at: string | number | null | undefined): boolean => {
  const d = parse(at)
  return d ? isTodayDate(d) : false
}

/** `04:11` — 24-hour wall clock, for a row where the day is already implied. */
export const fmtHm = (at: string | number | null | undefined): string => {
  const d = parse(at)
  if (!d) return ''
  const p = partsOf(d, HM24)
  return `${p.hour}:${p.minute}`
}

/** `Sep 2026` — a month, in the user's zone. */
export const fmtMonth = (at: string | number | null | undefined): string => {
  const d = parse(at)
  if (!d) return ''
  const p = partsOf(d, YEAR_MONTH)
  return `${p.month} ${p.year}`
}

/** `4:11 AM`, or `Sep 5 4:11 AM` once it is not today — a reset row's
 *  "until when". */
export const fmtWhen = (at: string | number | null | undefined): string => {
  const d = parse(at)
  if (!d) return ''
  const c = partsOf(d, CLOCK12)
  const clock = `${c.hour}:${c.minute}${c.dayPeriod ? ` ${c.dayPeriod}` : ''}`
  if (isTodayDate(d)) return clock
  const day = partsOf(d, MONTH_DAY)
  return `${day.month} ${day.day} ${clock}`
}

/** `45s` · `12m` · `5h` · `3d` · `2w` · `4mo` · `2y` — how long ago, for a list
 *  row (USER 2026-10-29 m019c9500d23a "A7 use time ago in list, full date and
 *  time in header of detail tab"; canvas/listage.tsx draws it). One scale for
 *  every list: seconds under 90 s, minutes under 90 min, hours under 36 h, days
 *  under 14 d, weeks under 8 w, months under 18 mo, then years, so an old row
 *  never reads "500h". The full instant is the row's hover (`fmtFull`). An
 *  instant in the future (clock skew) reads `0s`. No zone is involved: an age
 *  is the same everywhere. */
export const fmtAge = (at: string | number | null | undefined, now = Date.now()): string => {
  const d = parse(at)
  if (!d) return ''
  const s = Math.max(0, (now - d.getTime()) / 1000)
  const n = (value: number, unit: string) => `${Math.round(value)}${unit}`
  if (s < 90) return n(s, 's')
  if (s < 90 * 60) return n(s / 60, 'm')
  if (s < 36 * 3600) return n(s / 3600, 'h')
  const days = s / 86400
  if (days < 14) return n(days, 'd')
  if (days < 56) return n(days / 7, 'w')
  const months = days / 30.4375
  return months < 18 ? n(months, 'mo') : n(days / 365.25, 'y')
}

/* ── SERVER-WRITTEN PROSE ────────────────────────────────────────────────
 *
 * Some user-visible text is written by the SERVER and stored as a durable row
 * — the mail header replayed in an agent's chat, a freeze's reset label, a
 * crash-report body. The server cannot format those: it does not know the
 * user's zone, and a zone recorded once would be wrong later if the user
 * moved or the row were reread elsewhere.
 *
 * So the server writes the canonical instant inside a token and this turns it
 * into local text at render. `md()` applies it to every rendered surface, so
 * a durable row relocalises on every read rather than freezing what was true
 * when it was written.
 *
 * ⚠ Ordinary prose containing the literal token would be rewritten too. The
 * delimiters are chosen to make that vanishingly unlikely, not impossible.
 */
const TOKEN = /⟦t:([^|⟧]+)\|([a-z]+)⟧/g

export const localizeStamps = (text: string): string =>
  (!text || !text.includes('⟦t:')) ? text
    : text.replace(TOKEN, (whole, iso: string, style: string) => {
      const out = style === 'clock' ? fmtWhen(iso)
        : style === 'full' ? fmtFull(iso)
          : fmtStamp(iso)
      // an unparseable instant leaves the token alone rather than blanking
      // text somebody is reading — visible and reportable beats silent
      return out || whole
    })

/** A freeze's `until` label, re-rendered from the authoritative `until_ts`
 *  when — and only when — the WHOLE string is a valid clock-only label.
 *
 *  A label that is nothing but a clock carries no date and no zone, so it
 *  says strictly less than `until_ts`, which is the authoritative instant for
 *  the same freeze. Re-rendering it locally therefore loses nothing. This is
 *  deliberately not a claim about origin: `_parse_limit_reset` lifts clock
 *  spellings out of provider errors that are identical to the ones
 *  `supervisor._reset_label` emits, and no pattern separates the two.
 *
 *  Recognised, whole string only — hours 1-12, real minutes, spacing and case
 *  optional, an optional real weekday, and `api.py`'s optional prefix:
 *    `9pm` · `9 PM` · `1:40pm` · `Fri 4:11am` · `capacity resets Fri 4:11am`
 *
 *  ⚠ EVERYTHING ELSE IS RETURNED BYTE FOR BYTE, and the case that matters is
 *  a clock that is NOT alone: `'9:00pm PST'` names a zone this cannot honour,
 *  so a substring replace would leave a LOCAL time still wearing `PST` — a
 *  wrong reading that looks authoritative. Same for `'resets 9pm'`, `'Pay
 *  9pm'` and any descriptive prose. Records written after assignment 19 carry
 *  a `⟦t:…⟧` token and go to `localizeStamps` instead.
 *
 *  With no usable `until_ts` the label is returned untouched — there is
 *  nothing authoritative to render from. */
//   optional prefix · optional REAL weekday · hours 1-12 · real minutes
const CLOCK_ONLY_LABEL =
  /^(capacity resets )?(?:(?:Mon|Tue|Wed|Thu|Fri|Sat|Sun) )?(?:1[0-2]|0?[1-9])(?::[0-5]\d)?\s?[AaPp][Mm]$/
export const localizeFreezeUntil = (
  until: string | null | undefined, untilTs: number | null | undefined,
): string => {
  const text = until ?? ''
  if (!text) return ''
  if (text.includes('⟦t:')) return localizeStamps(text)
  if (untilTs == null || !Number.isFinite(untilTs) || untilTs <= 0) return text
  const m = CLOCK_ONLY_LABEL.exec(text)
  if (!m) return text
  const local = fmtWhen(untilTs)
  return local ? `${m[1] ?? ''}${local}` : text
}

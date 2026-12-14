// agentusageview.tsx — per-agent and per-project Usage tab in settings
// (Orgtree 4.13.0, @ticket:orgtree/per-agent-usage-tracking-a-usage-history-graph-p).
//
// Reuses the account Usage history chart system (`usagehistory.tsx`,
// `usagehistoryexport.ts`, `.uh-*` classes and `.uh-root` theme tokens) for
// maximal UX symmetry:
// - Sticky `.uh-header` with period buttons (`24h | 7d | 30d | 90d`, default `7d`),
//   mode toggle (`Per bucket | Cumulative`), `Projected ahead` slider (cumulative
//   mode only), and `Model` / `Account` filters when >1 choice exists.
// - Small multiples `.uh-grid` (one Y-axis per card, single `--uh-series` hue):
//   1. Tokens (measured, with Total | Output | Uncached input | Cache read | Cache write)
//   2. Cost (USD) (provenance badge; unknown NEVER plotted as $0; historical keepalive note)
//   3. Turn time (measured wall-clock execution ms; killed/null-ms turns excluded from avg)
//   4. Account share (est.) (% of Orgtree usage on each account lane + optional window delta)
// - Per-card CSV and JSONL export of measured bucket points (`null` for unknown cost).

import { useCallback, useEffect, useId, useMemo, useRef, useState } from 'react'
import type { ReactNode } from 'react'
import { getNodeUsageHistory } from '../api'
import type {
  AgentUsageBucket,
  AgentUsageHistory,
  AgentUsageShare,
  AgentUsageTotals,
  UsageHistoryRange,
} from '../api'
import { olderEngine } from '../remotefiles'
import { useRemoteHere } from '../remotehere'
import { fmtStamp } from '../timefmt'
import {
  aheadAxis,
  H_CHART,
  niceMax,
  providerName,
  RANGES,
  readingAt,
  Select,
  setAheadShare,
  slope,
  Stat,
  stepPoints,
  timeTicks,
  useAheadShare,
  useWidth,
} from '../usagehistory'
import type { Pt } from '../usagehistory'
import { downloadAgentUsageHistory } from '../usagehistoryexport'
import type { AgentUsageExportMeta, AgentUsageExportPoint, UsageExportFormat } from '../usagehistoryexport'

export type ChartMode = 'per_bucket' | 'cumulative'
export type TokenClass = 'total' | 'output' | 'input' | 'cache_read' | 'cache_write'

const TOKEN_CLASSES: { id: TokenClass; label: string }[] = [
  { id: 'total', label: 'Total' },
  { id: 'output', label: 'Output' },
  { id: 'input', label: 'Uncached input' },
  { id: 'cache_read', label: 'Cache read' },
  { id: 'cache_write', label: 'Cache write' },
]

const AGENT_USAGE_SINCE = [4, 13, 0] as const
const PAD = { l: 48, r: 12, t: 14, b: 22 }

export function versionNeedsUpdate(version: string | null | undefined): boolean {
  const nums = /^(\d+)\.(\d+)\.(\d+)(?:[-+].*)?$/.exec(version ?? '')?.slice(1).map(Number)
  if (!nums) return false
  for (let i = 0; i < AGENT_USAGE_SINCE.length; i++) {
    if (nums[i] !== AGENT_USAGE_SINCE[i]) return nums[i]! < AGENT_USAGE_SINCE[i]!
  }
  return false
}

export function tokenClassValue(b: AgentUsageBucket, cls: TokenClass): number {
  switch (cls) {
    case 'output': return b.output_tokens
    case 'input': return b.input_tokens
    case 'cache_read': return b.cache_read
    case 'cache_write': return b.cache_write
    case 'total': return b.total_tokens
  }
}

export function fmtTokens(n: number | null | undefined): string {
  if (n == null || !Number.isFinite(n)) return '–'
  const a = Math.abs(n)
  if (a >= 1_000_000) return `${(n / 1_000_000).toFixed(a >= 10_000_000 ? 1 : 2)}M`
  if (a >= 1_000) return `${(n / 1_000).toFixed(a >= 100_000 ? 0 : 1)}k`
  return String(Math.round(n))
}

export function fmtCost(v: number | null | undefined): string {
  if (v == null || !Number.isFinite(v)) return '–'
  if (v === 0) return '$0.00'
  if (v < 0.01) return `$${v.toFixed(4)}`
  if (v < 1) return `$${v.toFixed(3)}`
  return `$${v.toFixed(2)}`
}

export function fmtTurnMs(ms: number | null | undefined): string {
  if (ms == null || !Number.isFinite(ms)) return '–'
  if (ms < 1000) return `${Math.round(ms)}ms`
  const secs = ms / 1000
  if (secs < 60) return `${secs < 10 ? secs.toFixed(1) : Math.round(secs)}s`
  const mins = Math.floor(secs / 60)
  const remS = Math.round(secs % 60)
  if (mins < 60) return remS > 0 ? `${mins}m ${remS}s` : `${mins}m`
  const hrs = Math.floor(mins / 60)
  const remM = mins % 60
  return remM > 0 ? `${hrs}h ${remM}m` : `${hrs}h`
}

export function fmtPct(v: number | null | undefined): string {
  if (v == null || !Number.isFinite(v)) return '–'
  return `${v < 10 && v % 1 ? v.toFixed(1) : Math.round(v)}%`
}

export function costProvenanceLabel(totals: AgentUsageTotals): string | null {
  const known = totals.cost_sources.filter(s => s !== 'unknown')
  if (!known.length) return totals.unknown_cost_turns > 0 ? 'unknown' : null
  if (totals.estimated_cost_turns > 0 && known.length === 1 && known[0] === 'priced') return 'est.'
  if (known.length === 1) {
    switch (known[0]) {
      case 'cli': return 'CLI'
      case 'priced': return 'priced'
      case 'local': return 'local'
      default: return known[0]!
    }
  }
  return 'mixed'
}

interface BarPoint { t0: number; t1: number; v: number }
interface CumModel {
  points: Pt[]
  projection: { from: Pt; to: Pt } | null
}

function buildCumulative(bars: readonly BarPoint[], since: number, until: number, horizonMs: number): CumModel {
  if (!bars.length) return { points: [], projection: null }
  const sorted = [...bars].sort((a, b) => a.t0 - b.t0)
  const pts: Pt[] = []
  let acc = 0
  if (sorted[0]!.t0 > since) pts.push({ t: since, v: 0 })
  for (const b of sorted) {
    acc += b.v
    pts.push({ t: Math.min(b.t1, until), v: acc })
  }
  const last = pts.at(-1)!
  if (last.t < until) pts.push({ t: until, v: acc })
  let projection: CumModel['projection'] = null
  if (horizonMs > 0 && pts.length >= 2 && acc > 0) {
    const k = Math.max(0, slope(pts) ?? 0)
    const end = until + horizonMs
    projection = { from: { t: until, v: acc }, to: { t: end, v: acc + k * (end - until) } }
  }
  return { points: pts, projection }
}

function MetricPlot({
  title,
  mode,
  bars,
  since,
  until,
  ahead,
  fmt,
  percent,
}: {
  title: string
  mode: ChartMode | 'rate'
  bars: readonly BarPoint[]
  since: number
  until: number
  ahead: number
  fmt: (v: number | null | undefined) => string
  percent?: boolean
}) {
  const [ref, width] = useWidth()
  const [hover, setHover] = useState<number | null>(null)
  const clipId = useId()
  const effectiveAhead = mode === 'cumulative' ? ahead : 0
  const axis = aheadAxis(since, until, effectiveAhead / 100)
  const horizonMs = Math.max(0, axis.right - until)
  const cum = useMemo(
    () => (mode === 'cumulative' ? buildCumulative(bars, since, until, horizonMs) : null),
    [bars, horizonMs, mode, since, until],
  )
  const ratePts = useMemo(
    () => (mode === 'rate' ? [...bars].sort((a, b) => a.t0 - b.t0).map(b => ({ t: b.t0, v: b.v })) : []),
    [bars, mode],
  )
  const W = Math.max(width, 200)
  const plotW = W - PAD.l - PAD.r
  const hasPast = axis.nowAt > 0
  const hasAhead = mode === 'cumulative' && axis.nowAt < 1
  const maxVal = percent
    ? 100
    : mode === 'cumulative'
      ? niceMax(Math.max(...(cum?.points.map(p => p.v) ?? [0]), cum?.projection?.to.v ?? 0, 0) * 1.1)
      : niceMax(Math.max(...bars.map(b => b.v), 0) * 1.15)
  const x = (t: number) => PAD.l + axis.at(t) * plotW
  const y = (v: number) => PAD.t + (1 - Math.min(Math.max(v, 0), maxVal) / Math.max(maxVal, 1e-9)) * (H_CHART - PAD.t - PAD.b)
  const yTicks = percent ? [0, 50, 100] : [0, maxVal / 2, maxVal]
  const baseY = H_CHART - PAD.b

  let ticks = timeTicks(axis.left, axis.right)
  let lastTick = -Infinity
  ticks = ticks.filter(k => {
    const px = x(k.t)
    if (px < PAD.l || px > W - PAD.r || px - lastTick < 44) return false
    lastTick = px
    return true
  })

  const path = (pts: Pt[]) => pts.map((p, i) => `${i ? 'L' : 'M'}${x(p.t).toFixed(1)},${y(p.v).toFixed(1)}`).join('')

  let tip: ReactNode = null
  if (hover != null) {
    const t = axis.time((hover - PAD.l) / plotW)
    let body: ReactNode = null
    if (mode === 'cumulative' && cum) {
      if (t > until && cum.projection && hasAhead) {
        const { from: a, to: b } = cum.projection
        const at = Math.min(t, b.t)
        const v = a.v + ((b.v - a.v) * (at - a.t)) / Math.max(1, b.t - a.t)
        body = <><b>projected</b> {fmt(v)} · {fmtStamp(at)}</>
      } else if (hasPast) {
        const near = readingAt([cum.points], t)
        if (near) body = <><b>{fmt(near.v)}</b> · {fmtStamp(near.t)}</>
      }
    } else if (mode === 'rate') {
      const near = readingAt([ratePts], t)
      if (near) body = <><b>{fmt(near.v)}</b> · {fmtStamp(near.t)}</>
    } else {
      const near = bars.reduce<BarPoint | null>(
        (best, b) => {
          const mid = (b.t0 + b.t1) / 2
          if (!best) return b
          const bestMid = (best.t0 + best.t1) / 2
          return Math.abs(mid - t) < Math.abs(bestMid - t) ? b : best
        },
        null,
      )
      if (near) body = <><b>{fmt(near.v)}</b> · {fmtStamp(near.t0)}</>
    }
    if (body) tip = <div className="uh-tip" style={{ left: Math.min(Math.max(hover, 80), W - 80) }}>{body}</div>
  }

  return (
    <div className="uh-plot" ref={ref}>
      {width > 0 && (
        <svg width={W} height={H_CHART} role="img" aria-label={title}
          onPointerMove={(e) => {
            const r = e.currentTarget.getBoundingClientRect()
            const px = e.clientX - r.left
            setHover(px >= PAD.l && px <= W - PAD.r ? px : null)
          }}
          onPointerLeave={() => setHover(null)}>
          {yTicks.map((v) => (
            <g key={v}>
              <line className="uh-gridline" x1={PAD.l} x2={W - PAD.r} y1={y(v)} y2={y(v)} />
              <text className="uh-axis" x={PAD.l - 6} y={y(v) + 3.5} textAnchor="end">
                {percent ? `${v}%` : fmt(v)}
              </text>
            </g>
          ))}
          {ticks.map((k) => (
            <text key={k.t} className="uh-axis" x={x(k.t)} y={H_CHART - 6} textAnchor="middle">{k.label}</text>
          ))}
          <clipPath id={clipId}><rect x={PAD.l} y={0} width={plotW} height={H_CHART} /></clipPath>
          <g clipPath={`url(#${clipId})`}>
            {hasAhead && (
              <rect className="uh-future" x={x(until)} y={PAD.t}
                width={Math.max(0, PAD.l + plotW - x(until))} height={H_CHART - PAD.t - PAD.b} />
            )}
            {mode === 'per_bucket' && bars.map((b) => {
              const x0 = x(b.t0)
              const x1 = x(b.t1)
              const bw = Math.max(3, Math.min(28, x1 - x0 - 1))
              const cx = (x0 + x1) / 2
              const topY = y(b.v)
              const h = Math.max(b.v > 0 ? 2 : 0, baseY - topY)
              return <rect key={b.t0} className="uh-bar" x={cx - bw / 2} y={baseY - h} width={bw} height={h} rx={1.5} />
            })}
            {mode === 'cumulative' && cum && hasPast && cum.points.length > 1 && (
              <path className="uh-line" d={path(stepPoints(cum.points))} />
            )}
            {mode === 'cumulative' && cum && hasPast && cum.points.length === 1 && (
              <circle className="uh-dot" cx={x(cum.points[0]!.t)} cy={y(cum.points[0]!.v)} r={2.5} />
            )}
            {mode === 'cumulative' && cum && hasPast && cum.points.at(-1) && (
              <circle className="uh-end" cx={x(cum.points.at(-1)!.t)} cy={y(cum.points.at(-1)!.v)} r={3.5} />
            )}
            {mode === 'cumulative' && hasAhead && cum?.projection && (
              <g>
                <path className="uh-proj" d={path([cum.projection.from, cum.projection.to])} />
                <text className="uh-proj-label" x={Math.min(x(cum.projection.to.t), W - PAD.r) - 2}
                  y={Math.max(PAD.t + 18, y(cum.projection.to.v) - 5)} textAnchor="end">projected</text>
              </g>
            )}
            {mode === 'rate' && ratePts.length > 1 && (
              <path className="uh-line" d={path(stepPoints(ratePts))} />
            )}
            {mode === 'rate' && ratePts.map((p) => (
              <circle key={p.t} className="uh-dot" cx={x(p.t)} cy={y(p.v)} r={2.5} />
            ))}
            {mode === 'rate' && ratePts.at(-1) && (
              <circle className="uh-end" cx={x(ratePts.at(-1)!.t)} cy={y(ratePts.at(-1)!.v)} r={3.5} />
            )}
          </g>
          {hover != null && <line className="uh-cross" x1={hover} x2={hover} y1={PAD.t} y2={baseY} />}
        </svg>
      )}
      {tip}
    </div>
  )
}

function ExportButtons({
  label,
  meta,
  points,
  since,
  until,
}: {
  label: string
  meta: AgentUsageExportMeta
  points: readonly AgentUsageExportPoint[]
  since: number
  until: number
}) {
  const [err, setErr] = useState('')
  const run = (owner: Document, format: UsageExportFormat) => {
    setErr('')
    try { downloadAgentUsageHistory(owner, meta, points, since, until, format) }
    catch (e) { setErr(e instanceof Error ? e.message : 'Export failed. Try again.') }
  }
  return <>
    <span className="uh-exports">
      {(['csv', 'jsonl'] as const).map(format => (
        <button key={format} type="button" className="uh-export-btn"
          aria-label={`Export ${label} as ${format.toUpperCase()}`}
          onClick={e => run(e.currentTarget.ownerDocument, format)}>{format.toUpperCase()}</button>
      ))}
    </span>
    {err && <div role="alert" className="uh-error">{err}</div>}
  </>
}

function AccountShareCard({
  share,
  data,
  since,
  until,
  modelFilter,
  accountFilter,
}: {
  share: AgentUsageShare
  data: AgentUsageHistory
  since: number
  until: number
  modelFilter: string
  accountFilter: string
}) {
  const bars: BarPoint[] = share.points.map(p => ({
    t0: Date.parse(p.t0),
    t1: Date.parse(p.t1),
    v: p.share_pct,
  }))
  const exportPoints: AgentUsageExportPoint[] = share.points.map(p => ({
    t0: Date.parse(p.t0),
    t1: Date.parse(p.t1),
    v: p.share_pct,
  }))
  const basisLabel = share.method === 'cost' ? 'cost-weighted' : 'est. (token-weighted)'
  const poolNote = share.pool && share.pool !== 'default' ? share.pool : null
  const subject = data.node_kind === 'project' ? 'project turns' : 'agent turns'

  return (
    <section className="uh-card">
      <div className="uh-card-head">
        <span className="uh-title">Account share · {providerName(share.provider)}</span>
        <span className="dim uh-sub">{share.account_label}</span>
        {poolNote && <span className="dim uh-sub">{poolNote}</span>}
        <span className="dim uh-sub">{basisLabel}</span>
      </div>
      {share.share_pct == null || bars.length === 0 ? (
        <div className="dim uh-empty-series">No comparable usage recorded on this account in this period.</div>
      ) : <>
        <div className="uh-stats">
          <Stat label="share of Orgtree" value={fmtPct(share.share_pct)}
            hint={`Share of Orgtree usage on ${share.account_label} (${basisLabel})`} />
          <Stat label={subject} value={String(share.agent_turns)} />
          <Stat label="account turns" value={String(share.total_turns)} />
          <Stat label="basis" value={share.method === 'cost' ? 'Cost' : 'Tokens (est.)'} />
        </div>
        <MetricPlot
          title={`Account share on ${share.account_label}`}
          mode="rate"
          bars={bars}
          since={since}
          until={until}
          ahead={0}
          fmt={fmtPct}
          percent
        />
        <div className="uh-foot dim">
          {share.window_delta
            ? <span>~{share.window_delta.est_agent_pts} pts of +{share.window_delta.account_delta_pts} pts {share.window_delta.label} delta (est., assumes Orgtree-only traffic)</span>
            : <span>Share of Orgtree usage on {share.account_label} ({basisLabel})</span>}
          <ExportButtons
            label={`Account share ${share.account_label}`}
            meta={{
              node: data.node,
              node_kind: data.node_kind,
              metric: `account-share-${share.account}`,
              unit: '%',
              range: data.range,
              model: modelFilter,
              account: accountFilter || share.account,
            }}
            points={exportPoints}
            since={since}
            until={until}
          />
        </div>
      </>}
    </section>
  )
}

export function AgentUsageView({
  slug,
  nid,
  nodeKind = 'agent',
  refreshKey,
}: {
  slug: string
  nid: string
  nodeKind?: 'agent' | 'project'
  /** Changes when the node completes a turn so the open tab refreshes without polling while idle. */
  refreshKey?: string
}) {
  const remote = useRemoteHere()
  const [range, setRange] = useState<UsageHistoryRange>('7d')
  const [mode, setMode] = useState<ChartMode>('per_bucket')
  const [tokenClass, setTokenClass] = useState<TokenClass>('total')
  const [model, setModel] = useState('')
  const [account, setAccount] = useState('')
  const [data, setData] = useState<AgentUsageHistory | null>(null)
  const [loading, setLoading] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [unsupported, setUnsupported] = useState(false)
  const ahead = useAheadShare()
  const reqId = useRef(0)

  const preflightUnsupported = !!remote && versionNeedsUpdate(remote.version)

  const load = useCallback(async () => {
    if (preflightUnsupported) {
      setUnsupported(true)
      setError(null)
      setLoading(false)
      return
    }
    const id = ++reqId.current
    setLoading(true)
    setError(null)
    setUnsupported(false)
    try {
      const res = await getNodeUsageHistory(slug, nid, range, { model: model || undefined, account: account || undefined })
      if (id !== reqId.current) return
      setData(res)
    } catch (e) {
      if (id !== reqId.current) return
      if (olderEngine(e)) {
        setUnsupported(true)
      } else {
        setError(e instanceof Error ? e.message : String(e))
      }
    } finally {
      if (id === reqId.current) setLoading(false)
    }
  }, [slug, nid, range, model, account, preflightUnsupported])

  const targetRef = useRef(`${slug}\u001f${nid}`)
  useEffect(() => {
    const key = `${slug}\u001f${nid}`
    if (targetRef.current !== key) {
      targetRef.current = key
      setModel('')
      setAccount('')
      setData(null)
    }
  }, [slug, nid])

  useEffect(() => {
    if (targetRef.current !== `${slug}\u001f${nid}`) return
    void load()
  }, [load, refreshKey, slug, nid])

  const since = data ? Date.parse(data.since) : 0
  const until = data ? Date.parse(data.until) : 0
  const busy = loading && data != null && !error
  const rangeLabel = RANGES.find(r => r.id === (data?.range ?? range))?.label ?? range

  const tokenBars = useMemo<BarPoint[]>(() => (
    (data?.buckets ?? []).map(b => ({
      t0: Date.parse(b.t0),
      t1: Date.parse(b.t1),
      v: tokenClassValue(b, tokenClass),
    }))
  ), [data, tokenClass])

  const costBars = useMemo<BarPoint[]>(() => (
    (data?.buckets ?? [])
      .filter(b => b.cost_usd != null && b.known_cost_turns > 0)
      .map(b => ({ t0: Date.parse(b.t0), t1: Date.parse(b.t1), v: b.cost_usd! }))
  ), [data])

  const timeBars = useMemo<BarPoint[]>(() => (
    (data?.buckets ?? [])
      .filter(b => b.ms > 0)
      .map(b => ({ t0: Date.parse(b.t0), t1: Date.parse(b.t1), v: b.ms }))
  ), [data])

  const showModelFilter = (data?.filters.models.length ?? 0) > 1 || !!model
  const showAccountFilter = (data?.filters.accounts.length ?? 0) > 1 || !!account
  const totals = data?.totals
  const provenance = totals ? costProvenanceLabel(totals) : null
  const cacheBase = totals ? totals.input_tokens + totals.cache_read + totals.cache_write : 0
  const cacheHitPct = cacheBase > 0 && totals ? (totals.cache_read / cacheBase) * 100 : null
  const avgTurnMs = totals && totals.ms_turns > 0 ? totals.ms / totals.ms_turns : null
  const avgTurnCost = totals && totals.cost_usd != null && totals.known_cost_turns > 0
    ? totals.cost_usd / totals.known_cost_turns : null
  const keepaliveDrift = totals != null && totals.agent_cost_usd_total > totals.turns_cost_usd_total + 0.005

  const exportMeta = (metric: string, unit: string | null): AgentUsageExportMeta => ({
    node: data?.node ?? nid,
    node_kind: data?.node_kind ?? nodeKind,
    metric,
    unit,
    range: data?.range ?? range,
    model,
    account,
  })

  const tokenExportPoints: AgentUsageExportPoint[] = (data?.buckets ?? []).map(b => ({
    t0: Date.parse(b.t0), t1: Date.parse(b.t1), v: tokenClassValue(b, tokenClass),
  }))
  const costExportPoints: AgentUsageExportPoint[] = (data?.buckets ?? []).map(b => ({
    t0: Date.parse(b.t0), t1: Date.parse(b.t1), v: b.known_cost_turns > 0 ? b.cost_usd : null,
  }))
  const timeExportPoints: AgentUsageExportPoint[] = (data?.buckets ?? []).map(b => ({
    t0: Date.parse(b.t0), t1: Date.parse(b.t1), v: b.ms,
  }))

  const cumCaption = (bars: readonly BarPoint[], fmt: (v: number | null | undefined) => string): string | null => {
    if (mode !== 'cumulative' || ahead <= 0 || !data) return null
    const horizonMs = Math.max(0, aheadAxis(since, until, ahead / 100).right - until)
    const c = buildCumulative(bars, since, until, horizonMs)
    if (!c.projection) return 'projection: not enough activity yet'
    return `projected ${fmt(c.projection.to.v)} by ${fmtStamp(c.projection.to.t)}`
  }

  return (
    <section className="agent-usage uh-root" aria-label={`${nid}'s usage history`}>
      <div className="uh-header">
        <div className="uh-ranges" role="group" aria-label="period" aria-busy={busy}>
          {RANGES.map((r) => (
            <button key={r.id} type="button" className={'uh-range' + (r.id === range ? ' on' : '')}
              aria-pressed={r.id === range} onClick={() => setRange(r.id)}>{r.label}</button>
          ))}
        </div>
        <div className="uh-ranges" role="group" aria-label="chart mode">
          <button type="button" className={'uh-range' + (mode === 'per_bucket' ? ' on' : '')}
            aria-pressed={mode === 'per_bucket'} onClick={() => setMode('per_bucket')}>Per bucket</button>
          <button type="button" className={'uh-range' + (mode === 'cumulative' ? ' on' : '')}
            aria-pressed={mode === 'cumulative'} onClick={() => setMode('cumulative')}>Cumulative</button>
        </div>
        {mode === 'cumulative' && (
          <label className="uh-ahead" title="How much of each cumulative graph's width is the projected-ahead view">
            <span>Projected ahead</span>
            <input type="range" min={0} max={100} step={1} value={100 - ahead}
              aria-label="Projected-ahead share of the graph"
              aria-valuetext={`${ahead}% of the graph`}
              onChange={(e) => setAheadShare(100 - Number(e.target.value))} />
            <output>{ahead}%</output>
          </label>
        )}
        {(showModelFilter || showAccountFilter) && data && (
          <div className="uh-filters" role="group" aria-label="filters">
            {showModelFilter && (
              <Select label="Model" all="All models" value={model} set={setModel}
                options={data.filters.models.map(m => ({ id: m, label: m }))} />
            )}
            {showAccountFilter && (
              <Select label="Account" all="All accounts" value={account} set={setAccount}
                options={data.filters.accounts.map(a => ({
                  id: a.id,
                  label: a.provider ? `${providerName(a.provider)} · ${a.label}` : a.label,
                }))} />
            )}
          </div>
        )}
      </div>

      {unsupported && (
        <div className="uh-empty">
          Per-agent usage history requires Orgtree 4.13.0 or later{remote ? ` on ${remote.name}` : ''}.
        </div>
      )}
      {!unsupported && error && (
        <div role="alert" className="uh-error">
          Usage history unavailable: {error}{' '}
          <button type="button" onClick={() => void load()}>Retry</button>
        </div>
      )}
      {!unsupported && !data && !error && <div role="status" className="dim">Loading usage history…</div>}

      {!unsupported && data && (
        <>
          <div className="uh-period dim">
            {fmtStamp(since)} – {fmtStamp(until)} (now)
            {data.node_kind === 'project' && (
              <> · Sum of {data.member_count} current member{data.member_count === 1 ? '' : 's'}
                {data.members_truncated ? ' (capped at 512)' : ''} (moved agents’ historical turns stay with the agent)</>
            )}
            {mode === 'cumulative' && ahead > 0 && ' · the shaded pane on the right is the future'}
            {data.oldest ? ` · turns kept since ${fmtStamp(data.oldest)}` : ' · no turns recorded yet'}
          </div>

          {data.node_kind === 'project' && data.member_count === 0 ? (
            <div className="uh-empty">
              <b>This project has no current agents.</b> Usage fills in as agents under this project complete turns.
            </div>
          ) : !data.oldest ? (
            <div className="uh-empty">
              <b>No usage recorded yet.</b> Usage fills in as {data.node_kind === 'project' ? 'agents in this project complete' : 'this agent completes'} turns.
            </div>
          ) : data.buckets.length === 0 && !model && !account ? (
            <div className="uh-empty">
              No turns in the last {rangeLabel}. The oldest kept turn is from {fmtStamp(data.oldest)}
              {data.latest ? ` (latest ${fmtStamp(data.latest)})` : ''} — choose a longer period.
            </div>
          ) : data.buckets.length === 0 ? (
            <div className="uh-empty">No turns match these filters.</div>
          ) : totals && (
            <div className={'agent-usage-body' + (busy ? ' busy' : '')}>
              <div className="uh-grid">
                {/* 1. Tokens */}
                <section className="uh-card">
                  <div className="uh-card-head">
                    <span className="uh-title">Tokens</span>
                    <span className="dim uh-sub">measured</span>
                    <select className="uh-filter" aria-label="Token class" title="Token class"
                      value={tokenClass} onChange={(e) => setTokenClass(e.target.value as TokenClass)}>
                      {TOKEN_CLASSES.map(c => <option key={c.id} value={c.id}>{c.label}</option>)}
                    </select>
                  </div>
                  <div className="uh-stats">
                    <Stat label="total" value={fmtTokens(totals.total_tokens)} hint={totals.total_tokens.toLocaleString('en-US')} />
                    <Stat label="input" value={fmtTokens(totals.input_tokens)} hint={totals.input_tokens.toLocaleString('en-US')} />
                    <Stat label="cache read" value={fmtTokens(totals.cache_read)} hint={totals.cache_read.toLocaleString('en-US')} />
                    <Stat label="cache write" value={fmtTokens(totals.cache_write)} hint={totals.cache_write.toLocaleString('en-US')} />
                    <Stat label="output" value={fmtTokens(totals.output_tokens)} hint={totals.output_tokens.toLocaleString('en-US')} />
                    <Stat label="cache hit" value={fmtPct(cacheHitPct)} hint="Cache read share of all input tokens" />
                  </div>
                  <MetricPlot title="Tokens" mode={mode} bars={tokenBars} since={since} until={until} ahead={ahead} fmt={fmtTokens} />
                  <div className="uh-foot dim">
                    {cumCaption(tokenBars, fmtTokens) && <span>{cumCaption(tokenBars, fmtTokens)}</span>}
                    <ExportButtons
                      label="Tokens"
                      meta={exportMeta(`tokens-${tokenClass}`, 'tokens')}
                      points={tokenExportPoints}
                      since={since}
                      until={until}
                    />
                  </div>
                </section>

                {/* 2. Cost (USD) */}
                <section className="uh-card">
                  <div className="uh-card-head">
                    <span className="uh-title">Cost (USD)</span>
                    {provenance && <span className="dim uh-sub">{provenance}</span>}
                  </div>
                  {totals.known_cost_turns === 0 && totals.unknown_cost_turns > 0 ? (
                    <div className="dim uh-empty-series">
                      Cost is not published for this provider — nothing is drawn (never as $0).
                    </div>
                  ) : totals.known_cost_turns === 0 ? (
                    <div className="dim uh-empty-series">
                      No completed cost readings in this period — nothing is drawn (never as $0).
                    </div>
                  ) : <>
                    <div className="uh-stats">
                      <Stat label="total" value={fmtCost(totals.cost_usd)} />
                      <Stat label="avg / turn" value={fmtCost(avgTurnCost)} />
                      <Stat label="priced turns" value={String(totals.known_cost_turns)} />
                      {totals.unknown_cost_turns > 0 && (
                        <Stat label="unknown" value={String(totals.unknown_cost_turns)} hint="Turns with unpublished provider pricing" />
                      )}
                    </div>
                    <MetricPlot title="Cost (USD)" mode={mode} bars={costBars} since={since} until={until} ahead={ahead} fmt={fmtCost} />
                    <div className="uh-foot dim">
                      {cumCaption(costBars, fmtCost) && <span>{cumCaption(costBars, fmtCost)}</span>}
                      {totals.unknown_cost_turns > 0 && (
                        <span>{totals.unknown_cost_turns} turn{totals.unknown_cost_turns === 1 ? '' : 's'} had unknown cost and are excluded</span>
                      )}
                      {keepaliveDrift && (
                        <span>Lifetime total ({fmtCost(totals.agent_cost_usd_total)}) includes earlier prompt-cache keepalives recorded before 4.13.0.</span>
                      )}
                      <ExportButtons
                        label="Cost (USD)"
                        meta={exportMeta('cost-usd', 'USD')}
                        points={costExportPoints}
                        since={since}
                        until={until}
                      />
                    </div>
                  </>}
                </section>

                {/* 3. Turn time */}
                <section className="uh-card">
                  <div className="uh-card-head">
                    <span className="uh-title">Turn time</span>
                    <span className="dim uh-sub">
                      {totals.turns} turn{totals.turns === 1 ? '' : 's'}
                      {totals.keepalives > 0 ? ` · ${totals.keepalives} keepalive${totals.keepalives === 1 ? '' : 's'}` : ''}
                    </span>
                  </div>
                  <div className="uh-stats">
                    <Stat label="total time" value={fmtTurnMs(totals.ms)} />
                    <Stat label="turns" value={String(totals.turns)} />
                    <Stat label="avg / turn" value={fmtTurnMs(avgTurnMs)} hint="Average over turns with recorded duration" />
                    <Stat label="errors" value={String(totals.errors)} />
                    <Stat label="killed" value={String(totals.killed)} />
                  </div>
                  <MetricPlot title="Turn time" mode={mode} bars={timeBars} since={since} until={until} ahead={ahead} fmt={fmtTurnMs} />
                  <div className="uh-foot dim">
                    {cumCaption(timeBars, fmtTurnMs) && <span>{cumCaption(timeBars, fmtTurnMs)}</span>}
                    <ExportButtons
                      label="Turn time"
                      meta={exportMeta('turn-time-ms', 'ms')}
                      points={timeExportPoints}
                      since={since}
                      until={until}
                    />
                  </div>
                </section>

                {/* 4. Account share (est.) */}
                {data.account_shares.map((share) => (
                  <AccountShareCard
                    key={`${share.account}\u001f${share.pool}`}
                    share={share}
                    data={data}
                    since={since}
                    until={until}
                    modelFilter={model}
                    accountFilter={account}
                  />
                ))}
              </div>
            </div>
          )}
        </>
      )}
    </section>
  )
}

import type { UsageHistorySeries } from './api'

export type UsageExportFormat = 'csv' | 'jsonl'
type Reading = { t: number; v: number | null }
const FIELDS = ['timestamp', 'value', 'provider', 'account', 'window', 'group', 'model', 'kind', 'unit'] as const

/** The card supplies the former table's measured points, never its projection
 * or aggregate statistics. No missing observation is invented as zero. */
export function usageExportRows(series: UsageHistorySeries, readings: readonly Reading[]) {
  return [...readings].sort((a, b) => a.t - b.t).map(p => ({
    timestamp: new Date(p.t).toISOString(),
    value: p.v != null && Number.isFinite(p.v) ? p.v : null,
    provider: series.provider, account: series.account, window: series.window,
    group: series.group, model: series.model, kind: series.kind, unit: series.unit,
  }))
}

function csvCell(value: string | number | null): string {
  const text = value == null ? '' : String(value)
  return /[",\r\n]/.test(text) ? `"${text.replace(/"/g, '""')}"` : text
}

export function serializeUsageHistory(series: UsageHistorySeries, readings: readonly Reading[], format: UsageExportFormat): string {
  const rows = usageExportRows(series, readings)
  return format === 'csv'
    ? [FIELDS.join(','), ...rows.map(row => FIELDS.map(field => csvCell(row[field])).join(','))].join('\r\n') + '\r\n'
    : rows.map(row => JSON.stringify(row) + '\n').join('')
}

export function usageExportFilename(series: UsageHistorySeries, since: number, until: number, format: UsageExportFormat): string {
  const safe = (text: string) => text.replace(/[<>:"/\\|?*\u0000-\u001f]/g, '-').trim().slice(0, 36).replace(/[. ]+$/g, '') || 'all'
  const date = (t: number) => new Date(t).toISOString().slice(0, 10)
  return `usage-${[series.provider, series.account, series.window, series.group, series.model].map(safe).join('-')}-${date(since)}_${date(until)}.${format}`
}

/** Use the same Blob/anchor download path as documents and templates. The
 * anchor belongs to the clicked button's document (main frame or popout). */
export function downloadUsageHistory(owner: Document, series: UsageHistorySeries, readings: readonly Reading[],
  since: number, until: number, format: UsageExportFormat): void {
  const blob = new Blob([serializeUsageHistory(series, readings, format)], {
    type: format === 'csv' ? 'text/csv;charset=utf-8' : 'application/x-ndjson;charset=utf-8',
  })
  const url = window.URL.createObjectURL(blob)
  const anchor = owner.createElement('a')
  anchor.href = url
  anchor.download = usageExportFilename(series, since, until, format)
  owner.body.appendChild(anchor)
  try { anchor.click() } finally {
    anchor.remove()
    window.setTimeout(() => window.URL.revokeObjectURL(url), 30_000)
  }
}

export interface AgentUsageExportMeta {
  node: string
  node_kind: 'agent' | 'project'
  metric: string
  unit: string | null
  range: string
  model: string
  account: string
}

const AGENT_FIELDS = ['timestamp', 'bucket_end', 'value', 'node', 'node_kind', 'metric', 'unit', 'range', 'model', 'account'] as const

export interface AgentUsageExportPoint {
  t0: number
  t1: number
  v: number | null
}

/** Measured bucket points for one per-agent usage card (never projections or
 *  aggregates; unknown/missing values stay null / empty CSV cell, never 0). */
export function agentUsageExportRows(meta: AgentUsageExportMeta, points: readonly AgentUsageExportPoint[]) {
  return [...points].sort((a, b) => a.t0 - b.t0).map(p => ({
    timestamp: new Date(p.t0).toISOString(),
    bucket_end: new Date(p.t1).toISOString(),
    value: p.v != null && Number.isFinite(p.v) ? p.v : null,
    node: meta.node,
    node_kind: meta.node_kind,
    metric: meta.metric,
    unit: meta.unit,
    range: meta.range,
    model: meta.model,
    account: meta.account,
  }))
}

export function serializeAgentUsageHistory(
  meta: AgentUsageExportMeta,
  points: readonly AgentUsageExportPoint[],
  format: UsageExportFormat,
): string {
  const rows = agentUsageExportRows(meta, points)
  return format === 'csv'
    ? [AGENT_FIELDS.join(','), ...rows.map(row => AGENT_FIELDS.map(field => csvCell(row[field])).join(','))].join('\r\n') + '\r\n'
    : rows.map(row => JSON.stringify(row) + '\n').join('')
}

export function agentUsageExportFilename(
  meta: AgentUsageExportMeta,
  since: number,
  until: number,
  format: UsageExportFormat,
): string {
  const safe = (text: string) => text.replace(/[<>:"/\\|?*\u0000-\u001f]/g, '-').trim().slice(0, 36).replace(/[. ]+$/g, '') || 'all'
  const date = (t: number) => new Date(t).toISOString().slice(0, 10)
  return `agent-usage-${[meta.node, meta.metric, meta.model || 'all', meta.account || 'all'].map(safe).join('-')}-${date(since)}_${date(until)}.${format}`
}

export function downloadAgentUsageHistory(
  owner: Document,
  meta: AgentUsageExportMeta,
  points: readonly AgentUsageExportPoint[],
  since: number,
  until: number,
  format: UsageExportFormat,
): void {
  const blob = new Blob([serializeAgentUsageHistory(meta, points, format)], {
    type: format === 'csv' ? 'text/csv;charset=utf-8' : 'application/x-ndjson;charset=utf-8',
  })
  const url = window.URL.createObjectURL(blob)
  const anchor = owner.createElement('a')
  anchor.href = url
  anchor.download = agentUsageExportFilename(meta, since, until, format)
  owner.body.appendChild(anchor)
  try { anchor.click() } finally {
    anchor.remove()
    window.setTimeout(() => window.URL.revokeObjectURL(url), 30_000)
  }
}

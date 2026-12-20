// canvas/agytransport.tsx — the agent settings Model tab's Antigravity
// transport row (UX symmetry with canvas/agentharness.tsx).
//
// An Antigravity seat follows the machine-wide App settings -> Runtime
// `antigravity_transport` setting, or keeps its own override (`stream-json`
// or `acp`, stored in `extra.antigravity_transport`). Claude-family tiers
// served through Antigravity (`agy-sonnet`, `agy-opus`) stay pinned to
// `stream-json`.

import { useEffect, useState } from 'react'
import { getRuntimeSettings } from '../api'
import type { AntigravityTransport } from '../types'
import { SetRow } from './settingskit'
import { isCatalogAntigravityClaudeTier } from './shared'

export const isAntigravityClaudeTier = (tier: string): boolean =>
  isCatalogAntigravityClaudeTier(tier)

export const antigravityTransportLabel = (mode: AntigravityTransport): string =>
  mode === 'acp' ? 'ACP' : 'Stream JSON'

export const antigravityTransportOp = (value: string): AntigravityTransport | null =>
  value === 'acp' || value === 'stream-json' ? value : null

export function useAppAntigravityTransport(shown: boolean): AntigravityTransport {
  const [mode, setMode] = useState<AntigravityTransport>('acp')
  useEffect(() => {
    if (!shown) return
    let live = true
    getRuntimeSettings()
      .then((r) => {
        if (live && (r?.antigravity_transport === 'acp' || r?.antigravity_transport === 'stream-json')) {
          setMode(r.antigravity_transport)
        }
      })
      .catch(() => {})
    return () => { live = false }
  }, [shown])
  return mode
}

export function AgentAntigravityTransportRow({
  tier,
  appTransport,
  value,
  saved,
  onChange,
}: {
  tier: string
  appTransport: AntigravityTransport
  value: string
  saved: string
  onChange: (value: string) => void
}) {
  const claudePin = isAntigravityClaudeTier(tier)
  const appLabel = antigravityTransportLabel(appTransport)
  const target: AntigravityTransport = value === 'acp' || value === 'stream-json' ? value : appTransport
  const changed = value !== saved
  const hint = claudePin
    ? 'Claude models through Antigravity stay on Stream JSON.'
    : changed
      ? `Switches to ${antigravityTransportLabel(target)} at the next turn boundary (keeps the conversation; one cold prompt-cache turn).`
      : value
        ? `Its own choice (${antigravityTransportLabel(target)}). A change applies at the next turn boundary.`
        : `Follows the app setting (${appLabel}). A change applies at the next turn boundary.`

  return (
    <SetRow label="Antigravity transport" hint={hint}>
      <select
        aria-label="Antigravity transport"
        value={claudePin && value === 'acp' ? '' : value}
        onChange={(e) => onChange(e.target.value)}
      >
        <option value="">{`Follow app setting (${appLabel})`}</option>
        <option value="acp" disabled={claudePin}>ACP (agy acp, CLI 1.5.30+)</option>
        <option value="stream-json">Stream JSON</option>
      </select>
    </SetRow>
  )
}

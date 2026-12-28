// How this organization stands with a hub, in words: Org settings > Connections and the invite card in a chat say it alike.
import type { NetHub } from '../types'

export const friendlyTokenError = (code?: string | null): string => {
  switch (code) {
    case 'hub_token_required': return 'Access token required'
    case 'hub_token_invalid': return 'Access token invalid'
    case 'hub_token_revoked': return 'Access token revoked'
    case 'hub_token_expired': return 'Access token expired'
    case 'hub_token_scope': return 'Read-only operator token — enter a member token'
    case 'hub_token_unreadable': return 'Access token unreadable after machine move — re-enter token'
    default: return 'Access token required'
  }
}

/** One hub row's status, in words. The ladder is the V1 hub's own:
 *  connected / token hold / retrying — why / connecting… / disabled. */
export const hubStatusText = (h: NetHub): string =>
  h.connected ? `Connected · ${hubVersionText(h)}`
    : !h.enabled ? 'Disabled'
      : h.token_error ? (h.token_error_detail || friendlyTokenError(h.token_error))
        : h.error ? `Retrying — ${h.error}` : 'Connecting…'

/** The version a connected hub reports (user request 2026-10-08); a hub that
 *  reports none (mail hub v1) reads as unknown. */
export const hubVersionText = (h: NetHub): string => `hub version ${h.version || 'unknown'}`

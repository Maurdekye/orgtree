// localmcp.ts — other programs on this computer: the desktop's MCP endpoint
// for a program such as Claude Code (docs/rust-engine/local-mcp.md).
//
// The view is a pushed app-feed value (`local_mcp`). Only a desktop's own
// engine publishes it, so its absence is how a window knows there is nothing
// to offer (a standalone engine serves the same tools on its own address).
import { req } from './api'
import { useAppValue } from './appfeed'

/** `GET /api/local-mcp`, and the app value `local_mcp`. */
export interface LocalMcpView {
  on: boolean
  port: number
  default_port: number
  /** the address a program is given */
  url: string
  /** blocked: another program has the port (`reason` says so) */
  state: 'off' | 'starting' | 'on' | 'blocked'
  reason: string | null
  /** never the key itself; `last_used_at` is since the engine started */
  key: { created_at: string; last_used_at: string | null } | null
  /** in the answer that made a key, and nowhere else */
  made?: MadeKey
}

export interface MadeKey { key: string; command: string }

/** What this desktop offers other programs, or null where it cannot. */
export const useLocalMcp = (): LocalMcpView | null => useAppValue<LocalMcpView>('local_mcp') ?? null

const json = (method: string, body: unknown): RequestInit =>
  ({ method, headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body) })

export const getLocalMcp = (): Promise<LocalMcpView> => req('/api/local-mcp', undefined, 30000, [], false)
export const setLocalMcp = (patch: { on?: boolean; port?: number }): Promise<LocalMcpView> =>
  req('/api/local-mcp', json('PUT', patch), 30000, [], false)
export const newLocalMcpKey = (): Promise<LocalMcpView> =>
  req('/api/local-mcp/key', { method: 'POST' }, 30000, [], false)

/** The line that takes an earlier connection out of Claude Code, which keeps one per name. */
export const REMOVE_COMMAND = 'claude mcp remove --scope user orgtree'

export const stateWord = (view: LocalMcpView): string =>
  ({ off: 'Off', starting: 'Starting...', on: 'On', blocked: 'Port in use' })[view.state]

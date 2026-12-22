// canvas/toolswitches.ts: what a switch on the Tools tab shows and does, one rule for an agent's settings and a
// draft hire (USER 2026-12-22 mf3c8f7904769 "that shouldnt be a wall for the user", medf4b2b4b619 "it should
// auto-bubble up tool grants like that"). A tool the superior lacks has no effect on the agent, so its switch
// shows off, even where the agent's own settings still store it. Turning it on is a grant to the superiors too:
// it is kept in `raise`, sent as `raise_tools` (engine: scope::tool_grant), and nothing else that is stored is
// passed up.
import type { OrgtreeToolGroup, RaiseTools, ToolGrant } from '../types'

export type NativeTool = 'bash' | 'web' | 'edit' | 'subagents'
/** one switch: a native tool, "Disabled by Orgtree", an Orgtree group, or an MCP server (`mcp:*` = all of them) */
export type ToolKey = NativeTool | 'orgtree_disabled' | `orgtree:${OrgtreeToolGroup}` | `mcp:${string}`
type Tools = Partial<ToolGrant>

const groupOf = (key: ToolKey) => key.startsWith('orgtree:') ? key.slice(8) as OrgtreeToolGroup : null
const serverOf = (key: ToolKey) => key.startsWith('mcp:') ? key.slice(4) : null

/** Does this scope have the tool? `null` = the user, who has everything. Missing switches read as the engine reads them. */
export function hasTool(tools: Tools | null | undefined, key: ToolKey): boolean {
  if (tools == null) return true
  const group = groupOf(key), server = serverOf(key)
  // an old Logo denial also denies Org-modifying tools until that group is set itself (engine tool_groups::enabled)
  if (group) return (group === 'orgmod' ? tools.orgtree?.orgmod ?? tools.orgtree?.logo : tools.orgtree?.[group]) !== false
  if (server) return (tools.mcp ?? []).includes('*') || (tools.mcp ?? []).includes(server)
  return key === 'orgtree_disabled' ? tools.orgtree_disabled === true : tools[key as NativeTool] !== false
}

function withTool<T extends Tools & { mcp: string[] }>(tools: T, key: ToolKey, on: boolean, servers: string[]): T {
  const group = groupOf(key), server = serverOf(key)
  if (group) return { ...tools, orgtree: { ...tools.orgtree, [group]: on } }
  if (!server) return { ...tools, [key]: on }
  if (server === '*') return { ...tools, mcp: on ? ['*'] : [...servers] }
  const all = tools.mcp.includes('*')
  return { ...tools, mcp: on ? (all || tools.mcp.includes(server) ? tools.mcp : [...tools.mcp, server])
    : (all ? servers : tools.mcp).filter(s => s !== server) }
}

export interface ToolSwitch { checked: boolean; missing: boolean; onChange: (on: boolean) => void }
export interface ToolSwitches<T> {
  tools: T; setTools: (next: T) => void
  /** what is stored before this edit */
  stored: Tools
  parent: Tools | null | undefined
  /** what the user turned on here although the superior lacks it */
  raise: readonly ToolKey[]; setRaise: (next: ToolKey[]) => void
  servers?: string[]
}

export function toolSwitch<T extends Tools & { mcp: string[] }>(s: ToolSwitches<T>, key: ToolKey): ToolSwitch {
  const missing = !hasTool(s.parent, key)
  const raised = s.raise.includes(key) || (key.startsWith('mcp:') && s.raise.includes('mcp:*'))
  return {
    missing, checked: hasTool(s.tools, key) && (!missing || raised),
    onChange: on => {
      if (missing) s.setRaise(on ? [...s.raise.filter(k => k !== key), key] : s.raise.filter(k => k !== key))
      // stored already, without effect: on needs only the superiors; off again leaves it as it was
      if (missing && hasTool(s.stored, key) && hasTool(s.tools, key)) return
      s.setTools(withTool(s.tools, key, on, s.servers ?? []))
    },
  }
}

/** `raise` as the engine takes it; undefined when nothing the agent has now is to be passed up. */
export function raiseTools(raise: readonly ToolKey[], tools: Tools): RaiseTools | undefined {
  const out: RaiseTools = {}
  for (const key of raise) {
    if (!hasTool(tools, key)) continue
    const group = groupOf(key), server = serverOf(key)
    if (group) out.orgtree = { ...out.orgtree, [group]: true }
    else if (server) out.mcp = [...out.mcp ?? [], server]
    else out[key as NativeTool | 'orgtree_disabled'] = true
  }
  return Object.keys(out).length ? out : undefined
}

export const NOT_HELD_PERMISSION = 'The superior does not have this permission. Turning it on gives it to the superiors too.'
export const NOT_HELD_TOOL = 'The superior does not have this tool. Turning it on gives it to the superiors too.'

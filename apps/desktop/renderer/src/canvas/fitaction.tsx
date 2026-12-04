// fitaction.tsx - a desk table's action button content: its icon and its label. The fitting tables' compact step
// (fittable.ts, CSS .fit-rows.fit-4) shows only the icon; the button's tooltip keeps what it does.
import type { ComponentType } from 'react'

export function FitAction({ Icon, label }: { Icon: ComponentType<{ className?: string; fontSize?: 'inherit' }>; label: string }) {
  return <><Icon className="listener-action-icon" fontSize="inherit" /><span className="listener-action-label">{label}</span></>
}

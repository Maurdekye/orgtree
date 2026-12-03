import { useLayoutEffect, useRef, useState } from 'react'
import type { HTMLAttributes } from 'react'

/** Normal-zoom card names reveal only when hovered and actually clipped.
 * The copy shares the name's offset and ignores pointer input; far-zoom names
 * have their own floating presentation. Other desks, including popped-out
 * ones, do not suppress this normal-card plate (USER 2026-10-26). Agent and
 * project cards use this; their own desk view removes the normal name. */
export function CardName({ text, hovered, layoutKey, ...props }: {
  text: string
  hovered: boolean
  layoutKey?: string
} & HTMLAttributes<HTMLSpanElement>) {
  const ref = useRef<HTMLSpanElement>(null)
  const [at, setAt] = useState<{ left: number; top: number } | null>(null)
  const atRef = useRef<{ left: number; top: number } | null>(null)
  atRef.current = at
  useLayoutEffect(() => {
    const el = ref.current
    const next = hovered && el && el.scrollWidth > el.clientWidth
      ? { left: el.offsetLeft, top: el.offsetTop } : null
    const cur = atRef.current
    if (cur === next || (cur && next && cur.left === next.left && cur.top === next.top)) return
    atRef.current = next
    setAt(next)
  }, [hovered, text, layoutKey])
  return <>
    <span {...props} ref={ref} className="name">{text}</span>
    {at && <span className="name-full" data-card-fit-overlay="true" aria-hidden="true" style={at}>{text}</span>}
  </>
}

import { useCallback, useRef } from 'react'

/** A function whose IDENTITY never changes and which always calls the latest `fn`.
 *
 *  For EVENT HANDLERS passed to a memoized subtree (`OrgCanvas`): an inline handler is a new function
 *  on every render of its owner, which makes every memo below it useless, so one App render (any
 *  app-feed frame) re-rendered the whole canvas (4.8.1 perf fix 2). ⚠ NEVER FOR A RENDER PROP or
 *  anything called DURING render: the memoized child would not re-render when the closure's inputs
 *  change, and would draw stale state. Those need `useCallback` with their real dependencies. */
export function useStableFn<A extends unknown[], R>(fn: (...args: A) => R): (...args: A) => R {
  const latest = useRef(fn)
  latest.current = fn
  return useCallback((...args: A) => latest.current(...args), [])
}

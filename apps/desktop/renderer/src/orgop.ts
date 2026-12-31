// orgop.ts — an organization operation as the window runs it: what follows a finished one, a failed one and a mere read.
import type { OpRequest, OpResult } from './types'
import type { OpOptions } from './canvas/shared'

export interface OpEffects {
  run: (body: OpRequest) => Promise<OpResult>
  renamed: (r: OpResult) => void
  warnings: (r: OpResult) => void
  /** read the tree and the organization list again: the user just changed something and is looking for it */
  refresh: () => void
  failed: (message: string) => void
}

/** A read (`opts.read`) changes nothing, so nothing is read again after it: a list that reads its rows one by one would
 *  otherwise ask for the whole organization once per row. */
export function windowOp(body: OpRequest, opts: OpOptions | undefined, on: OpEffects): Promise<OpResult> {
  return on.run(body).then((r) => {
    on.renamed(r); on.warnings(r)
    if (!opts?.read) on.refresh()
    return r
  }).catch((e: Error) => { if (!opts?.quiet) on.failed(e.message); throw e })
}

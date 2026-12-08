// canvas/hireaccount.ts: the account a hire names by itself.
//
// USER RULING 2026-11-14 08:44:53Z, "Pre-select an account" (order ruled by
// the coordinator the same day). A hire that names no account lands on the
// organization's default account, else on the engine's own sign-in, whether
// or not that one can run the model. On an engine whose own sign-in is signed
// out (a headless engine is signed in to account folders) that hire was made
// and its first turn failed. So the hire surfaces pick who runs it, the form
// shows the pick in its Account row, and the user can change it there:
//
//   1. the organization's default account, when it can run the model (a
//      metered key too: the user chose it as the default);
//   2. else the one with the most room among the engine's own sign-in and the
//      accounts that can run the model, ranked together: a reset within a day
//      first, then lower usage; one whose usage is not known after every one
//      that is. An account or sign-in with a window the model spends at 100%
//      is not among them. A metered key is never picked for the user.
//   3. nothing can run it: nothing is named (and the tile is greyed).
//
// The engine does the ranking (`by_room` of the staffing answer,
// `domain::staffing::room_order`, 4.6.0 on). An engine from before it lists
// the accounts by name and says nothing of room: there the own sign-in comes
// first when it can run the model, as a hire went before, else the first
// account by name.
//
// WHAT IS RETURNED is what the hire must say to land on the pick. A hire that
// says nothing already lands on the default account or, with none, on the own
// sign-in: when that is the pick, nothing is named, and the form shows that
// sign-in as it always did. In every other case the pick is named, the own
// sign-in too (`<provider>/primary`), so a hire can never fall through to a
// default account that cannot run the model.
//
// Everything comes from the warm staffing answer: nothing is fetched when a
// form opens. With no answer yet, or a model it does not list, nothing is
// named and the engine decides at the door.
import { primaryAccount } from '../accountidentity'
import { MUSE_TIERS, providerOf, tierLabel } from './shared'
import { museHireAccount } from './musehire'
import { formatLimitWarning, formatLimitWarnings, hireTierLimitWarnings, peekStaffingOptions } from './staffingoptions'

/** The organization's default account as an account id: null when there is
 *  none, or when it is the engine's own sign-in under one of its names. */
const defaultAccountId = (orgDefault: string | null | undefined): string | null => {
  const value = orgDefault?.trim()
  return !value || value === 'primary' || value === 'default' || value.endsWith('/primary') ? null : value
}

/** The account a hire of `tier` in `org` should name, or undefined to name none. */
export function hireAccount(org: string, tier: string, orgDefault: string | null | undefined): string | undefined {
  // a Muse seat goes by each login's own catalog (`museHireAccount`)
  if (MUSE_TIERS.includes(tier)) return museHireAccount(org, tier, orgDefault)
  const offered = peekStaffingOptions(org)?.tiers?.find((t) => t.tier === tier)
  if (!offered) return undefined
  const own = primaryAccount(offered.provider ?? providerOf(tier))
  const chosen = defaultAccountId(orgDefault)
  const chosenRow = chosen ? offered.accounts.find((a) => a.value === chosen) : undefined
  // 1. the default account can run it without being at a limit: a plain hire lands there
  if (chosenRow && !chosenRow.limit_warning) return undefined
  // 2. the most room (or soonest reset when all signed-in accounts are limited), as the engine ranks it
  const ownOk = offered.native_ok ?? offered.default_ok
  const ranked = offered.by_room
    ?? [...(ownOk ? [own] : []), ...offered.accounts.filter((a) => !a.ambient && a.kind !== 'apikey').map((a) => a.value)]
  const pick = ranked[0]
  if (pick === undefined) return undefined
  if (chosen && pick === chosen) return undefined
  // saying nothing lands on the own sign-in only while there is no default account
  return pick === own && !chosen ? undefined : pick
}

/** Formatted limit warning for the account a draft hire will land on (explicit
 *  selection if given, otherwise automatic placement / org default / native).
 *  Returns null when that account has room or no staffing answer is loaded. */
export function draftAccountLimitWarning(
  org: string, tier: string, orgDefault: string | null | undefined, explicitAccount?: string | null,
): string | null {
  const offered = peekStaffingOptions(org)?.tiers?.find((t) => t.tier === tier)
  const own = primaryAccount(offered?.provider ?? providerOf(tier))
  const rawExplicit = explicitAccount?.trim()
  const effective = rawExplicit
    || hireAccount(org, tier, orgDefault)
    || defaultAccountId(orgDefault)
    || own
  if (!offered) return formatLimitWarnings(hireTierLimitWarnings(tier))
  const isNative = effective === own || effective === 'primary' || effective === 'default'
  if (isNative) {
    if (offered.native_limit_warning) {
      return `${formatLimitWarning(offered.native_limit_warning)}. Hiring still works; it will wait if refused.`
    }
    if (offered.native_ok === true) return null
    return formatLimitWarnings(offered.limit_warnings ?? hireTierLimitWarnings(tier))
  }
  const row = offered.accounts.find((a) => a.value === effective || a.id === effective)
  if (row) {
    return row.limit_warning
      ? `${formatLimitWarning(row.limit_warning)}. Hiring still works; it will wait if refused.`
      : null
  }
  return formatLimitWarnings(offered.limit_warnings ?? hireTierLimitWarnings(tier))
}

/** ONLY A METERED KEY CAN RUN IT (coordinator's ruling 2026-11-14, the key-only
 *  case): the organization's default account cannot run the model, the
 *  engine's own sign-in is signed out or at its limit, no account folder can,
 *  and a metered key can. A key is never picked for the user, and a hire that
 *  names nothing would land on a login that cannot run the model. So the tile
 *  stays offered, the form's Account row reads "Choose an account", and the
 *  hire waits until the user picked the key (`hireAwaitsAccount`). An
 *  OpenRouter model is not this case: its keys are its accounts and the
 *  engine places a hire on one (its own lane is then runnable). */
export function hireNeedsChoice(org: string, tier: string, orgDefault: string | null | undefined): boolean {
  if (MUSE_TIERS.includes(tier)) return false
  const offered = peekStaffingOptions(org)?.tiers?.find((t) => t.tier === tier)
  if (!offered) return false
  const chosen = defaultAccountId(orgDefault)
  if (chosen && offered.accounts.some((a) => a.value === chosen)) return false
  if (offered.native_ok ?? offered.default_ok) return false
  const ranked = offered.by_room ?? offered.accounts.filter((a) => !a.ambient && a.kind !== 'apikey').map((a) => a.value)
  return ranked.length === 0 && offered.accounts.some((a) => !a.ambient)
}

/** Whether a hire of `tier` must not go out yet: only a metered key can run
 *  it and the user has named no account. */
export const hireAwaitsAccount = (org: string, tier: string, orgDefault: string | null | undefined,
  account: string | null | undefined): boolean => !account && hireNeedsChoice(org, tier, orgDefault)

/** What a surface says when it does not make such a hire. */
export const chooseAccountText = (tier: string): string =>
  `Only a metered API key can run ${tierLabel(tier)} here. Choose it as the account in the hire's settings to hire.`

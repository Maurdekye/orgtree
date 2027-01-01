import { StorageBlock } from './storageblock'
import { agentSuperior, effectiveReports, isTopLevel } from './shared'
import { watchdogActions } from './objectactions'
import { WatchdogCountdown } from './watchdogcountdown'
import { watchdogDescription } from './watchdogdescription'
import { AppDogFields } from './appdog'
import { setProjectIcon, setWatchdogConnectionMessages } from '../api'
import { WatchdogLink } from './watchdoglink'
import {useDogRoute} from './watchdogroute'
import {slotClaimLeaseState} from './slotclaim'
import type {SlotClaimLeaseState} from './slotclaim'
import { useSurfaceDocument } from '../popout'
import { useHostOs } from '../hostos'
import { userGesture } from '../historyapi'
import { historyUndo } from '../historyregistry'
import { lineageCount } from '../archived'
// canvas/modals.tsx — the config modals: the in-page ConfirmModal, the
// pre-hire permissions modal (DraftScopeModal), the per-node ⚙ config
// (NodeConfig) with the shared MCP checklist, and the retired/crowd pile
// picker. Extracted verbatim from Canvas.tsx in the phase-3 split.
//
// The org agent-hire defaults ALSO live here, but they are no longer a modal
// — `HireDefaultsTab` is a tab body inside org settings now (user
// 2026-09-11). It stayed in this file because TOOL_LABELS, VIS_OPTIONS and
// McpChecklist are module-private and shared with the two scope modals
// below; moving it out would have had to export all three.

import { useEffect, useId, useMemo, useRef, useState } from 'react'
import { FAST_MODE_HELP, useFastMode } from './fastmode'
import { blankVersionLabel, versionScopePayload } from './modelversion'
import { FastHireDefaults } from './fastdefaults'
import { NativeReplacementToggle } from './nativepermissions'
import { hasTool, NOT_HELD_PERMISSION, NOT_HELD_TOOL, raiseTools, toolSwitch } from './toolswitches'
import type { ToolKey, ToolSwitch, ToolSwitches } from './toolswitches'
import { ORGTREE_GROUPS, PERMISSION_OPTIONS, SESSION_OPTIONS, TOOL_LABELS, VIS_OPTIONS } from './settinglabels'
import type { ReactNode } from 'react'
import type {
  ChatInit, DirGrant, McpServerInfo, ProviderInfo, RaiseTools, ToastFn, ToolGrant, TreePayload, Watchdog,
} from '../types'
import {
  assignAccount, dissolveAll, getChat, getCompleteTree, getMcpServers, refreshMcpServers, refreshSkills, refreshGlobalInstructions, getOrgAccounts,
  req, saveScope, watchdogAction, getRuntimeSettings } from '../api'
import { CHANGED_WHILE_EDITING, ChangedUnder, ConflictNotice, agentFieldWords, conflictSentence, saveConflictOf, textBase } from '../saveconflict'
import type { SaveConflict } from '../saveconflict'
import { pickFolder } from '../picker'
import {
  CloseIcon, DeleteIcon, FolderIcon, LayersIcon, SettingsIcon,
} from '../icons'
import { agentNavProps, agentTooltipProps } from './agentnav'
import { hireTierChoices, ALL_PRESENT, antigravityTierOffer, claudeTierOffer, CONDITIONAL_CLAUDE_TIERS, bySeatDesc, anyTierSeat, codexTierOffer, CODEX_TIERS, ANTIGRAVITY_TIERS, MUSE_TIERS, museEffortLevels, museOffersOn, museTierOffer, museUnofferedWhy, fmtCredits, hireOf, isLangServerTier, isOpenRouterTier, langserverTierIds, modelChoiceLabel, modelChoiceTitle, MODEL_VERSIONS, optInLegacyHidden, openrouterTierIds, orderAntigravityTiers, pileOrder, PROVIDER_LABEL, providerOf, stateLabel, TIER_LETTER, tierLabel, TIERS, tierShown, USER, useEsc, useShowLegacyModels } from './shared'
import type { HireProviders, ProviderPresence } from './shared'
import type { CanvasNode, DraftScope, DraftState, OpFn, Pile } from './shared'
import { ModalOverPins, PinFrame } from './modalpin'
import { instanceKind } from '../modalkinds'
import { SetBlock, SetGroup, SetRow, SetToggle, SettingsTabs, SettingsTabPanel, renameReady, useSettingsTarget } from './settingskit'
import type { SettingsTarget } from './settingskit'
import { SettingsSearch, settingsSearchEscape } from './settingssearch'
import { fmtAge } from '../timefmt'
import { ageTitle, turnEndedTitle } from './listage'
import { AccountSelect } from './accountselect'
import { AgentHarnessRow, harnessOp, useHireHarness, useNodeHarness } from './agentharness'
import { AgentAntigravityTransportRow, antigravityTransportOp, isAntigravityClaudeTier, useAppAntigravityTransport } from './agytransport'
import { formatLimitWarning, peekStaffingOptions, ownEffort, seatEffortLevels, useHireTierLimitWarnings } from './staffingoptions'
import { useAgyModelsRefresh } from './shared'
import { draftAccountLimitWarning, hireAccount, hireNeedsChoice } from './hireaccount'
import { accountProvider, accountValue, primaryAccount, providerAccounts } from '../accountidentity'
import type { AccountChoicePayload, AccountChoiceRow, HostIdentity } from '../accountidentity'
import { registryProviderName } from '../registrylabels'
import { EFFORT_CHANGE_HELP } from './effort'
import { EffortBar } from './effortbar'
import { CreditGrant, CreditGrantControl } from './creditgrant'
import { AgentHistoryView } from './historyview'
import { AgentDirectoryProvider, nodeTierOf, TierChip } from './identity'
import type { RefRoutes } from './reflinks'
import { useRecordHistory } from '../recordpanelhooks'
import { AgentStatesView, liveRecordedState } from './statesview'
import { AgentUsageView } from './agentusageview'
import { slotCount } from './slots'
import { ProjectPolicyFields } from './projectpolicy'
import { projectThemeFromNode } from '../projecttheme'
import { ProjectMark, ProjectThemeFields, projectIconUpload } from './projecttheme'
import type { ProjectPolicySettings } from '../types'
import { eventListenersOn } from './listeners'
import { getRetiredPage, useRetiredPages } from './retiredpages'
import { useCheckWhenShort } from './loadmore'

export interface ConfirmModalProps {
  title: ReactNode
  body?: ReactNode
  confirmLabel: ReactNode
  onConfirm: () => void
  confirmDisabled?: boolean
  confirmTitle?: string
  altDisabled?: boolean
  /** a FORM dialog, not a destructive confirmation: its main button is the
   *  primary action, and focus opens on its first field */
  form?: boolean
  close: () => void
  /** FR-24: an optional SECOND way through — same confirmation gate, a
   *  different action (the compact dialog offers cheap compact beside the
   *  harness compact). Both run through close-then-act like onConfirm. */
  altLabel?: ReactNode
  onAlt?: () => void
  /** a THIRD way through, not a destructive one (the org mailbox's drop question offers "Open a thread…" beside
   *  holder and weak link): a plain button, close-then-act like the others. `thirdTitle` says why it is off. */
  thirdLabel?: ReactNode
  onThird?: () => void
  thirdDisabled?: boolean
  thirdTitle?: string
}

// The controls a keyboard can reach inside a dialog box, in document order,
// as they stand RIGHT NOW — asked at every keypress, never cached, so a button
// disabled mid-dialog drops out and one a re-render adds joins in. Attribute
// checks only: the box has no layout-hidden controls, and whether the browser
// really focuses each one is what `confirmfocus_probe.py` measures.
function tabbablesIn(root: HTMLElement): HTMLElement[] {
  return Array.from(root.querySelectorAll<HTMLElement>(
    'button, [href], input, select, textarea, [tabindex]'))
    .filter((el) => el.tabIndex >= 0 && !el.hasAttribute('disabled')
      && !el.closest('[hidden]'))
}

// in-page confirmation (user ruling: never a native OS dialog)
//
// Keyboard access (incremental-UX item 6, 2026-09-04): before this, opening
// the popup left focus on the button that opened it, the next Tab went to a
// background control, and nothing announced a dialog. Now the box is a
// role=dialog named by its title, focus moves INTO it on open, Tab and
// Shift+Tab cycle inside it, and closing hands focus back to the opener when
// that still makes sense. Same popup, same buttons, same Escape, same
// confirmation policy.
//
// Initial focus is CANCEL, not confirm: every caller's confirm is
// destructive (delete, retire, dissolve, rescind, dissolve-all, cross-provider
// reset, compaction), so Enter must not fire it by accident.
export function ConfirmModal({ title, body, confirmLabel, onConfirm, close,
  altLabel, onAlt, confirmDisabled, confirmTitle, altDisabled, form, thirdLabel, onThird, thirdDisabled, thirdTitle }: ConfirmModalProps) {
  const ownerDocument = useSurfaceDocument()
  useEsc(close)
  const boxRef = useRef<HTMLDivElement>(null)
  const cancelRef = useRef<HTMLButtonElement>(null)
  const titleId = useId()
  const bodyId = useId()
  useEffect(() => {
    const box = boxRef.current
    if (!box) return
    // whoever had focus when we opened is the opener — remembered by
    // identity, so a re-render that replaces it is a stale opener, not a
    // focus target
    const opener = ownerDocument.activeElement instanceof (ownerDocument.defaultView!.HTMLElement)
      ? ownerDocument.activeElement : null
    ;((form ? box.querySelector<HTMLElement>('input, select, textarea') : null) ?? cancelRef.current ?? box).focus()
    if (!box.contains(ownerDocument.activeElement)) box.focus()
    // Tab containment lives on the DOCUMENT rather than the box so that a
    // Tab pressed while focus is on <body> (the opener was removed, or a
    // control the focus sat on vanished) still lands in the dialog instead
    // of walking the page behind it. Registered and removed together with the
    // dialog's own lifetime — the removal below is what keeps a closed dialog
    // from trapping the page.
    const onTab = (e: KeyboardEvent) => {
      if (e.key !== 'Tab' || e.defaultPrevented) return
      const items = tabbablesIn(box)
      const i = items.indexOf(ownerDocument.activeElement as HTMLElement)
      e.preventDefault()
      if (!items.length) { box.focus(); return }
      const step = e.shiftKey ? -1 : 1
      const next = i < 0
        ? (e.shiftKey ? items[items.length - 1] : items[0])
        : items[(i + step + items.length) % items.length]
      next?.focus()
    }
    ownerDocument.addEventListener('keydown', onTab, true)
    return () => {
      ownerDocument.removeEventListener('keydown', onTab, true)
      // Return focus to the opener only when nothing else claimed it: the
      // confirmed action may have moved focus itself (a hire walks you to
      // the new desk's composer), and that choice wins. An opener that is
      // gone (its card was deleted, its panel closed with us) is not
      // focused — that would throw focus at a detached node.
      const active = ownerDocument.activeElement
      const focusLeft = active && active !== ownerDocument.body && !box.contains(active)
      if (!focusLeft && opener && opener.isConnected
        && opener !== ownerDocument.body) opener.focus()
    }
  }, [ownerDocument])
  return (
    <ModalOverPins><div className="overlay" onClick={close} onPointerDown={(e) => e.stopPropagation()}>
      <div className="settings content-height confirm-box" ref={boxRef} tabIndex={-1}
        role="dialog" aria-modal="true"
        aria-labelledby={titleId}
        aria-describedby={body ? bodyId : undefined}
        onClick={(e) => e.stopPropagation()}>
        <h3 id={titleId}>{title}</h3>
        {body && <div className="confirm-body" id={bodyId}>{body}</div>}
        <div className="row">
          <button className={form ? 'primary' : 'danger solid'} disabled={confirmDisabled} title={confirmTitle}
            onClick={() => { close(); onConfirm() }}>{confirmLabel}</button>
          {altLabel && onAlt &&
            <button className="danger" disabled={altDisabled}
              onClick={() => { close(); onAlt() }}>{altLabel}</button>}
          {thirdLabel && onThird &&
            <button disabled={thirdDisabled} title={thirdTitle}
              onClick={() => { close(); onThird() }}>{thirdLabel}</button>}
          <button ref={cancelRef} onClick={close}>cancel</button>
        </div>
      </div>
    </div></ModalOverPins>
  )
}
// An mqtt dog's broker connection, or a websocket dog's server connection, in
// one line (docs/rust-engine/mqtt-watchdogs.md, websocket-watchdogs.md): how
// long it has been so, "connected for 41h" (coordinator 2026-10-19 23:57Z).
function feedConnection(dog: Watchdog): string {
  const c = dog.connection
  if (!c) return 'not connected yet'
  const lasted = c.since ? ` for ${fmtAge(c.since)}` : ''
  switch (c.state) {
    case 'connected': return `connected${lasted}`
    case 'connecting': return 'connecting…'
    case 'down': return `down${lasted}: ${c.error ?? 'unreachable'}; it retries on its own`
    case 'refused': return `refused by the ${dog.kind === 'mqtt' ? 'broker' : 'server'}${lasted}: ${c.error ?? ''}; fix it, then resume to retry now`
  }
}

// A websocket dog's hello or heartbeat message as its text frame.
const frameText = (m: unknown) => typeof m === 'string' ? m : JSON.stringify(m)

// FR-18: the watchdog detail panel — the click-through half of the user's
// spec ("clicking on them shows a description of the process / command /
// file they're watching. they have a mail tab showing the events they've
// sent out"). Read-only over the dog's config (a dog is re-created, not
// edited) + the user's pause/resume/remove.
export function WatchdogPanel({ slug, dog, dogs, op, toast, close }: {
  slug: string
  dog: Watchdog
  dogs?: Watchdog[]
  op?: OpFn
  toast: ToastFn
  close: () => void
}) {
  // user bug 2026-08-12 + 2026-08-14: long commands were unreadable — first
  // truncated with no recourse, then the full text hid behind a click nobody
  // found. The detail panel now OPENS with the whole target/pattern wrapped
  // in view; the click survives as a collapse for a screen-filling one.
  const [expTarget, setExpTarget] = useState(true)
  const [expPattern, setExpPattern] = useState(true)
  const [connectNotify, setConnectNotify] = useState(dog.connection_messages ?? 'notice')
  const [connectSaving, setConnectSaving] = useState(false)
  useEffect(() => { setConnectNotify(dog.connection_messages ?? 'notice') }, [dog.id, dog.connection_messages])
  const changeConnectNotify = async (mode: 'notice' | 'wake' | 'off') => {
    setConnectSaving(true)
    try { const saved = await setWatchdogConnectionMessages(slug,dog.id,mode); setConnectNotify(saved.connection_messages) }
    catch(e) { toast([`error: ${(e as Error).message}`]) }
    finally { setConnectSaving(false) }
  }
  const route=useDogRoute()
  const [slotLease,setSlotLease]=useState<{key:string;value:SlotClaimLeaseState}|null>(null)
  const leaseKey=JSON.stringify([slug,dog.id,dog.target,dog.lease??''])
  useEffect(()=>{
    if(dog.kind!=='slot'||!dog.lease||!op)return
    let live=true
    setSlotLease(null)
    const project=dog.target.replace(/^@/,'')
    op({op:'slot_status',node:project}).then(result=>{
      const value=slotClaimLeaseState(result,dog.lease!,project)
      if(live&&value)setSlotLease({key:leaseKey,value})
    }).catch(()=>{})
    return ()=>{live=false}
  },[slug,dog.kind,leaseKey,op,route?.slotLeases])
  const description = watchdogDescription(dog.kind === 'websocket' || dog.kind === 'mqtt' ? {...dog,connection_messages:connectNotify} : dog, dogs, slotLease?.key===leaseKey?slotLease.value:undefined)
  const act = (a: 'pause' | 'resume' | 'remove') =>
    watchdogAction(slug, dog.id, a)
      .then((r) => { toast([`${dog.name}: ${r.state}`]); if (a === 'remove') close() })
      .catch((e: Error) => toast([`error: ${e.message}`]))
  const actions = watchdogActions(dog, act).filter((entry): entry is import('./contextmenu').MenuItem => entry !== 'sep' && !('kind' in entry))
  return (
    <PinFrame kind={instanceKind('watchdog', dog.id)} restore={{ watchdog: dog.id }} title={`${dog.name} · watchdog`} panel="settings content-height watchdog-detail"
      close={close}>
        <h3><WatchdogLink dog={dog} org={slug} atDestination/></h3>
        {/* THE DOG'S LIVE STATE IS NOT ITS NAME. It used to sit inside the h3,
            which a pinned window hides along with the duplicated heading —
            and 'departing' is exactly the thing you keep a watchdog window
            open to watch. Outside it, visible in both modes (Astra
            2026-09-06). */}
        <div className="dim modalpin-subtitle">
          watchdog · {dog.spent ? 'departing' : dog.state}
          {dog.once && <span className="wd-once-label">one-shot dog</span>}</div>
        <div className="wd-overview">
          <div className="wd-type">{description.type}</div>
          <p className="wd-description">{description.summary}</p>
          <div className="dim wd-delivery">{description.delivery}</div>
        </div>
        {dog.template_warning && <div className="ask-warn" role="alert">{dog.template_warning}</div>}
        {dog.once && <div className="wd-once-note">
          {dog.spent
            ? 'This one-shot dog has fired. Its spark is travelling to its owner; it will disappear shortly.'
            : dog.kind === 'fair_queue' ? 'One-shot dog — takes one project message, then disappears.'
            : dog.kind === 'stream' && dog.fire_mode !== 'silence'
              ? 'One-shot dog — the first matching output alert fires once, then it disappears. A stream exit diagnostic does not spend the one-shot.'
              : 'One-shot dog — it will fire once and then disappear.'}
        </div>}
        <div className="field-label">owner</div>
        {dog.owner_kind === 'project'
          ? <><div className="chip mono">project @{dog.owner}</div>
              <div className="dim wd-created-by">created by {dog.created_by === 'user' ? 'you' : '@' + (dog.created_by ?? 'unknown')}</div></>
          : <><div className="chip mono">{dog.owner}</div>
              {dog.created_by && <div className="dim wd-created-by">created by {dog.created_by === 'user' ? 'you' : '@' + dog.created_by}</div>}</>}
        {dog.reach_grant && <div className="dim wd-created-by">{dog.reach_grant.via === 'setter'
          ? <>reach to @{dog.reach_grant.project} from @{dog.reach_grant.from}</>
          : dog.reach_grant.via === 'audience'
            ? <>reach to @{dog.reach_grant.project} through an audience</>
            : <>reach to @{dog.reach_grant.project} through @{dog.reach_grant.from}'s audience</>}</div>}
        {dog.kind !== 'app_listener' && <div className="field-label">{description.targetLabel}</div>}
        {dog.kind === 'usage' && <div className="wd-usage-filters">
          <div>Accounts: {dog.accounts?.join(', ') || 'any visible account'}</div>
          <div>Windows: {dog.windows?.join(', ') || 'any window'}</div>
          <div>Events: {dog.usage_events?.join(', ') || 'all detectable usage edges'}</div>
          {dog.threshold_percent != null && <div>Threshold: {dog.threshold_percent}%</div>}
          {dog.fable_pip_offset != null && <div>Fable pip offset: {dog.fable_pip_offset > 0 ? '+' : ''}{dog.fable_pip_offset} {Math.abs(dog.fable_pip_offset) === 1 ? 'point' : 'points'}</div>}
        </div>}
        {dog.kind === 'app_listener' ? <AppDogFields dog={dog} /> : <div className={'chip mono grow wd-cmd' + (expTarget ? ' wd-expand' : '')}
          title={expTarget ? 'click to collapse' : 'click to see the full text'}
          onClick={() => setExpTarget((v) => !v)}>{dog.target}</div>}
        {(dog.fire_actions?.length ?? 0) > 0 && <>
          <div className="field-label">fire actions</div>
          <div className="wd-usage-filters">
            <div className="dim">Run as {dog.owner} when this watchdog fires, with the authority held then; the results ride its fire mail:</div>
            {dog.fire_actions!.map((a, i) => <div key={i} className="chip mono grow wd-cmd">{a.tool} {JSON.stringify(a.args ?? {})}</div>)}
          </div>
        </>}
        {dog.kind === 'listener_watch' && <>
          <div className="field-label">listener count</div>
          <div className="chip mono">{dog.count ?? '?'} armed listeners</div>
        </>}
        {dog.pattern && dog.kind !== 'process' && dog.kind !== 'fair_queue' && dog.kind !== 'slot' && <>
          <div className="field-label">{description.patternLabel}</div>
          <div className={'chip mono grow wd-cmd' + (expPattern ? ' wd-expand' : '')}
            title={expPattern ? 'click to collapse' : 'click to see the full text'}
            onClick={() => setExpPattern((v) => !v)}>{dog.pattern}</div>
        </>}
        {(dog.kind === 'mqtt' || dog.kind === 'websocket') && <>
          <label className="row">Connection messages
            <select aria-label="Connection messages" value={connectNotify}
              disabled={connectSaving || dog.spent || dog.state === 'spent'}
              onChange={e => { void changeConnectNotify(e.target.value as 'notice' | 'wake' | 'off') }}>
              <option value="notice">Notice (no wake)</option><option value="wake">Wake</option><option value="off">Off</option>
            </select>
          </label>
          <div className="dim">Connection, outage and recovery messages only; data messages are unchanged. These messages never spend a one-shot or run fire actions.</div>
        </>}
        {dog.kind === 'mqtt' && <>
          <div className="field-label">credentials</div>
          <div className="chip mono">{dog.credentials ?? 'none'}</div>
          {dog.payload_pattern && <><div className="field-label">payload filter</div>
            <div className="chip mono grow wd-cmd">/{dog.payload_pattern}/</div></>}
          <div className="field-label">connection</div>
          <div className={'dim wd-connection' + (dog.connection?.state === 'down' || dog.connection?.state === 'refused' ? ' wd-connection-bad' : '')}>
            {feedConnection(dog)}</div>
        </>}
        {dog.kind === 'websocket' && <>
          <div className="field-label">credentials</div>
          <div className="chip mono">{dog.credentials ?? 'none'}</div>
          {!!dog.hello?.length && <><div className="field-label">hello (sent after every connect)</div>
            <div className="wd-usage-filters">{dog.hello.map((m, i) => <div key={i} className="chip mono grow wd-cmd">{frameText(m)}</div>)}</div></>}
          {!!dog.protocols?.length && <><div className="field-label">subprotocols</div>
            <div className="chip mono">{dog.protocols.join(', ')}</div></>}
          {dog.heartbeat && <><div className="field-label">heartbeat</div>
            <div className="chip mono grow wd-cmd">every {dog.heartbeat.every_s}s: {frameText(dog.heartbeat.message)}</div></>}
          <div className="field-label">connection</div>
          <div className={'dim wd-connection' + (dog.connection?.state === 'down' || dog.connection?.state === 'refused' ? ' wd-connection-bad' : '')}>
            {feedConnection(dog)}</div>
        </>}
        {(dog.kind === 'mqtt' || dog.kind === 'websocket') && <div className="dim wd-send-description">
          {dog.sent ? `${dog.sent} message${dog.sent === 1 ? '' : 's'} sent${dog.last_sent_at ? `, the last ${fmtAge(dog.last_sent_at)} ago` : ''}` : 'nothing sent yet'} · {dog.kind === 'mqtt'
            ? 'its owner publishes with orgtree_watchdog action=send, topic and message, on its existing broker connection. At most 64 KB; QoS 0 by default (1/2 supported), retain false by default. Replies fire it when its filters match.'
            : 'its owner writes with orgtree_watchdog action=send'}
        </div>}
        {dog.health && <div className="ask-warn">{dog.health}</div>}
        {dog.kind === 'event' && dog.last_output && <><div className="field-label">last event</div><div className="chip mono grow wd-cmd">{dog.last_output}</div></>}
        {(dog.kind === 'mqtt' || dog.kind === 'websocket') && dog.last_output && <><div className="field-label">last message</div><div className="chip mono grow wd-cmd">{dog.last_output}</div></>}
        <div className="field-label">fire mode</div>
        <div className="dim">{description.fireMode}</div>
        {dog.kind === 'command' && <div className="dim">A command is stopped after 60s; that timeout also counts as a matching event. A nonzero exit alone does not.</div>}
        {dog.kind === 'stream' && dog.fire_mode === 'silence' && <div className="dim">If the stream exits, its silence timer continues; Resume restarts the command.</div>}
        {dog.kind === 'stream' && dog.fire_mode !== 'silence' && <div className="dim">If the command exits, it sends an exit diagnostic and stops listening. Resume restarts the command.</div>}
        <div className="dim wd-cadence">
          {description.cadence}
          {description.polling ? <> · <WatchdogCountdown dog={dog} /></> : null}
        </div>
        <div className="dim">
          {dog.fired} {dog.kind === 'fair_queue' ? 'message' : 'event'}{dog.fired === 1 ? '' : 's'} {dog.kind === 'fair_queue' ? 'delivered' : 'sent'}
          {dog.last_fired ? ` · last ${fmtAge(dog.last_fired)} ago` : ''}
          {' · free (a pet, not a seat)'}
        </div>
        {dog.exit && (
          <div className="ask-warn">stream exited
            {dog.exit.code != null ? ` (code ${dog.exit.code})` : ''} — resume
            re-spawns it</div>
        )}
        <div className="field-label">events sent
          ({(dog.events ?? []).length} kept)</div>
        <div className="wd-events">
          {(dog.events ?? []).length === 0 &&
            <div className="dim">{dog.spent ? 'the one-shot dog has departed' : 'none yet — it is watching'}</div>}
          {[...(dog.events ?? [])].reverse().map((e, i) => (
            <div key={i} className="wd-event">
              <span className="dim" title={ageTitle(e.at)}>{fmtAge(e.at)} ago</span> {e.gist}
            </div>
          ))}
        </div>
        <div className="row">
          {actions.filter(a => !a.danger).map(a => <button key={a.label} className={dog.state !== 'armed' ? 'primary' : undefined} onClick={a.onSelect}>{a.label.toLowerCase()}</button>)}
          <span style={{ flex: 1 }} />
          {actions.filter(a => a.danger).map(a => <button key={a.label} className="danger" onClick={a.onSelect}>{a.label.toLowerCase()}</button>)}
        </div>
    </PinFrame>
  )
}

// The org's agent-hire defaults — WAS the standalone `UserConfig` modal
// behind the ⚙ on the overseer eye. User 2026-09-11: "remove agent hire
// defaults icon and put it as a new tab in Org settings." So this is no
// longer a modal at all: it is the body of org settings' `Hire defaults`
// tab, and the panel's ONE save button carries its edits (App.tsx).
//
// WHAT IT GRANTS: hires that don't state tools of their own. Top-level
// agents get exactly this; deeper hires get the ∩ with the superior's
// capability (clamped server-side at hire time). "*" = every registered MCP
// server, present and future.
//
// ⚠ THE STATE LIVES IN THE CALLER, not here. SettingsPanel keeps ONE edit
// buffer for every tab (its P3 note explains why: seventeen private
// useState copies of server values is how a panel shows yesterday's answer),
// and its save reads that buffer. Every key this tab writes is prefixed
// `hire.` so the save row can tell — structurally, rather than by keeping a
// list in step — whether anything here was touched. See `hireEdited`.
interface HireDefaultsTabProps {
  tree: TreePayload
  slug: string
  toast: ToastFn
  /** closes the whole settings panel — `dissolve all agents` dismissed the
   *  old modal on success and still dismisses what it now sits in */
  close: () => void
  /** the live values and setters from SettingsPanel's edit buffer */
  tools: ToolGrant
  setTools: (v: ToolGrant) => void
  vis: string
  setVis: (v: string) => void
  pm: string
  setPm: (v: string) => void
  dirs: DirGrant[]
  setDirs: (v: DirGrant[]) => void
  servers?: string[]
  account?: string
  setAccount?: (v: string) => void
  accounts?: AccountChoiceRow[]
  fastDefaults?: Record<string,boolean>
  setFastDefaults?: (v: Record<string,boolean>) => void
}

/** the org's folder holdings as the server reports them, workspace excluded
 *  — it is permanent RW and is re-added server-side on every save (api.py
 *  `_org_settings_locked`: `org.d["dirs"] = ws_dir + new`). Exported so the
 *  panel that owns the edit buffer derives the same list this tab renders,
 *  rather than keeping a second copy of the rule. */
export const orgDirHoldings = (tree: TreePayload): DirGrant[] =>
  (tree.dirs ?? []).filter((d) => d.path !== tree.workspace)
    .map((d) => ({ ...d }))

/** ...and the same for the tool grant, defaults included. */
export const orgDefaultTools = (tree: TreePayload): ToolGrant => ({
  bash: true, web: true, edit: true, subagents: true,
  ...(tree.default_tools ?? {}),
  mcp: [...(tree.default_tools?.mcp ?? ['*'])],
})

export function McpCurrentServers({ servers, details = [] }: {
  servers: string[]
  details?: McpServerInfo[]
}) {
  return (
    <div className="hire-mcp-current">
      <span className="hire-mcp-current-label">
        {servers.length === 0
          ? 'currently registered: none'
          : 'currently registered:'}
      </span>
      {servers.length > 0 && (
        <div className="hire-mcp-tags" role="list" aria-label="Currently registered MCP servers">
          {servers.map((s) => (
            <span key={s} className="chip mono" role="listitem">
              <McpServerLabel name={s} details={details} />
            </span>
          ))}
        </div>
      )}
    </div>
  )
}

export function HireDefaultsTab({ tree, slug, toast, close,
  tools, setTools, vis, setVis, pm, setPm, dirs, setDirs,
  servers: propServers, account, setAccount, accounts: propAccounts, fastDefaults, setFastDefaults }: HireDefaultsTabProps) {
  // its default-model choice: re-read agy's model list on opening
  useAgyModelsRefresh()
  const [asking, setAsking] = useState(false)   // dissolve-all confirmation
  const [servers, setServers] = useState<string[]>(propServers ?? [])
  const [mcpDetails, setMcpDetails] = useState<McpServerInfo[]>([])
  const [newPath, setNewPath] = useState('')
  const [acctRows, setAcctRows] = useState<AccountChoiceRow[]>(propAccounts ?? [])
  // who `default` IS, straight off the same payload as the rows — the host
  // login usually has no registry row to carry its address (D-2026-09-12).
  const [hostIdentity, setHostIdentity] = useState<HostIdentity>({})
  const [browseProvider, setBrowseProvider] = useState('claude')
  const selectedProvider = accountProvider(account ?? '', acctRows) ?? browseProvider
  useEffect(() => {
    if (propAccounts !== undefined) {
      setAcctRows(propAccounts)
    }
  }, [propAccounts])
  // the org's own account list (Org settings › Accounts): an account it does
  // not use is not offered for new agents, and a saved one reads as such
  const [orgAllowed, setOrgAllowed] = useState<string[] | null>(null)
  useEffect(() => {
    let live = true
    getOrgAccounts(slug)
      .then((r) => { if (live) setOrgAllowed(r.accounts.filter((l) => l.allowed).map((l) => l.id)) })
      .catch(() => { if (live) setOrgAllowed(null) })
    return () => { live = false }
  }, [slug])
  useEffect(() => {
    let active = true
    const fetchServers = () => {
      getMcpServers().then((r) => {
        if (!active) return
        setServers(r.servers ?? [])
        setMcpDetails(r.details ?? [])
      }).catch(() => {})
    }
    if (propServers === undefined) {
      fetchServers()
    }
    window.addEventListener('focus', fetchServers)
    return () => {
      active = false
      window.removeEventListener('focus', fetchServers)
    }
  }, [propServers])
  useEffect(() => {
    let active = true
    const fetchAccounts = () => {
      req<AccountChoicePayload>(`/api/accounts?org=${slug}`)
        .then((r) => {
          if (!active) return
          setAcctRows(Array.isArray(r?.accounts) ? r.accounts : [])
          setHostIdentity(r?.host_identity ?? {})
        })
        .catch(() => {
          if (!active) return
          setAcctRows([])
          setHostIdentity({})
        })
    }
    if (propAccounts === undefined) {
      fetchAccounts()
    }
    window.addEventListener('focus', fetchAccounts)
    return () => {
      active = false
      window.removeEventListener('focus', fetchAccounts)
    }
  }, [slug, propAccounts])
  const allMcp = tools.mcp.includes('*')
  return (
    <>
      {/* the ⚙ panel's own danger row. It is not a hire default, but that
          panel was the only place it has ever been reachable from — dropping
          it with the modal would delete the capability, not move it. */}
      <SetGroup title="Agent actions">
        <SetBlock hint="Retire all agents in this organization. Context is kept; rehire restores any of them.">
          <div className="row">
            <button className="danger" onClick={() => setAsking(true)}>
              Dissolve all agents</button>
          </div>
        </SetBlock>
      </SetGroup>

      {/* Scope starts with folder access; tool sections follow its other fields. */}
      <SetGroup title="Org folders"
        subtitle="Folders this org's agents can use. New hires get all of them by default.">
        <SetBlock hint={`${FOLDERS_HINT} Additions apply to future hires; removing a folder revokes it everywhere, and changing RW to RO updates existing grants.`}>
          <div className="dirlist">
            {tree.workspace && (
              <div className="dirrow">
                <span className="chip mono grow">{tree.workspace}</span>
                <span className="modebtn rw"
                  title="The org workspace — permanent, always read/write">RW</span>
              </div>
            )}
            {dirs.map((d, i) => (
              <div className="dirrow" key={d.path}>
                <span className="chip mono grow" data-streamer-field="path">{d.path}</span>
                <button type="button" className={'modebtn ' + d.mode}
                  title="Toggle read/write vs read-only"
                  onClick={() => setDirs(dirs.map((x, j) =>
                    j === i ? { ...x, mode: x.mode === 'rw' ? 'ro' : 'rw' } : x))}>
                  {d.mode === 'rw' ? 'RW' : 'RO'}
                </button>
                <button type="button" className="iconbtn"
                  title="Remove from the org (revokes everywhere)"
                  onClick={() => setDirs(dirs.filter((_, j) => j !== i))}><CloseIcon fontSize="inherit" /></button>
              </div>
            ))}
            <div className="dirrow">
              <input data-streamer-field="path" placeholder="Add a folder path"
                aria-label="Add a folder path"
                value={newPath} onChange={(e) => setNewPath(e.target.value)} />
              <button type="button" className="iconbtn" title="Browse for a folder"
                onClick={() => pickFolder(newPath).then((r) => {
                  if (r.path) setDirs([...dirs, { path: r.path, mode: 'rw' }])
                }).catch(() => {})}><FolderIcon fontSize="inherit" /></button>
              <button type="button" className="addrow" onClick={() => {
                if (newPath.trim()) {
                  setDirs([...dirs, { path: newPath.trim(), mode: 'rw' }])
                  setNewPath('')
                }
              }}>Add</button>
            </div>
          </div>
        </SetBlock>
      </SetGroup>

      <SetGroup title="Scope"
        note="Defaults for future hires; existing agents keep their settings">
        {setFastDefaults && <FastHireDefaults tiers={Object.keys(tree.tiers ?? {})}
          values={fastDefaults ?? {}} onChange={setFastDefaults} />}
        <SetRow label="Visible agents" hint={VISIBLE_AGENTS_HINT}>
          <select value={vis} aria-label="Visible agents"
            onChange={(e) => setVis(e.target.value)}>
            {VIS_OPTIONS.map(([v, label]) => <option key={v} value={v}>{label}</option>)}
          </select>
        </SetRow>
        {/* D-101: the born-with mode, editable post-creation. It rides
            /settings, not the defaults endpoint. It is a DEFAULT: existing
            agents keep the mode they were hired with and change one at a
            time in their own ⚙. */}
        <SetRow label="File and command access" hint={FILE_ACCESS_HINT}>
          <select value={pm} aria-label="File and command access"
            onChange={(e) => setPm(e.target.value)}>
            {PERMISSION_OPTIONS.map(([value, label]) => <option key={value} value={value}>{label}</option>)}
          </select>
        </SetRow>
        <SetRow label="Provider"
          hint="Choose the provider for the default account used by future hires.">
          <select aria-label="Provider for default account" value={selectedProvider}
            onChange={(e) => {
              setBrowseProvider(e.target.value)
              setAccount?.(primaryAccount(e.target.value))
            }}>
            {['claude', 'openai', 'google', 'muse'].map((provider) => (
              <option key={provider} value={provider}>{registryProviderName(provider)}</option>
            ))}
          </select>
        </SetRow>
        <SetRow label="Account"
          hint={account
            ? 'Choose the account future hires use unless a hire picks another.'
            : "Uses each hire's default account; existing agents keep theirs."}>
          <AccountSelect rows={acctRows} provider={selectedProvider} value={account ?? ''}
            host={hostIdentity} eligible={orgAllowed} ineligibleNote="not used by this org"
            label="Default provider account for new hires" onChange={(value) => setAccount?.(value)} />
          {account && <button type="button" onClick={() => setAccount?.('')}>Use machine default</button>}
        </SetRow>
        <SetBlock label="Native tools" hint={NATIVE_TOOLS_HINT}>
          {TOOL_LABELS.map(([k, label, hint]) => (
            <SetToggle key={k} label={label} hint={hint} checked={!!tools[k]}
              onChange={next => setTools({ ...tools, [k]: next })} />
          ))}
        </SetBlock>
        <SetBlock label="Orgtree tools" hint={ORGTREE_TOOLS_HINT}>
          <OrgtreeGroupToggles value={tools.orgtree} onChange={orgtree => setTools({ ...tools, orgtree })} />
        </SetBlock>
        <SetBlock label="MCP servers" hint={MCP_SERVERS_HINT}>
          <McpRefresh onRead={(names, details) => { setServers(names); setMcpDetails(details) }} />
          <SetToggle label="All registered MCP servers"
            labelContent="All registered servers (current and future)" checked={allMcp}
            onChange={next => setTools({ ...tools, mcp: next ? ['*'] : [...servers] })} />
          {allMcp && (
            <McpCurrentServers servers={servers} details={mcpDetails} />
          )}
          {!allMcp && <McpChecklist servers={servers} details={mcpDetails}
            checked={(s) => tools.mcp.includes(s)}
            onToggle={(s, on) => setTools({
              ...tools,
              mcp: on ? [...tools.mcp, s] : tools.mcp.filter((x) => x !== s),
            })} />}
        </SetBlock>
      </SetGroup>

      {/* portaled out: a confirmation nested in a pinned panel is trapped in
          that panel's stacking context — see ModalOverPins */}
      {asking && (
        <ModalOverPins><ConfirmModal title="Dissolve all agents?"
          body="Every agent in the entire org is retired at once. Context is kept; rehire brings any of them back."
          confirmLabel="Dissolve all"
          onConfirm={() => dissolveAll(slug)
            .then((r) => { toast([`dissolved ${r.nodes} node(s), freed ${fmtCredits(r.freed)} credits`]); close() })
            .catch((e: Error) => toast([`error: ${e.message}`]))}
          close={() => setAsking(false)} /></ModalOverPins>
      )}
    </>
  )
}
// Pre-hire permissions (user spec): the same scope surface as the per-agent
// ⚙ panel — folders with RW/RO, tool switches, MCP grants, org visibility —
// but staged locally and applied WITH the hire, so nothing needs adjusting
// after the agent exists. Prefilled from what the hire would inherit anyway.
export type DraftSettingsTab = 'charter' | 'model' | 'scope' | 'tools'
interface DraftScopeModalProps {
  tab?: DraftSettingsTab
  onTab?: (tab: DraftSettingsTab) => void
  draft: DraftState
  map: Map<string, CanvasNode>
  tree: TreePayload
  scope: DraftScope | null
  onSave: (scope: DraftScope) => void
  close: () => void
  accounts?: AccountChoiceRow[]
  name?: string
  onName?: (value: string) => void
  charter?: string
  onCharter?: (value: string) => void
  grant?: number
  onGrant?: (value: number) => void
  maxGrant?: number
  seat?: number
  hires?: HireProviders
  onTierChange?: (tier: string) => void
}

export function DraftScopeModal({ draft, map, tree, scope, onSave, close, accounts: propAccounts,
  name, onName, charter = '', onCharter, grant = 0, onGrant, maxGrant = grant, seat = 0,
  hires = {}, onTierChange, tab: chosenTab, onTab }: DraftScopeModalProps) {
  const parent = agentSuperior(draft, map)
  const superior = draft.above?.anchor
  const scopeSource = superior ? map.get(superior) : parent
  const inherited = (): DraftScope => ({
    add_dirs: (scopeSource ? scopeSource.scope?.add_dirs : tree.dirs) ?? [],
    tools: { ...(scopeSource?.scope?.tools
      ?? tree.default_tools
      ?? { bash: true, web: true, edit: true, subagents: true, mcp: ['*'] }),
      orgtree_disabled: superior ? scopeSource?.scope?.tools.orgtree_disabled === true : false },
    org_visibility: scopeSource?.scope?.org_visibility
      ?? tree.default_visibility ?? 'full',
  })
  const base = useRef(scope ?? inherited()).current
  // a draft stores nothing of its own yet: only what it started from
  const inheritedTools = useRef(inherited().tools).current
  // ⚠ These four ARE useState-from-a-prop and are deliberately left that way.
  // This modal stages permissions for an agent that DOES NOT EXIST YET: `base`
  // is a one-time proposal (what the hire would inherit), not a live server
  // value with an authoritative copy elsewhere. Re-deriving it mid-edit would
  // overwrite the user's staged choices from a default they were changing.
  // A snapshot is the correct shape here; the P3 sweep skipped it on purpose.
  const [dirs, setDirs] = useState<DirGrant[]>(base.add_dirs.map((d) => ({ ...d })))
  const [tools, setTools] = useState<Partial<ToolGrant> & { mcp: string[] }>(
    { ...base.tools, mcp: [...(base.tools.mcp ?? [])] })
  const [raise, setRaise] = useState<ToolKey[]>(base.raise ?? [])
  const [vis, setVis] = useState(base.org_visibility)
  const [effort, setEffort] = useState(base.effort ?? '')
  const [modelVersion, setModelVersion] = useState(base.model_version ?? '')
  const [teamCharter, setTeamCharter] = useState(base.team_charter ?? '')
  const [peerMail, setPeerMail] = useState(base.peer_mail ?? true)
  const [pm, setPm] = useState(base.permission_mode ?? scopeSource?.scope?.permission_mode ?? tree.permission_mode ?? 'acceptEdits')
  const [sess, setSess] = useState(Array.isArray(base.session) ? base.session.join(',') : base.session ?? 'signed-in')
  const [accountFallback, setAccountFallback] = useState(base.account_fallback === undefined ? '' : base.account_fallback ? 'on' : 'off')
  const [fastOverride, setFastOverride] = useState(base.fast_mode)
  const [accMode, setAccMode] = useState(base.auto_cheap_compact?.enabled === undefined ? '' : base.auto_cheap_compact.enabled ? 'on' : 'off')
  // the Harness row's choice holds only for the model it was chosen for
  const [harness, setHarness] = useState(base.harness_tier === draft.tier ? base.harness ?? '' : '')
  const [accOcc, setAccOcc] = useState<number | string>(Math.round((base.auto_cheap_compact?.occ ?? tree.auto_cheap_compact?.occ ?? .25) * 100))
  const [newPath, setNewPath] = useState('')
  const [servers, setServers] = useState<string[]>([])
  const [mcpDetails, setMcpDetails] = useState<McpServerInfo[]>([])
  const [acctRows, setAcctRows] = useState<AccountChoiceRow[]>(propAccounts ?? [])
  const [hostIdentity, setHostIdentity] = useState<HostIdentity>({})
  useEffect(() => {
    if (propAccounts !== undefined) {
      setAcctRows(propAccounts)
    }
  }, [propAccounts])
  useEffect(() => {
    let active = true
    const slug = tree.slug
    const fetchAccounts = () => {
      req<AccountChoicePayload>(`/api/accounts?org=${slug}`)
        .then((r) => {
          if (!active) return
          setAcctRows(Array.isArray(r?.accounts) ? r.accounts : [])
          setHostIdentity(r?.host_identity ?? {})
        })
        .catch(() => {
          if (!active) return
          setAcctRows([])
          setHostIdentity({})
        })
    }
    if (propAccounts === undefined) {
      fetchAccounts()
    }
    window.addEventListener('focus', fetchAccounts)
    return () => {
      active = false
      window.removeEventListener('focus', fetchAccounts)
    }
  }, [tree.slug, propAccounts])

  const targetProvider = providerOf(draft.tier)
  const primaryValue = primaryAccount(targetProvider)
  const orgAccount = tree.default_account === 'primary' ? primaryValue : tree.default_account
  const defaultAccountMatches = Boolean(
    orgAccount && (orgAccount === primaryValue ||
      acctRows.some((r) => r.id === orgAccount && r.provider === targetProvider))
  )
  // a model the login a no-account hire lands on cannot run starts on an
  // account that can, shown in the Account row and changeable there
  // (`hireAccount`; user ruling 2026-11-14, "Pre-select an account")
  const museAuto = hireAccount(tree.slug, draft.tier, tree.default_account)
  // only a metered key can run the model: nothing is chosen for the user
  const mustChoose = hireNeedsChoice(tree.slug, draft.tier, tree.default_account)
  const [acct, setAcct] = useState<string>(
    base.account !== undefined
      ? base.account
      : mustChoose ? '' : (museAuto ?? (defaultAccountMatches ? (orgAccount ?? '') : ''))
  )
  const [acctTouched, setAcctTouched] = useState(base.account !== undefined)
  const selectedProvider = accountProvider(acct, acctRows)
  const selectedAccount = selectedProvider && selectedProvider !== targetProvider
    ? primaryValue : accountValue(acct, acctRows, targetProvider)
  const previousProvider = useRef(targetProvider)
  useEffect(() => {
    if (previousProvider.current !== targetProvider) {
      previousProvider.current = targetProvider
      setAcct(defaultAccountMatches ? (orgAccount ?? '') : acct ? primaryValue : '')
    }
  }, [targetProvider, defaultAccountMatches, orgAccount, primaryValue, acct])

  useEffect(() => {
    if (!acctTouched && base.account === undefined) {
      setAcct(mustChoose ? '' : museAuto ?? (defaultAccountMatches ? (orgAccount ?? '') : ''))
    }
  }, [acctTouched, base.account, defaultAccountMatches, orgAccount, museAuto, mustChoose])
  // a Muse seat's levels and model are the login it lands on (its own catalog)
  const museTier = MUSE_TIERS.includes(draft.tier)
  const museWhy = museTier ? museUnofferedWhy(draft.tier, modelVersion || null, selectedAccount || null) : null
  const harnessRow = useHireHarness(tree.slug, draft.tier, selectedAccount)
  const hireHarness = harness || harnessRow?.follow?.id || null

  useEffect(() => {
    getMcpServers().then((r) => {
      setServers(r.servers ?? [])
      setMcpDetails(r.details ?? [])
    }).catch(() => {})
  }, [])
  const hostOs = useHostOs()
  const showDesktopSession = hostOs === 'windows' || hostOs === null
  const sessionHint = hostOs === 'windows' ? SESSION_HINT : SESSION_HINT_UNKNOWN_HOST
  const tabId = useId()
  const [localTab, setLocalTab] = useState<DraftSettingsTab>('charter')
  const tab = chosenTab ?? localTab
  const setTab = onTab ?? setLocalTab
  const versions = MODEL_VERSIONS[draft.tier] ?? []
  const supportsFastMode = useFastMode(draft.tier, modelVersion)
  useHireTierLimitWarnings()
  const tierRow = peekStaffingOptions(tree.slug)?.tiers.find(t => t.tier === draft.tier)
  const draftEligible = tierRow
    ? [...(tierRow.default_ok ? [primaryValue] : []), ...tierRow.accounts.map(a => a.value)]
    : undefined
  const draftLimitNotes: Record<string, string> = {}
  if (tierRow?.native_limit_warning) draftLimitNotes[primaryValue] = formatLimitWarning(tierRow.native_limit_warning)
  for (const a of tierRow?.accounts ?? []) {
    if (a.limit_warning) draftLimitNotes[a.value] = formatLimitWarning(a.limit_warning)
  }
  const selectedLimitWarning = draftAccountLimitWarning(tree.slug, draft.tier, tree.default_account, selectedAccount)
  const choices = hireTierChoices(hires)
  const saveDraft = useRef(onSave)
  saveDraft.current = onSave
  const proposal = useMemo((): DraftScope => ({
    ...base, add_dirs: dirs, tools, raise, org_visibility: vis, effort,
    model_version: modelVersion, team_charter: teamCharter, peer_mail: peerMail,
    permission_mode: pm, session: sess.includes(',') ? sess.split(',') : sess,
    account_fallback: accountFallback === '' ? undefined : accountFallback === 'on',
    fast_mode: supportsFastMode ? fastOverride : undefined,
    auto_cheap_compact: accMode === '' ? {} : { enabled: accMode === 'on', occ: Math.max(5, Math.min(95, +accOcc || 25)) / 100 },
    ...(acctTouched || selectedAccount ? { account: selectedAccount } : {}),
    harness: harness || undefined, harness_tier: harness ? draft.tier : undefined,
  }), [base, dirs, tools, raise, vis, effort, modelVersion, teamCharter, peerMail, pm, sess,
    accountFallback, supportsFastMode, fastOverride, accMode, accOcc, acctTouched, selectedAccount, harness, draft.tier])
  useEffect(() => { saveDraft.current(proposal) }, [proposal])
  const parentTools = parent ? parent.scope?.tools : null   // null = the user: everything
  const switches: ToolSwitches<typeof tools> = { tools, setTools, stored: inheritedTools, parent: parentTools, raise, setRaise, servers }
  // the superiors the hire raises: to the folders it names and the tools turned on here
  const cascade = superior ? [] : raisedSuperiors(map, parent, { dirs, tools: raiseTools(raise, tools) })
  return <ModalOverPins><PinFrame kind="draft-scope" title="Draft settings" panel="settings cfg draft-scope" close={close} pinnable={false} closeInModal>
    <h3><SettingsIcon fontSize="inherit" /> Draft settings</h3>
    <p className="set-hint">Changes are saved to this draft immediately and applied with the hire.</p>
    {onName && <SetRow label="Name"><input aria-label="Agent name" value={name ?? ''} onChange={e => onName(e.target.value)} /></SetRow>}
    <SettingsTabs tabs={NODE_CONFIG_TABS} tab={tab} setTab={setTab} idBase={tabId} label="Draft settings" />
    <SettingsTabPanel id="charter" idBase={tabId} active={tab === 'charter'}>
      <AgentCharterFields charter={charter} setCharter={onCharter} teamCharter={teamCharter}
        setTeamCharter={setTeamCharter} peerMail={peerMail} setPeerMail={setPeerMail} />
    </SettingsTabPanel>
    <SettingsTabPanel id="model" idBase={tabId} active={tab === 'model'}>
      <SetRow label="Model" hint="Choose its model; switching providers starts a new conversation."><select aria-label="Model tier"
        value={draft.tier} disabled={!onTierChange} onChange={e => onTierChange?.(e.target.value)}>
        {!choices.some(c => c.tier === draft.tier) && <option value={draft.tier}>{tierLabel(draft.tier)}</option>}
        {choices.map(c => <option key={c.tier} value={c.tier} disabled={c.offer !== 'offer' && c.tier !== draft.tier}
          title={modelChoiceTitle(c.tier, c.offer === 'offer' ? c.warning : c.reason)}>{modelChoiceLabel(c.tier, tree.tiers?.[c.tier], c.offer === 'offer' ? null : c.reason)}</option>)}
      </select></SetRow>
      {versions.length > 1 && <SetRow label="Model version" hint="Choose a specific version or use the latest."><select aria-label="Model version" value={modelVersion}
        onChange={e => setModelVersion(e.target.value)}><option value="">{`latest (${versions[0]})`}</option>
        {versions.map(v => <option key={v} value={v}>{`${tierLabel(draft.tier)} ${v}`}</option>)}
      </select></SetRow>}
      {harnessRow?.lane && <AgentHarnessRow row={harnessRow} value={harness} onChange={setHarness} draft />}
      <SetRow label="Thinking effort" hint="Choose how much effort the model spends reasoning."><EffortBar value={effort}
        level={tree.default_effort || tree.effort_default || 'high'} levels={museTier ? museEffortLevels(draft.tier, modelVersion || null, selectedAccount || null) : seatEffortLevels(tree.slug, draft.tier, versions.includes(modelVersion) ? modelVersion : null, hireHarness)}
        own={ownEffort(tree.slug, draft.tier, hireHarness)} inheritLabel="Organization default" title={EFFORT_CHANGE_HELP} onSet={setEffort} /></SetRow>
      {supportsFastMode && <SetToggle label="Fast mode" checked={fastOverride ?? tree.default_fast_mode?.[draft.tier] ?? false}
        hint={FAST_MODE_HELP} onChange={setFastOverride} />}
      <SetRow label="Account" hint="Choose the account this agent uses."><AccountSelect rows={acctRows} provider={targetProvider} value={selectedAccount} host={hostIdentity}
        eligible={draftEligible}
        limitNotes={draftLimitNotes}
        mustChoose={mustChoose}
        onChange={value => { setAcct(value); setAcctTouched(true) }} /></SetRow>
      {selectedLimitWarning && <div className="hire-limit-warn" role="note">⚠ {selectedLimitWarning}</div>}
      {selectedAccount && !mustChoose && <button type="button" onClick={() => { setAcct(''); setAcctTouched(true) }}>Use machine default</button>}
      {museWhy && <p className="set-hint muse-unoffered" role="note">{museWhy}; choose a Muse login that offers it.</p>}
      <AccountFallbackField provider={targetProvider} value={accountFallback} defaultOn={tree.account_fallback_default}
        onChange={setAccountFallback} />
      <FreshConversationFields mode={accMode} setMode={setAccMode} occ={accOcc} setOcc={setAccOcc} />
    </SettingsTabPanel>
    <SettingsTabPanel id="scope" idBase={tabId} active={tab === 'scope'}>
      {onGrant && <CreditGrantControl value={grant} seat={seat} limits={{ min: 0, max: maxGrant }} onCommit={onGrant} />}
      {superior ? <div className="draft-scope-inherited" role="note">
        <div className="field-label">Inherited permissions</div>
        <p className="set-hint">Folders, tools, visible agents and file access are inherited from <span className="mono">{superior}</span> when hired. These permissions cannot be changed here.</p>
      </div> : <>
      <SetRow label="Visible agents" hint={VISIBLE_AGENTS_HINT}><select aria-label="Visible agents" value={vis} onChange={e => setVis(e.target.value)}>
        {VIS_OPTIONS.map(([v, label]) => <option key={v} value={v}>{label}</option>)}
      </select></SetRow>
      <SetRow label="File and command access" hint={FILE_ACCESS_HINT}><select aria-label="File and command access" value={pm} onChange={e => setPm(e.target.value)}>
        {PERMISSION_OPTIONS.map(([value, label]) => <option key={value} value={value}>{label}</option>)}
      </select></SetRow>
        <SetBlock label="Folders" hint={FOLDERS_HINT}>
        <div className="dirlist">
          {dirs.map((d, i) => (
            <div className="dirrow" key={d.path}>
              <span className="chip mono grow" data-streamer-field="path">{d.path}</span>
              <button type="button" className={'modebtn ' + d.mode}
                title="Toggle read/write vs read-only"
                onClick={() => setDirs(dirs.map((x, j) =>
                  j === i ? { ...x, mode: x.mode === 'rw' ? 'ro' : 'rw' } : x))}>
                {d.mode === 'rw' ? 'RW' : 'RO'}
              </button>
              <button type="button" className="iconbtn"
                onClick={() => setDirs(dirs.filter((_, j) => j !== i))}>
                <CloseIcon fontSize="inherit" /></button>
            </div>
          ))}
          <div className="dirrow">
            <input data-streamer-field="path" placeholder="Add a folder path"
              value={newPath} onChange={(e) => setNewPath(e.target.value)} />
            <button type="button" className="iconbtn" title="Browse for a folder"
              onClick={() => pickFolder(newPath).then((r) => {
                if (r.path) setDirs([...dirs, { path: r.path, mode: 'rw' }])
              }).catch(() => {})}><FolderIcon fontSize="inherit" /></button>
            <button type="button" className="addrow" onClick={() => {
              if (newPath.trim()) {
                setDirs([...dirs, { path: newPath.trim(), mode: 'rw' }])
                setNewPath('')
              }
            }}>Add</button>
          </div>
        </div>
        </SetBlock>

      </>}
      {showDesktopSession && <SetRow label="Desktop session" hint={sessionHint}><select aria-label="Desktop session" value={sess} onChange={e => setSess(e.target.value)}>
        {sessionOptions(sess).map(([value, label]) => <option key={value} value={value}>{label}</option>)}
      </select></SetRow>}
    </SettingsTabPanel>
    <SettingsTabPanel id="tools" idBase={tabId} active={tab === 'tools'}>
      {superior ? <p className="set-hint">Tools are inherited from <span className="mono">{superior}</span> when hired.</p> : <>
      <AgentNativeTools switches={switches} harness={targetProvider} />
        <SetGroup title="MCP servers">
        <McpRefresh onRead={(names, details) => { setServers(names); setMcpDetails(details) }} />
        <p className="set-hint">{MCP_SERVERS_HINT}</p>
        {(() => { const all = toolSwitch(switches, 'mcp:*'); return <>
          <SetToggle label="All registered MCP servers" labelContent="All registered servers (current and future)" checked={all.checked}
            hint={all.missing ? NOT_HELD_TOOL : undefined} onChange={all.onChange} />
          {!all.checked && <McpSwitches switches={switches} servers={servers} details={mcpDetails} />}
        </> })()}
        </SetGroup>
      </>}
    </SettingsTabPanel>
    {(tab === 'scope' || tab === 'tools') && <CascadeWarning cascade={cascade} target={name?.trim() || 'the new agent'} />}
  </PinFrame></ModalOverPins>
}
// ------------------------------------------------------------ node ⚙ config
// MCP server checklist shared by the org / per-agent / pre-hire scope panels.
interface McpChecklistProps {
  servers: string[]
  details?: McpServerInfo[]
  checked: (s: string) => boolean
  onToggle: (s: string, on: boolean) => void
}

function McpChecklist({ servers, details = [], checked, onToggle }: McpChecklistProps) {
  return (
    <>
      {servers.length === 0 && (
        <div className="hint dim">No MCP servers registered.</div>
      )}
      {servers.map((s) => (
        <SetToggle key={s} label={s} labelContent={<McpServerLabel name={s} details={details} />}
          checked={checked(s)} onChange={next => onToggle(s, next)} />
      ))}
    </>
  )
}

const MCP_SOURCE_LABELS: Record<string, string> = {
  'claude-code': 'Claude Code', 'codex-cli': 'Codex', antigravity: 'Antigravity', muse: 'Muse', opencode: 'OpenCode',
  'claude-plugin': 'Claude plugin',
}
function McpServerLabel({ name, details }: { name: string; details: McpServerInfo[] }) {
  const info = details.find(d => d.name === name)
  return <span><span className="mono">{name}</span>{info && <span className="dim"> / {info.sources.map(s => MCP_SOURCE_LABELS[s] ?? s).join(', ')} / {info.transport}</span>}</span>
}
function McpRefresh({ onRead }: { onRead: (names: string[], details: McpServerInfo[]) => void }) {
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string[]>([])
  const [skills, setSkills] = useState<number | null>(null)
  return <div className="set-hint">
    <button type="button" disabled={busy} aria-label="Refresh MCP servers, skills and instructions" title="Skills include the built-in Orgtree skill library, also called the glossary or Orgtree Encyclopaedia (encyclopedia)." onClick={async () => {
      setBusy(true); setError([])
      const results = await Promise.allSettled([refreshMcpServers(), refreshSkills(), refreshGlobalInstructions()])
      const [mcp, discoveredSkills] = results
      if (mcp.status === 'fulfilled') onRead(mcp.value.servers ?? [], mcp.value.details ?? [])
      if (discoveredSkills.status === 'fulfilled') setSkills(discoveredSkills.value.skills?.length ?? 0)
      setError(results.flatMap((r, i) => r.status === 'rejected' ? [['MCP servers', 'skills', 'instructions'][i]!] : []))
      setBusy(false)
    }}>{busy ? 'Refreshing...' : 'Refresh'}</button>{' '}
    Rediscover MCP servers, skills and instructions. Running agents keep their current setup until their next turn.
    {skills !== null && <span role="status"> {skills} shared skills found.</span>}
    {error.length > 0 && <span role="alert"> Could not refresh {error.join(', ')}.{error.length < 3 && ' Other sources were refreshed.'}</span>}
  </div>
}


const FOLDERS_HINT = 'Choose which folders the agent can read or change.'
const VISIBLE_AGENTS_HINT = 'Choose how much of the organization this agent can see.'
const FILE_ACCESS_HINT = 'Unrestricted access removes approval prompts, including for shared skill files.'
const ORGTREE_TOOLS_HINT = 'Tools provided by Orgtree to manage work, agents and communication.'
const MCP_SERVERS_HINT = 'Choose which registered MCP servers the agent can use.'
const SESSION_HINT = "Where this agent's CLI runs while the user is signed in to Windows. Session 0 has no desktop: no apps, no screenshots. It applies from the agent's next turn."
const SESSION_HINT_UNKNOWN_HOST = 'Windows engines only. ' + SESSION_HINT
/** an ordered list set through orgtree_session, shown as it is */
const sessionOptions = (current: string): [string, string][] => {
  if (SESSION_OPTIONS.some(([v]) => v === current)) return SESSION_OPTIONS
  const words = current.split(',').map((k) => k === 'signed-in' ? 'any signed-in' : k).join(', then ')
  return [...SESSION_OPTIONS, [current, words.charAt(0).toUpperCase() + words.slice(1) + ' session']]
}

/* D-106 (user ruling 2026-08-07): a grant deeper than the chain can carry no
 * longer refuses — every agent BETWEEN the granter and the grantee is raised
 * to hold it. The user is the granter here, so the chain is every ancestor of
 * the target, and they asked to be WARNED BEFORE saving rather than told
 * after: which agents this grant is about to expand, and in what.
 *
 * Computed client-side from the tree the panel already has — the same union
 * the ledger performs (ledger._raise_along), so the preview and the outcome
 * are one rule expressed twice. ⚠ That duplication is the risk: if the two
 * drift, the warning lies. It is worth it because the alternative is a
 * round-trip on every keystroke, but the ledger stays the authority — its
 * answer, `cascaded`, is what the toast reports after the fact. */
const PM_RANK = ['plan', 'default', 'acceptEdits', 'bypassPermissions']
const VIS_RANK = ['self', 'team', 'subtree', 'full']

/** The engine's folder normalisation (scope::norm_path): separators to a
 *  backslash, `.` and `..` resolved, case folded for Windows-style paths only. */
const BS = String.fromCharCode(92)
function normFolder(p: string): string {
  let s = p.split('/').join(BS)
  if (/^[a-z]:/i.test(s) || s.startsWith(BS)) s = s.toLowerCase()
  const unc = s.startsWith(BS + BS), rooted = s.startsWith(BS) || /^.:/.test(s) && s[2] === BS
  const parts: string[] = []
  for (const part of s.split(BS).filter((x) => x && x !== '.')) {
    if (part === '..') {
      const last = parts[parts.length - 1]
      const canPop = last !== undefined && last !== '..' && !last.endsWith(':') && (!unc || parts.length > 2)
      if (canPop) parts.pop(); else if (!rooted) parts.push(part)
    } else parts.push(part)
  }
  const prefix = unc ? BS + BS : s.startsWith(BS) ? BS : ''
  let out = prefix + parts.join(BS)
  if (rooted && out.endsWith(':')) out += BS
  return out
}
/** Is `child` the same as or inside `parent` (the engine's path_within)? */
export function folderWithin(child: string, parent: string): boolean {
  const c = normFolder(child), p = normFolder(parent)
  return c === p || (c.startsWith(p) && (p.endsWith(BS) || c[p.length] === BS))
}

/** `tools` is the grant itself: what is turned on, never the agent's whole list (scope::tool_grant). */
interface WantedGrant { dirs?: DirGrant[]; tools?: RaiseTools; vis?: string; pm?: string }
export type Cascade = { id: string; gains: string[] }[]
export function cascadePreview(map: Map<string, CanvasNode>, nodeId: string, want: WantedGrant): Cascade {
  return raisedSuperiors(map, map.has(nodeId) ? agentSuperior(map.get(nodeId)!, map) : undefined, want, nodeId)
}
/** …and from the superior itself, for a hire that is not on the map yet. */
export function raisedSuperiors(
  map: Map<string, CanvasNode>, superior: CanvasNode | null | undefined, want: WantedGrant, below?: string,
): Cascade {
  const out: Cascade = []
  let n = superior ?? undefined
  const seen = new Set(below === undefined ? [] : [below])
  while (n && !seen.has(n.id)) {
    seen.add(n.id)
    const cur = n.id
    if (!n.scope) break
    const gains: string[] = []
    if (want.dirs) {
      // the engine's rule (scope::raise): a wanted folder is covered when a
      // held folder CONTAINS it and is rw, or the want is ro
      const held = n.scope.add_dirs ?? []
      for (const d of want.dirs) {
        if (held.some((x) => folderWithin(d.path, x.path) && (d.mode === 'ro' || x.mode === 'rw'))) continue
        const same = held.some((x) => normFolder(x.path) === normFolder(d.path))
        gains.push(same ? `${d.path} ro→rw` : `${d.path} ${d.mode}`)
      }
    }
    if (want.tools) {
      for (const k of ['bash', 'web', 'edit', 'subagents', 'orgtree_disabled'] as const) {
        if (want.tools[k] && !(n.scope.tools as Record<string, unknown>)?.[k]) gains.push(k === 'orgtree_disabled' ? 'Disabled by Orgtree' : k)
      }
      for (const [group, label] of ORGTREE_GROUPS) {
        if (want.tools.orgtree?.[group] === true && !hasTool(n.scope.tools, `orgtree:${group}`)) gains.push(label)
      }
      const have = (n.scope.tools?.mcp ?? []) as string[]
      const wm = want.tools.mcp ?? []
      if (wm.includes('*') && !have.includes('*')) gains.push('mcp:*')
      else if (!have.includes('*')) {
        for (const s of wm) if (!have.includes(s)) gains.push(`mcp:${s}`)
      }
    }
    if (want.vis) {
      const c = n.scope.org_visibility ?? 'full'
      if (VIS_RANK.indexOf(want.vis) > VIS_RANK.indexOf(c)) gains.push(`visibility ${c}→${want.vis}`)
    }
    if (want.pm) {
      const c = n.scope.permission_mode ?? 'acceptEdits'
      if (PM_RANK.indexOf(want.pm) > PM_RANK.indexOf(c)) gains.push(`mode ${c}→${want.pm}`)
    }
    if (gains.length) out.push({ id: cur, gains })
    n = agentSuperior(n, map)
  }
  return out
}

const NO_RAISE: ToolKey[] = []
const NATIVE_TOOLS_HINT = "Tools built into the agent's native harness, such as Claude Code, Codex or Antigravity."


function OrgtreeGroupToggles({ value, onChange, switches }: {
  value?: ToolGrant['orgtree']; onChange?: (value: ToolGrant['orgtree']) => void
  /** an agent's own switches, under its superior; the organization's defaults have none */
  switches?: (key: ToolKey) => ToolSwitch
}) {
  return <>
    <p className="set-hint">Disabled groups remove their tools and instructions from the agent. Status reporting stays available.</p>
    {ORGTREE_GROUPS.map(([key, label, description]) => {
      const sw = switches?.(`orgtree:${key}`)
      return <SetToggle key={key} label={label} checked={sw ? sw.checked : hasTool({ orgtree: value }, `orgtree:${key}`)}
        hint={sw?.missing ? `${description} ${NOT_HELD_PERMISSION}` : description}
        onChange={sw?.onChange ?? (checked => onChange?.({ ...value, [key]: checked }))} />
    })}
  </>
}
/** One row for each registered MCP server, under the superior's own. */
function McpSwitches<T extends Partial<ToolGrant> & { mcp: string[] }>({ switches, servers, details }: {
  switches: ToolSwitches<T>; servers: string[]; details: McpServerInfo[]
}) {
  return <>
    {servers.length === 0 && <div className="hint dim">No MCP servers registered.</div>}
    {servers.map(s => {
      const sw = toolSwitch(switches, `mcp:${s}`)
      return <SetToggle key={s} label={s} labelContent={<McpServerLabel name={s} details={details} />}
        checked={sw.checked} hint={sw.missing ? NOT_HELD_TOOL : undefined} onChange={sw.onChange} />
    })}
  </>
}
/** D-106: which superiors a save or a hire raises, BEFORE it (user ruling). The grant is legal either way, so this
 *  warns, never blocks. */
function CascadeWarning({ cascade, target }: { cascade: Cascade; target: string }) {
  return cascade.length === 0 ? null : (
    <div className="cascade-warn" title={cascade.map((c) => `${c.id} gains ${c.gains.join(', ')}`).join('\n')}>
      ⚠ this also raises {cascade.length === 1 ? 'the agent' : 'the agents'}
      {' '}between you and {target}:{' '}
      <b>{cascade.map((c) => c.id).join(', ')}</b>
      {' — hover for exactly what each one gains. Each also restarts.'}
    </div>
  )
}
/** The lines an agent-settings save is allowed to POP at the user.
 *
 * WARNINGS ONLY. A scope save returns two kinds of text (ledger.set_scope):
 * `warnings` — something the save had to do that the user must see, like a
 * cascade down the chain, or a subtree
 * clamp — and `advisories`, which are facts about a save that SUCCEEDED and
 * carry no action and no acknowledgement.
 *
 * The one advisory today is the long-charter note (ledger.note_charter_length,
 * threshold ledger.CHARTER_LONG): the charter was stored whole and is merely
 * longer than the point at which its per-turn cost is worth knowing about.
 * Popping it is the bug the ticket
 * `remove-the-long-charter-warning-popup-from-agent` exists to kill — the
 * panel re-sends the whole charter on EVERY save, so once an agent had a long
 * one the popup came back on every single save, interrupting the user over
 * text they had not touched.
 *
 * So this is the single choke point: every toast a settings save raises goes
 * through here, and it reads `warnings` and nothing else. If you are about to
 * widen it to `advisories`, re-read the paragraph above.
 */
export function savePopups(
  r: { warnings?: string[] | null } | null | undefined,
): string[] {
  return r?.warnings ?? []
}

type NodeConfigTab = 'charter' | 'model' | 'scope' | 'tools' | 'usage' | 'history' | 'states'
const NODE_CONFIG_TABS = [
  // the label reads General; the id, links and saved tab state keep `charter`, and search still
  // answers to the old name (USER 2026-11-10 23:45:52Z m62522a70ecb4 "rename the first tab to general")
  { id: 'charter', label: 'General', aliases: ['Charter'] },
  { id: 'model', label: 'Model' },
  { id: 'scope', label: 'Scope' },
  { id: 'tools', label: 'Tools' },
] satisfies { id: NodeConfigTab; label: string; aliases?: string[] }[]

/** An agent's settings tabs: the config tabs, then Usage (USER 2026-12-14 mea6de780a4da), then Activity
 *  (the state spans; internal id `states`) directly LEFT of History, which shows only when records exist
 *  (USER 2026-11-04 m5d5ae90b5b7b "change the states tab to activity", mc8352401b5c2 "place it to the left of history"). */
export const agentSettingsTabs = (hasHistory: boolean) => [
  ...NODE_CONFIG_TABS,
  { id: 'usage' as const, label: 'Usage' },
  { id: 'states' as const, label: 'Activity' },
  ...(hasHistory ? [{ id: 'history' as const, label: 'History' }] : []),
]

/** Project settings tabs: General (id stays `project`), Usage (sum of current descendant agents,
 *  USER 2026-12-14 mea6de780a4da), and History when records exist. */
export const projectSettingsTabs = (hasHistory: boolean) => [
  { id: 'project' as const, label: 'General' /* id stays project (USER 2026-11-10 23:46:58Z m6205aae2dd74) */ },
  { id: 'usage' as const, label: 'Usage' },
  ...(hasHistory ? [{ id: 'history' as const, label: 'History' }] : []),
]

function projectUsageRefreshKey(root: CanvasNode): string {
  let turns = 0
  let cost = 0
  let latest = ''
  const walk = (n: CanvasNode) => {
    for (const c of n.children ?? []) {
      if (c.kind !== 'project') {
        turns += c.turns?.length ?? 0
        cost += c.cost_usd ?? 0
        const at = c.turns?.at(-1)?.at ?? ''
        if (at > latest) latest = at
      }
      walk(c)
    }
  }
  walk(root)
  return `${turns}:${cost.toFixed(4)}:${latest}`
}

interface NodeConfigProps {
  node: CanvasNode
  map: Map<string, CanvasNode>
  tree: TreePayload
  slug: string
  op: OpFn
  toast: ToastFn
  claudeProvider?: ProviderInfo | null
  codexProvider?: ProviderInfo | null
  antigravityProvider?: ProviderInfo | null
  openrouterProvider?: ProviderInfo | null
  /** the Language model server lane's entry (present once a server exists) */
  langserverProvider?: ProviderInfo | null
  /** Muse Code's entry: its tiers are offered only while the account's own
   *  catalog lists them (user 2026-10-12 19:57Z) */
  museProvider?: ProviderInfo | null
  /** D-202: which provider families this machine has at all. Absent = the
   *  optimistic default (everything), so a caller that has not resolved the
   *  payload behaves exactly as this panel did before. */
  presence?: ProviderPresence
  onScratchFolder?: () => void
  onTeamScratchFolder?: () => void
  refs?: RefRoutes
  onFocusAgent?: (id: string) => void
  /** open AT a control: the tab, the row and a `seq` (canvas/settingskit.tsx) */
  target?: SettingsTarget | null
  close: () => void
}

export function NodeConfig(props: NodeConfigProps) {
  return props.node.kind === 'project' ? <ProjectConfig {...props} /> : <AgentConfig {...props} />
}

/** Project settings (user 2026-10-17 20:10Z: "the same items as agent
 *  settings where relevant or parallels exist"). Kept from the agent panel:
 *  the header with the folder button, Name (rename), the description in place
 *  of Instructions + Team instructions (a project's description IS the team
 *  charter of everyone under it), Subordinates may message each other, the
 *  retire/dissolve/restore/delete actions and the History tab. Left out, as a
 *  project takes no turns and holds no credits: model, effort, account,
 *  rescind, credit grant, visible agents, file and command access, tools and
 *  MCP, and turn limits. */
function ProjectConfig({node,map,tree,slug,op,toast,onScratchFolder,refs,onFocusAgent,close}:NodeConfigProps) {
  const [edit,setEdit] = useState<boolean | undefined>()
  const [busy,setBusy] = useState(false)
  const [tab,setTab] = useState<'project' | 'usage' | 'history'>('project')
  // edit buffers, like `edit` above: only what the user typed is held, so an
  // untouched field follows the project (a rename elsewhere, an agent's
  // describe) and save never sends a stale copy back
  const [nameEdit,setName] = useState<string | undefined>()
  const [descriptionEdit,setDescription] = useState<string | undefined>()
  const name = nameEdit ?? node.id
  const description = descriptionEdit ?? node.charter ?? ''
  const [asking,setAsking] = useState<'retire' | 'dissolve' | 'delete' | null>(null)
  const history = useRecordHistory(slug, node.id)
  const hasHistory = (history.value?.length ?? 0) > 0
  const tabId = useId()
  const savedPeer = node.peer_mail ?? node.configured_scope?.peer_mail ?? true
  const on = edit ?? savedPeer
  // the project's mail queue (user 2026-10-18 08:01Z-08:08Z): round-robin by
  // default or ack mode, and whether a sender may be handed its own mail
  const queueScope = (node.configured_scope ?? {}) as unknown as { mail_queue?: string; mail_queue_exclude_sender?: boolean
    mail_queue_ack_timeout?: boolean; mail_queue_max_attempts?: number; mail_queue_ack_reminders?: number
    mail_queue_turn_end_reminder?: boolean }
  const savedMode = queueScope.mail_queue === 'ack' ? 'ack' : 'round_robin'
  const savedExclude = queueScope.mail_queue_exclude_sender === true
  const savedTimeout = queueScope.mail_queue_ack_timeout !== false
  const savedAttempts = queueScope.mail_queue_max_attempts ?? 3
  const savedTurnEnd = queueScope.mail_queue_turn_end_reminder !== false
  const savedReminders = Number.isInteger(queueScope.mail_queue_ack_reminders)
    && queueScope.mail_queue_ack_reminders! >= 1 && queueScope.mail_queue_ack_reminders! <= 10
    ? queueScope.mail_queue_ack_reminders! : 3
  const [modeEdit, setModeEdit] = useState<'ack' | 'round_robin' | undefined>()
  const [excludeEdit, setExcludeEdit] = useState<boolean | undefined>()
  const [timeoutEdit, setTimeoutEdit] = useState<boolean | undefined>()
  const [attemptsEdit, setAttemptsEdit] = useState<number | undefined>()
  const [remindersEdit, setRemindersEdit] = useState<number | undefined>()
  const [turnEndEdit, setTurnEndEdit] = useState<boolean | undefined>()
  // the project's slot count (user 2026-10-18 08:42Z: a count, 0 = none, no switch)
  const savedSlots = slotCount(node)
  const [slotsEdit, setSlotsEdit] = useState<number | undefined>()
  const slots = slotsEdit ?? savedSlots
  // the project's event listeners (user 2026-10-20 10:50Z): off by default;
  // agents only ever switch them on, by registering a listener
  const savedListeners = eventListenersOn(node)
  // its theme colour and icon (USER 2026-10-28 m1c0bc6c121e9): undefined
  // edit buffers, like the rest, so an untouched save never re-sends them
  const savedTheme = projectThemeFromNode(node)
  const savedThemeColor = savedTheme?.color ?? null
  const savedThemeIcon = savedTheme?.icon ?? null
  const [themeColorEdit, setThemeColorEdit] = useState<string | null | undefined>()
  const [themeIconEdit, setThemeIconEdit] = useState<string | null | undefined>()
  const themeColor = themeColorEdit === undefined ? savedThemeColor : themeColorEdit
  const themeIcon = themeIconEdit === undefined ? savedThemeIcon : themeIconEdit
  // an uploaded icon (@item:orgtree/project-themes-colour-the-whole-project-
  // node-by-i): uploading and removing apply at once, as the org Logo does
  // (the file is the edit); `customEdit` holds the answer until the tree
  // brings it. A built-in pick still waits for Save, and replaces the upload.
  const [customEdit, setCustomEdit] = useState<string | null | undefined>()
  const [uploadError, setUploadError] = useState<string | null>(null)
  const savedCustom = customEdit === undefined ? savedTheme?.custom ?? null : customEdit
  const customShown = themeIconEdit === undefined ? savedCustom : null
  const upload = async (file: File) => {
    setUploadError(null)
    let data: string
    try { data = await projectIconUpload(file) } catch (e) { setUploadError((e as Error).message); return }
    setBusy(true)
    try {
      const r = await setProjectIcon(slug, node.id, data)
      setCustomEdit(r?.theme_icon_custom ?? null)
      setThemeIconEdit(undefined)
    } catch (e) { setUploadError((e as Error).message) } finally { setBusy(false) }
  }
  const removeUpload = async () => {
    setUploadError(null)
    setBusy(true)
    try { await setProjectIcon(slug, node.id, null); setCustomEdit(null) }
    catch (e) { setUploadError((e as Error).message) } finally { setBusy(false) }
  }
  const [listenersEdit, setListenersEdit] = useState<boolean | undefined>()
  const listenersOn = listenersEdit ?? savedListeners
  const mode = modeEdit ?? savedMode
  const exclude = excludeEdit ?? savedExclude
  const timeout = timeoutEdit ?? savedTimeout
  const attempts = attemptsEdit ?? savedAttempts
  const reminders = remindersEdit ?? savedReminders
  const turnEnd = turnEndEdit ?? savedTurnEnd
  const live = node.state === 'live'
  const members = effectiveReports(node.children).some((c) => c.state !== 'archived')
  const save = async () => {
    setBusy(true)
    try {
      if (descriptionEdit !== undefined && description.trim() !== (node.charter ?? '').trim())
        await op({ op: 'set_description', node: node.id, description })
      if (on !== savedPeer)
        await userGesture(slug,[{op:'scope',node:node.id,peer_mail:on}],`Settings: ${node.id}`)
      if (mode !== savedMode || exclude !== savedExclude || timeout !== savedTimeout || attempts !== savedAttempts || reminders !== savedReminders || turnEnd !== savedTurnEnd)
        await op({ op: 'set_mail_queue', node: node.id,
          ...(mode !== savedMode ? { mode } : {}), ...(exclude !== savedExclude ? { exclude_sender: exclude } : {}),
          ...(timeout !== savedTimeout ? { ack_timeout: timeout } : {}),
          ...(attempts !== savedAttempts ? { max_attempts: attempts } : {}),
          ...(reminders !== savedReminders ? { ack_reminders: reminders } : {}),
          ...(turnEnd !== savedTurnEnd ? { turn_end_reminder: turnEnd } : {}) })
      if (slots !== savedSlots) await op({ op: 'set_slots', node: node.id, capacity: slots })
      if (listenersOn !== savedListeners) await op({ op: 'set_event_listeners', node: node.id, enabled: listenersOn })
      // a built-in pick over an upload is sent even when it equals the stored
      // built-in: set_theme's theme_icon is what drops the upload
      const iconChanged = themeIcon !== savedThemeIcon || (themeIconEdit !== undefined && !!savedCustom)
      if (themeColor !== savedThemeColor || iconChanged)
        await op({ op: 'set_theme', node: node.id,
          ...(themeColor !== savedThemeColor ? { theme_color: themeColor } : {}),
          ...(iconChanged ? { theme_icon: themeIcon } : {}) })
      close()
    } catch (e) { toast([`error: ${(e as Error).message}`]) } finally { setBusy(false) }
  }
  return <PinFrame kind={instanceKind('node-config', node.id)} restore={{agent:node.id,generation:node.generation}}
    title={`${node.id}: project settings`} panel="settings cfg" close={close}>
    <h3 className="agent-settings-header" data-copy-agent-name={node.id}>
      <span className="agent-config-title"><ProjectMark theme={{ color: themeColor ?? undefined, icon: themeIcon ?? undefined, custom: customShown ?? undefined }} /> {node.id}: project settings</span>
      {(live || node.state === 'archived') && onScratchFolder && <span className="agent-settings-header-actions">
        <button type="button" onClick={onScratchFolder}>Open project folder</button>
      </span>}
    </h3>
    <SettingsTabs tabs={projectSettingsTabs(hasHistory)}
      tab={tab} setTab={setTab} idBase={tabId} label="Project settings" />
    <SettingsTabPanel id="project" idBase={tabId} active={tab === 'project'}>
      {/* as in Agent settings: Name and actions open the first tab (USER 2026-11-10 m341927c12f35) */}
      <SetGroup title="Project">
        <SetRow label="Name" hint="Renaming moves the project's mailbox and its fair_queue watchdogs with it.">
          <span className="agent-identity-row">
            <input type="text" aria-label="Project name" placeholder="Project name" value={name}
              onChange={(e) => setName(e.target.value)} />
            <button disabled={!renameReady(name, node.id)} onClick={() => op({ op: 'rename', node: node.id, name: name.trim() })
              .then((r) => { toast([`renamed ${node.id} → ${String(r?.node ?? name.trim())}`]); close() })
              .catch((e: Error) => toast([`error: ${e.message}`]))}>Rename</button>
          </span>
        </SetRow>
        <SetRow label="Project actions" hint="Retire or restore the project; agents under it are retired with it and keep their context.">
          <span className="agent-identity-row">
            {live && !members && <button className="danger" onClick={() => setAsking('retire')}>Retire project</button>}
            {live && members && <button className="danger" onClick={() => setAsking('dissolve')}>Dissolve</button>}
            {node.state === 'archived' && <button className="primary" onClick={() =>
              op({ op: 'rehire', node: node.id }).then(close).catch(() => {})}>Restore</button>}
            <button className="danger delete" onClick={() => setAsking('delete')}><DeleteIcon fontSize="inherit" /> Delete permanently</button>
          </span>
        </SetRow>
      </SetGroup>
      <SetBlock label="Summary" hint="The standing charter of every agent under this project, nested projects included; it reaches a running agent at its next start.">
        <textarea rows={10} className="charterbox" aria-label="Project Summary" value={description}
          onChange={(e) => setDescription(e.target.value)} /></SetBlock>
      <ProjectThemeFields icon={themeIcon} color={themeColor} custom={customShown} busy={busy}
        uploadError={uploadError} onUpload={upload} onRemoveUpload={removeUpload}
        onIcon={setThemeIconEdit} onColor={setThemeColorEdit} />
      <ProjectPolicyFields value={{ peer_mail: on, mail_queue: mode, exclude_sender: exclude, slots, event_listeners: listenersOn,
        turn_end_reminder: turnEnd, ack_timeout: timeout, max_attempts: attempts, ack_reminders: reminders }}
        busy={busy} onChange={patch => {
          const setters = { peer_mail: setEdit, mail_queue: setModeEdit, exclude_sender: setExcludeEdit, slots: setSlotsEdit, event_listeners: setListenersEdit, turn_end_reminder: setTurnEndEdit, ack_timeout: setTimeoutEdit, max_attempts: setAttemptsEdit, ack_reminders: setRemindersEdit }
          for (const key of Object.keys(patch) as Array<keyof ProjectPolicySettings>) {
            const set = setters[key] as (value: typeof patch[typeof key]) => void
            set(patch[key])
          }
        }} />
      <StorageBlock slug={slug} node={node.id} kind="project" active={tab === 'project'} />
    </SettingsTabPanel>
    <SettingsTabPanel id="usage" idBase={tabId} active={tab === 'usage'}
      className="app-settings-panel agent-history-tab">
      {tab === 'usage' && <AgentUsageView slug={slug} nid={node.id} nodeKind="project" refreshKey={projectUsageRefreshKey(node)} />}
    </SettingsTabPanel>
    {hasHistory && <SettingsTabPanel id="history" idBase={tabId} active={tab === 'history'}
      className="app-settings-panel agent-history-tab">
      <AgentDirectoryProvider value={{
        resolve: id => { const agent = map.get(id); return agent ? { tier: agent.tier } : undefined },
        onFocus: onFocusAgent, destination: node.id,
      }}>
        <AgentHistoryView slug={slug} nid={node.id} refs={refs} history={history} />
      </AgentDirectoryProvider>
    </SettingsTabPanel>}
    <div className="row"><button className="primary" disabled={busy} onClick={() => { void save() }}>{busy ? 'Saving...' : 'Save'}</button>
      <button onClick={close}>Cancel</button></div>
    {asking && <ModalOverPins>
      {asking === 'retire' && <ConfirmModal title={`Retire project ${node.id}?`}
        body="It leaves the tree with its folder, mailbox and presentations kept; restore brings it back where it was."
        confirmLabel="Retire" onConfirm={() => op({ op: 'retire', node: node.id }).then(close).catch(() => {})}
        close={() => setAsking(null)} />}
      {asking === 'dissolve' && <ConfirmModal title={`Dissolve ${node.id}?`}
        body="Every agent under it is retired with it. Context is kept; rehire brings each back. Their temp folders are deleted."
        confirmLabel="Dissolve" onConfirm={() => op({ op: 'dissolve', node: node.id }).then(close).catch(() => {})}
        close={() => setAsking(null)} />}
      {asking === 'delete' && <DeleteNodeConfirm node={node} tree={tree} slug={slug}
        onConfirm={() => op({ op: 'delete', node: node.id }).then(close).catch(() => {})}
        close={() => setAsking(null)} />}
    </ModalOverPins>}
  </PinFrame>
}

function AgentConfig({ node, map, tree, slug, op, toast, claudeProvider, codexProvider,
  antigravityProvider, openrouterProvider, langserverProvider, museProvider, presence = ALL_PRESENT,
  onScratchFolder, onTeamScratchFolder, refs, onFocusAgent, target, close }: NodeConfigProps) {
  const [tab, setTab] = useState<NodeConfigTab>((target?.tab as NodeConfigTab | undefined) ?? 'charter')
  // a link into one control (the desk's "Turn off in settings"): this tab, that row
  const stripRef = useRef<HTMLDivElement | null>(null)
  useEffect(() => { if (target) setTab(target.tab as NodeConfigTab) }, [target?.seq])  // eslint-disable-line react-hooks/exhaustive-deps
  useSettingsTarget(stripRef, target, !!target && tab === target.tab)
  const history = useRecordHistory(slug, node.id)
  const hostOs = useHostOs()
  const showDesktopSession = hostOs === 'windows' || hostOs === null
  const sessionHint = hostOs === 'windows' ? SESSION_HINT : SESSION_HINT_UNKNOWN_HOST
  const hasHistory = (history.value?.length ?? 0) > 0
  const tabId = useId()
  // the Model tab is a model choice: re-read agy's model list as it opens
  useAgyModelsRefresh(tab === 'model')
  // re-render on the "show legacy models" flip — `codexTierOffer` reads it
  useShowLegacyModels()
  useEffect(() => {
    if (tab === 'history' && !hasHistory) setTab('charter')
  }, [tab, hasHistory])
  // Escape belongs to PinFrame now: a CENTRED surface still closes on it, a
  // PINNED window ignores it the way an agent window does.
  const [asking, setAsking] =
    useState<'delete' | 'dissolve' | 'retire' | 'rescind' | 'crossprovider' | null>(null)
  // a Save in flight: the button says so and takes no second press (a slow save used to look like a dead click)
  const [saving, setSaving] = useState(false)
  const savingNow = useRef(false)
  // every card that opens a config panel carries a scope (real nodes and
  // bearer stubs both) — only the eye root and drafts lack one
  const scope = node.configured_scope ?? node.scope!
  // P3 — these seven were each a useState SEEDED FROM `node`/`scope`, i.e. a
  // snapshot taken once at mount that never looked at the prop again. That is
  // what produced a config panel showing an empty charter: the panel had
  // captured the node before it carried one. One buffer of ACTUAL EDITS now;
  // everything else derives from the prop each render, so the panel cannot
  // drift from the agent it is configuring. The shadowing pairs below keep
  // every use site below unchanged.
  const [edit, setEdit] = useState<Record<string, unknown>>({})
  // What each edited field was based on: its stored value, as the tree showed it, when its edit began.
  // A save sends these as `expect`, and the engine refuses it once a field has changed since
  // (saveconflict.tsx). `shown` is filled below, once the stored values are read.
  const bases = useRef<Record<string, unknown>>({})
  const shown = useRef<Record<string, unknown>>({})
  const [conflict, setConflict] = useState<SaveConflict | null>(null)
  const val = <T,>(k: string, server: T): T => (k in edit ? edit[k] as T : server)
  const set = <T,>(k: string, cur: T) => (v: T | ((prev: T) => T)) => {
    if (!(k in bases.current)) bases.current[k] = shown.current[k]
    setEdit((e) => ({ ...e,
      [k]: typeof v === 'function' ? (v as (p: T) => T)(cur) : v }))
  }
  const srvDirs = useMemo(
    () => scope.add_dirs.map((d) => ({ ...d })), [scope.add_dirs])
  const srvTools = useMemo<ToolGrant>(() => ({
    bash: true, web: true, edit: true, subagents: true,
    ...(scope.tools ?? {}),
    mcp: [...(scope.tools?.mcp ?? [])],
  }), [scope.tools])
  const dirs = val<DirGrant[]>('dirs', srvDirs)
  const setDirs = set<DirGrant[]>('dirs', dirs)
  const tools = val<ToolGrant>('tools', srvTools)
  const setTools = set<ToolGrant>('tools', tools)
  const raise = val<ToolKey[]>('raise', NO_RAISE)
  const setRaise = set<ToolKey[]>('raise', raise)
  const vis = val('vis', scope.org_visibility ?? 'full')
  const setVis = set<string>('vis', vis)
  const sess = val('sess', Array.isArray(scope.session) ? scope.session.join(',') : scope.session ?? 'signed-in')
  const setSess = set<string>('sess', sess)
  const charter = val('charter', node.charter ?? '')
  const setCharter = set<string>('charter', charter)
  const teamCharter = val('teamCharter', node.team_charter ?? '')
  const setTeamCharter = set<string>('teamCharter', teamCharter)
  const peerMail = val('peerMail', node.peer_mail ?? node.configured_scope?.peer_mail ?? scope.peer_mail ?? true)
  const setPeerMail = set<boolean>('peerMail', peerMail)
  const model = val('model', node.pending_switch?.tier ?? node.tier!)
  // the Harness row (user 2026-10-29): the engine's answer for the model
  // chosen here. The draft is '' (follow its key or server) or a harness id,
  // sent only when it differs from the seat's own and the model stays on
  // its lane and server
  const harnessRow = useNodeHarness(slug, node.id, model)
  const harness = val<string>('harness', harnessRow?.pin ?? '')
  /** what it runs on after its next turn boundary, as this form leaves it */
  const nextHarness = (harnessRow?.moves ? '' : harness) || harnessRow?.follow?.id || null
  const harnessChanged = 'harness' in edit && !!harnessRow?.lane && !harnessRow.moves && harness !== (harnessRow.pin ?? '')
  const isGoogleModel = providerOf(model) === 'google'
  const appAgyTransport = useAppAntigravityTransport(isGoogleModel)
  const agyTransport = val<string>('agyTransport', node.antigravity_transport ?? '')
  const agyTransportChanged = 'agyTransport' in edit && isGoogleModel
    && !(isAntigravityClaudeTier(model) && agyTransport === 'acp')
    && agyTransport !== (node.antigravity_transport ?? '')
  const setModel = set<string>('model', model)
  const effort = val('effort', scope.effort ?? '')
  const setEffort = set<string>('effort', effort)
  const pm = val('pm', scope.permission_mode ?? 'acceptEdits')
  const setPm = set<string>('pm', pm)
  // Per-node known-cold compaction override — '' inherit | 'on' | 'off'
  const srvAcc = (scope as { auto_cheap_compact?: { enabled?: boolean
    occ?: number } }).auto_cheap_compact
  const accMode = val('accMode',
    srvAcc == null ? '' : srvAcc.enabled ? 'on' : 'off')
  const setAccMode = set<string>('accMode', accMode)
  // an agent without its own occupancy inherits the org's (25% unless the
  // org sets one), so that is what the field starts at
  const accOcc = val<number | string>('accOcc',
    Math.round((srvAcc?.occ ?? tree.auto_cheap_compact?.occ ?? 0.25) * 100))
  const setAccOcc = set('accOcc', accOcc)
  // D-106: who this pending grant would raise, recomputed as the form changes.
  // Only the capability fields the save will SEND count (they ride only when
  // edited, see scopeBody; the engine raises ancestors for exactly those), so
  // an untouched form raises nobody (agent-settings-the-this-also-raises-the-
  // agents-b: the banner used to show for an agent's saved scope itself).
  const cascade = useMemo(
    () => cascadePreview(map, node.id, {
      ...('dirs' in edit ? { dirs } : {}), tools: raiseTools(raise, tools),
      ...('vis' in edit ? { vis } : {}), ...('pm' in edit ? { pm } : {}),
    }), [map, node.id, edit, dirs, tools, raise, vis, pm])
  // a model VERSION is a subcategory of the TIER, so it lives here in the gear
  // and never on a chip (user ruling 2026-08-04). It resets when the tier
  // changes: a version belongs to one tier, and the ledger re-validates it
  // against the node's current tier on every read anyway.
  const modelVersion = val('modelVersion', scope.model_version ?? '')
  const setModelVersion = set<string>('modelVersion', modelVersion)
  // the saved pin is not in the model list any more: the agent runs the latest, and the pin stays until it is changed
  const lostPin = model === node.tier && !!node.model_version_note && !!modelVersion && modelVersion === scope.model_version
  const versions = MODEL_VERSIONS[model] ?? []
  // a seat with no pin runs its tier's latest version, which decides fast mode
  const supportsFastMode = useFastMode(model, versions.includes(modelVersion) ? modelVersion : undefined)
  const fastMode = val('fastMode', scope.fast_mode === true)
  const setFastMode = set<boolean>('fastMode', fastMode)
  // each field's stored value as the tree shows it now: what an edit that starts now is based on
  shown.current = {
    charter: node.charter ?? '', teamCharter: node.team_charter ?? '',
    peerMail: node.peer_mail ?? node.configured_scope?.peer_mail ?? scope.peer_mail ?? true,
    dirs: scope.add_dirs, tools: scope.tools ?? null, vis: scope.org_visibility ?? null, pm: scope.permission_mode ?? null,
    sess: scope.session ?? null, effort: scope.effort ?? null, fastMode: scope.fast_mode ?? null,
    accMode: srvAcc ?? null, accOcc: srvAcc ?? null, modelVersion: scope.model_version ?? null,
  }
  // C5: fields being edited whose stored value has changed underneath since their edit began
  const staleKeys = Object.keys(edit).filter((k) => k in bases.current && k in shown.current
    && JSON.stringify(bases.current[k] ?? null) !== JSON.stringify(shown.current[k] ?? null))
  // a Muse seat's levels and model are the login it runs on, the pinned
  // version's row there (the engine checks the same at the door)
  const museModel = MUSE_TIERS.includes(model)
  const museVersion = museModel && versions.includes(modelVersion) ? modelVersion : null
  const accountFallback = val<string>('accountFallback',
    scope.account_fallback === undefined ? '' : scope.account_fallback ? 'on' : 'off')
  const fallbackPayload = !('accountFallback' in edit) ? {} : accountFallback === ''
    ? { clear_account_fallback: true }
    : { account_fallback: accountFallback === 'on' }
  const [newPath, setNewPath] = useState('')
  const [servers, setServers] = useState<string[]>([])
  const [mcpDetails, setMcpDetails] = useState<McpServerInfo[]>([])
  // multi-account (D5): the node's binding — chosen WITH a cross-provider
  // switch (atomic, backend-required) or reassigned on its own; disclosure
  // (billing/standing) surfaces in the toast at the point of action
  const acct = val('account', node.pending_account?.account ?? node.account ?? '')
  const setAcct = set<string>('account', acct)
  const [accountPicked, setAccountPicked] = useState(false)
  const [acctRows, setAcctRows] = useState<AccountChoiceRow[]>([])
  const [hostIdentity, setHostIdentity] = useState<HostIdentity>({})
  // the Muse logins that offer the chosen model (unknown ones stay choices:
  // the engine decides), and why the chosen login does not, if it does not
  const museEligible = museModel
    ? providerAccounts(acctRows, 'muse', hostIdentity).map((c) => c.value)
      .filter((v) => museOffersOn(model, museVersion, v) !== false)
    : undefined
  const museWhy = museModel ? museUnofferedWhy(model, museVersion, acct) : null
  // the login a level saved here is judged on: the one chosen here, else the
  // one the next turn runs on (an account change queued behind a running
  // turn, as the engine judges it: accounts::next_turn_login)
  const levelsAcct = 'account' in edit ? acct : (node.pending_account?.account ?? acct)
  const [initInfo, setInitInfo] = useState<ChatInit | null>(null)   // №14: the CLI's own resolution
  useEffect(() => {
    getMcpServers().then((r) => {
      setServers(r.servers ?? [])
      setMcpDetails(r.details ?? [])
    }).catch(() => {})
    getChat(slug, node.id, 1).then((c) => setInitInfo(c.init ?? null))
      .catch(() => {})
    req<AccountChoicePayload>(`/api/accounts?org=${slug}`)
      .then((r) => {
        setAcctRows(Array.isArray(r?.accounts) ? r.accounts : [])
        setHostIdentity(r?.host_identity ?? {})
      })
      .catch(() => { setAcctRows([]); setHostIdentity({}) })
  }, [slug, node.id])
  // D-196: does this save move the agent to a DIFFERENT PROVIDER? Answered by
  // the shared `providerOf`, never by testing tier membership inline — the
  // second copy of that question is what D-182 was about.
  // Re-selecting the serving value is an explicit cancellation, not a no-op.
  // Merely saving another field must leave the displayed queue untouched.
  const modelRequested = 'model' in edit && (model !== node.tier || !!node.pending_switch)
  const cancelModel = modelRequested && model === node.tier && !!node.pending_switch
  const crossProvider = modelRequested && model !== node.tier
    && providerOf(model) !== providerOf(node.tier ?? '')
  // D-234 (user ruling 2026-09-03): a switch asked for while the agent is
  // MID-TURN is queued, not applied — and the user must understand that at
  // the moment of the action, so a busy node's switch asks too, whatever the
  // provider. `busy` is the supervisor's live answer layered onto the node.
  const midTurn = modelRequested && model !== node.tier && Boolean(node.busy)
  const asksFirst = crossProvider || midTurn
  // ONE save implementation, reached either directly or through the
  // confirmation. Extracted rather than duplicated so the confirmed path
  // cannot drift from the unconfirmed one — and so CANCEL is simply "never
  // call this", which is what makes cancelling total rather than partial.
  const acctChanged = 'account' in edit
    && (acct !== (node.account ?? '') || (accountPicked && !!node.pending_account))
  // the capability fields ride only when EDITED: omitted means unchanged on
  // the wire, and any capability field makes the save lock and re-clamp the
  // node's whole subtree — re-sending untouched folders and tools made an
  // effort-only save on a large manager take about 2 s (agent-settings-save)
  const scopeBody = Object.keys(edit).length === 1 && 'fastMode' in edit && supportsFastMode ? { fast_mode: fastMode }
    : Object.keys(edit).length === 1 && 'peerMail' in edit ? {peer_mail:peerMail} : {
    ...('fastMode' in edit && supportsFastMode ? { fast_mode: fastMode } : {}),
    ...('peerMail' in edit ? {peer_mail:peerMail} : {}),
    ...('dirs' in edit ? { add_dirs: dirs } : {}),
    ...('tools' in edit ? { tools } : {}),
    ...(raiseTools(raise, tools) ? { raise_tools: raiseTools(raise, tools) } : {}),
    ...('vis' in edit ? { org_visibility: vis } : {}),
    ...('pm' in edit ? { permission_mode: pm } : {}),
    ...('sess' in edit ? { session: sess.includes(',') ? sess.split(',') : sess } : {}),
    // the instructions, the effort and the cold-turn reset ride only when EDITED too (decision 103): a
    // field this save does not send is a field it cannot replace under someone else's newer change
    ...('charter' in edit ? { charter } : {}),
    ...('teamCharter' in edit ? { team_charter: teamCharter } : {}),
    ...('effort' in edit ? { effort } : {}),
    ...('accMode' in edit || 'accOcc' in edit ? { auto_cheap_compact: accMode === '' ? {}
      : { enabled: accMode === 'on',
          occ: (+accOcc || 25) / 100 } } : {}),
    ...versionScopePayload({ tier: model, switching: modelRequested && model !== node.tier, edited: 'modelVersion' in edit, version: modelVersion }),
    ...fallbackPayload }
  /** What each field this save sends was based on, for an engine that checks it (saveconflict.tsx).
   *  `over` holds stored values a refusal reported: "Save mine anyway" is a new save based on those. */
  const expectOf = async (over: Record<string, unknown> = {}): Promise<{ expect?: Record<string, unknown> }> => {
    if (!tree.capabilities?.expect) return {}
    const wire: Record<string, string> = { charter: 'charter', teamCharter: 'team_charter', peerMail: 'peer_mail', dirs: 'add_dirs', tools: 'tools',
      vis: 'org_visibility', pm: 'permission_mode', sess: 'session', effort: 'effort', fastMode: 'fast_mode', accMode: 'auto_cheap_compact',
      accOcc: 'auto_cheap_compact', modelVersion: 'model_version' }
    const expect: Record<string, unknown> = {}
    for (const key of Object.keys(edit)) {
      const field = wire[key]
      if (!field || !Object.prototype.hasOwnProperty.call(scopeBody, field) || field in expect) continue
      const base = field in over ? over[field] : bases.current[key]
      expect[field] = typeof base === 'string' && (field === 'charter' || field === 'team_charter') ? await textBase(base) : base ?? null
    }
    return Object.keys(expect).length ? { expect } : {}
  }
  /** A refused save shows the notice in place of the Save row; the form and what was typed stay. */
  const refused = (e: Error) => {
    const found = saveConflictOf(e)
    if (found) setConflict(found)
    else toast([`error: ${e.message}`])
  }
  type AccountOutcome = Awaited<ReturnType<typeof assignAccount>>
  const usageLimitFrozen = node.state === 'live' && node.frozen?.limit === true
    && node.frozen.cause !== 'auth' && node.frozen.cause !== 'balance' && node.frozen.untrusted !== true
  const accountChangeToast = (d: AccountOutcome): string => {
    if (d.queued) return `${node.id} → account ${d.account} queued — applies when the current turn ends`
    if (d.cancelled) return `${node.id}: account change cancelled`
    if (d.switched && d.resumed) {
      return `${node.id} continues on ${d.account}`
        + (d.state === 'continued' ? ' — freeze released and work resumed' : '')
        + (d.cache_namespace_changed ? ' (new prompt-cache namespace)' : '')
    }
    return `${node.id} → account ${d.account}`
      + (d.billing_mode ? ` (${d.billing_mode})` : '')
      + (d.standing?.state === 'limited'
        ? ` — WILL WAIT until ${new Date((d.standing.until ?? 0) * 1000).toLocaleString()}`
          + (d.standing.provenance === 'inferred' ? ' (inferred)' : '')
        : '')
      + (d.session_boundary ? ' — session restarts next turn' : '')
  }
  const runSave = (over?: Record<string, unknown>) => expectOf(over).then((based) => {
    if (tree.undo_history) {
      const steps: Record<string, unknown>[] = []
      if (modelRequested) steps.push({ op: 'switch_model', node: node.id, tier: model, ...(acct ? { account: acct } : {}) })
      if (model === node.tier && acctChanged && acct) steps.push({ op: 'account', node: node.id, account: acct })
      if (harnessChanged) steps.push({ op: 'harness', node: node.id, harness: harnessOp(harness) })
      if (agyTransportChanged) steps.push({ op: 'antigravity_transport', node: node.id, transport: antigravityTransportOp(agyTransport) })
      steps.push({ op: 'scope', node: node.id, ...scopeBody, ...based })
      return userGesture(slug, steps, `Settings: ${node.id}`)
        .then(r => {
          const results = r.results ?? []
          const saved = results[results.length - 1] ?? {}
          const lines = savePopups(saved)
          if (cancelModel && !r.duplicate) lines.push(`${node.id}: model change cancelled`)
          for (const result of results.slice(0, -1)) lines.push(...(result.warnings ?? []))
          if (modelRequested && !r.duplicate) {
            const sw = results[0] as AccountOutcome | undefined
            if (sw?.switched && sw.resumed && sw.account) lines.push(accountChangeToast(sw))
          }
          if (model === node.tier && acctChanged && acct && !r.duplicate) {
            const d = results[modelRequested ? 1 : 0] as AccountOutcome | undefined
            if (d) lines.push(accountChangeToast(d))
          }
          toast(lines.length ? lines : [`Saved settings for ${node.id}`], historyUndo(slug, r))
          close()
        }).catch(refused)
    }
    let switchContinued: string | null = null
    let scopeBased = based
    return (
    (modelRequested
      ? op({ op: 'switch_model', node: node.id, tier: model,
             // atomic switch+rebind: the account rides the same act (the
             // backend requires it for a cross-provider switch on a bound
             // node and refuses a mismatched one)
             ...(acct ? { account: acct } : {}) }).then((r) => {
               const sw = r as unknown as AccountOutcome | undefined
               if (sw?.switched && sw.resumed && sw.account) switchContinued = accountChangeToast(sw)
               const adj = r?.effort_adjusted
               if (adj && typeof adj.from === 'string' && typeof adj.to === 'string'
                 && scopeBased.expect && 'effort' in scopeBased.expect) {
                 const expected = scopeBased.expect.effort
                 if (expected === adj.from) {
                   scopeBased = { expect: { ...scopeBased.expect, effort: adj.to } }
                   bases.current.effort = adj.to
                 } else if (expected === adj.to) {
                   return Promise.reject(Object.assign(new Error('save_conflict'), {
                     code: 'save_conflict',
                     conflict: {
                       target: `agent:${node.id}`,
                       fields: [{ field: 'effort', stored: adj.to, actor: null, changed_by: null, changed_at: null }],
                     },
                   }))
                 }
               }
             })
      : Promise.resolve())
      .then(() => model === node.tier && acctChanged && acct
        ? assignAccount(slug, node.id, acct).then((d) => { toast([accountChangeToast(d)]) })
        : Promise.resolve())
      .then(() => harnessChanged ? op({ op: 'harness', node: node.id, harness: harnessOp(harness) }) : undefined)
      .then(() => agyTransportChanged ? op({ op: 'antigravity_transport', node: node.id, transport: antigravityTransportOp(agyTransport) }) : undefined)
      .then(() => saveScope(slug, node.id,
        { ...scopeBody, ...scopeBased }))
      .then((r) => {
        const lines = savePopups(r)
        if (cancelModel) lines.push(`${node.id}: model change cancelled`)
        if (switchContinued) lines.push(switchContinued)
        toast(lines)
        close()
      })
      .catch(refused))
  })
  const doSave = (over?: Record<string, unknown>) => {
    if (savingNow.current) return
    savingNow.current = true
    setSaving(true)
    void Promise.resolve(runSave(over)).finally(() => { savingNow.current = false; setSaving(false) })
  }
  // the refused texts, for "See their version"; "Use theirs" takes them into the form, based on themselves
  const TEXT_KEYS: Record<string, [string, string]> = { charter: ['charter', 'Instructions'], team_charter: ['teamCharter', 'Team instructions'] }
  const theirTexts = (conflict?.fields ?? []).filter((f) => f.field in TEXT_KEYS)
    .map((f) => ({ label: TEXT_KEYS[f.field]![1], text: typeof f.stored === 'string' ? f.stored : '' }))
  const useTheirs = () => {
    const taken: Record<string, unknown> = {}
    for (const f of conflict?.fields ?? []) {
      const key = TEXT_KEYS[f.field]?.[0]
      if (!key) continue
      taken[key] = typeof f.stored === 'string' ? f.stored : ''
      bases.current[key] = taken[key]
    }
    setEdit((e) => ({ ...e, ...taken }))
    setConflict(null)
  }
  const parentNode = agentSuperior(node, map)
  const parentTools = parentNode?.scope?.tools ?? null   // null = the user: everything
  const parentDirs = parentNode
    ? (parentNode.scope?.add_dirs ?? [])
    : (tree.dirs ?? []).map((d) => ({ ...d }))   // org holdings carry modes now
  const addable = parentDirs.filter((pd) => !dirs.some((d) => d.path === pd.path))
  const switches: ToolSwitches<ToolGrant> = { tools, setTools, stored: srvTools, parent: parentTools, raise, setRaise, servers }
  // The ledger owns the actual seat table (including customized org values),
  // while the frontend constants are only a startup fallback. Provider is an
  // axis over that one flat tier vocabulary, never a second price table.
  const tierSeat = (t: string) => tree.tiers?.[t] ?? anyTierSeat(t)
  // Keep the same refusal order as provider_hire_gate: provider presence and
  // login first, then org policy (headless carries no API-key requirement since
  // the 2026-09-12 redesign).
  const codexUnavailable = !codexProvider?.hire_enabled
    ? codexProvider?.reason ?? 'provider state unavailable'
    : null
  const antigravityUnavailable = !antigravityProvider?.hire_enabled
    ? antigravityProvider?.reason ?? 'provider state unavailable'
    : null
  const museUnavailable = !museProvider?.hire_enabled
    ? museProvider?.reason ?? 'provider state unavailable'
    : null
  // the OpenRouter lane: a key IS a keyed login, so headless never refuses it
  const openrouterUnavailable = !openrouterProvider?.hire_enabled
    ? openrouterProvider?.reason ?? 'provider state unavailable'
    : null
  const unavailable = (t: string): string | null => {
    // The current tier remains a truthful selected no-op even if policy has
    // since tightened around it; save does not call switch_model for a no-op.
    if (t === node.tier) return null
    if (TIERS.includes(t) && claudeProvider && !claudeProvider.hire_enabled)
      return claudeProvider.reason ?? 'provider state unavailable'
    if (CODEX_TIERS.includes(t) && codexUnavailable) return codexUnavailable
    if (ANTIGRAVITY_TIERS.includes(t) && antigravityUnavailable) return antigravityUnavailable
    if (MUSE_TIERS.includes(t) && museUnavailable) return museUnavailable
    if (isOpenRouterTier(t)) {
      if (openrouterUnavailable) return openrouterUnavailable
      if (!openrouterTierIds().includes(t)) return 'not among current favorites'
    }
    if (isLangServerTier(t)) {
      if (!langserverProvider?.hire_enabled) return langserverProvider?.reason ?? 'no language model server is set up'
      if (!langserverTierIds().includes(t)) return 'no language model server offers this model now'
    }
    return null
  }
  // D-202. `tierShown` is the shared rule; `node.tier` is the `keep` that
  // survives it. Note the asymmetry with `unavailable` directly above: a tier
  // whose provider is INSTALLED but signed out is still listed and disabled
  // with its reason (user confirmed 2026-08-30), while one whose provider is
  // absent is not listed at all. Two different claims, two different answers.
  // A LEGACY token (gpt-reserve, item 12) is REMOVED from the dropdown, not
  // listed disabled — `codexTierOffer` answers 'hide' for it unconditionally,
  // the same verdict the hire chips get, so no surface can offer it.
  //
  // `node.tier` survives it, by the same `keep` rule `tierShown` applies one
  // line down: a node ALREADY on gpt-reserve must still see its own tier as
  // the truthful selected no-op, or the select would silently read as some
  // other model. Moving it to luna is the offered way off the token.
  const codexHire = hireOf(codexProvider)
  const antigravityHire = hireOf(antigravityProvider)
  const museHire = hireOf(museProvider)
  const claudeHire = hireOf(claudeProvider)
  const shownTiers = (fam: readonly string[]) =>
    fam.filter((t) => tierShown(presence, t, node.tier)
      // Mythos only while a signed-in Claude login provides it; same keep rule: a node already on it
      // still sees its own value
      && !(CONDITIONAL_CLAUDE_TIERS.includes(t) && claudeTierOffer(claudeHire, t) === 'hide' && t !== node.tier)
      && !(CODEX_TIERS.includes(t) && codexTierOffer(codexHire, t) === 'hide'
        && t !== node.tier)
      // Gemini Pro (legacy toggle) and Argon/Krypton/Neon/Carbon (only once agy lists it), same
      // keep rule: a node already on the tier still sees its own value
      && !(ANTIGRAVITY_TIERS.includes(t)
        && antigravityTierOffer(antigravityHire, t) === 'hide' && t !== node.tier)
      // a Muse tier the account's catalog does not list (Wonder Full on an
      // account without it), same keep rule
      && !(MUSE_TIERS.includes(t) && museTierOffer(museHire, t) === 'hide' && t !== node.tier)
      // an opt-in legacy tier of another family, same keep rule
      && !(optInLegacyHidden(t) && t !== node.tier))
  const modelOption = (t: string) => {
    const why = unavailable(t)
    return (
      <option key={t} value={t} disabled={!!why} title={modelChoiceTitle(t, why)}>
        {modelChoiceLabel(t, tierSeat(t), why)}
      </option>
    )
  }
  return (
    // pointerdown must not reach the viewport: its pan pointer-CAPTURE retargets
    // the click, so backdrop-close and every button in here silently broke
    <PinFrame kind={instanceKind('node-config', node.id)} restore={{ agent: node.id, generation: node.generation }} title={<span className="agent-config-title"><span className={'tier letter-chip agent-model-icon t-' + model} {...agentTooltipProps(node.id, true)}>{TIER_LETTER[model] ?? '?'}</span>{node.id} · configuration</span>}
      panel={'settings cfg prov-' + providerOf(node.tier ?? '')} close={close}
      onEsc={() => { if (!settingsSearchEscape()) close() }}>
        <h3 className="agent-settings-header" data-copy-agent-name={node.id}>
          <span className="agent-config-title"><span className={'tier letter-chip agent-model-icon t-' + model} {...agentTooltipProps(node.id, true)}>{TIER_LETTER[model] ?? '?'}</span>{node.id}</span>
          {(node.state === 'live' || node.state === 'archived') &&
            (onScratchFolder || onTeamScratchFolder) && <span className="agent-settings-header-actions">
              {onScratchFolder && <button type="button" onClick={onScratchFolder}>Open scratch folder</button>}
              {onTeamScratchFolder && <button type="button" onClick={onTeamScratchFolder}>Open team scratch folder</button>}
            </span>}
        </h3>
        {/* searches every tab, the General (charter) tab's Name and actions included (canvas/settingssearch.tsx) */}
        <SettingsSearch tabs={agentSettingsTabs(hasHistory)} idBase={tabId} setTab={setTab} target={target}
          label="Search agent settings" />
        <SettingsTabs tabs={agentSettingsTabs(hasHistory)} tab={tab} setTab={setTab} stripRef={stripRef}
          idBase={tabId} label="Agent settings" />
        {/* Keep every panel mounted: switching tabs preserves all draft fields.
            The shared save below still applies edits from every tab together. */}
        <SettingsTabPanel id="charter" idBase={tabId} active={tab === 'charter'}>
        {/* Name and the agent's actions open the first tab, the way Org settings keeps
            its Name under Basic (USER 2026-11-10 m0e04507d8287 "rows into tab"): above
            the tabs they took ~190px from every tab on a short screen */}
        <SetGroup title="Agent">
          {/* FULL identity rename (user ruling 2026-08-05): id, mailbox,
              working folder and session all move; history keeps the old name
              (the warning rides the toast). Refused while mid-turn. */}
          {!node.isBearerOf && (
            <SetRow label="Name" hint="Renaming also moves this agent’s folder and mailbox.">
              <span className="agent-identity-row">
              <input type="text" aria-label="Agent name" placeholder="Agent name"
                value={val('rename', node.id)}
                onChange={(e) => set('rename', node.id)(e.target.value)} />
              <button disabled={!renameReady(String(val('rename', node.id)), node.id)} onClick={() =>
                op({ op: 'rename', node: node.id,
                     name: String(val('rename', node.id)).trim() })
                  .then((r) => {
                    toast([`renamed ${node.id} → ${String(r?.node ?? '')}`,
                           ...((r?.warnings as string[] | undefined) ?? [])])
                    close()
                  })
                  .catch((e: Error) => toast([`error: ${e.message}`]))}>
                Rename</button>
            </span></SetRow>
          )}

          <SetRow label="Agent actions" hint="Retire, restore, or permanently remove this agent."><span className="agent-identity-row">
            {/* no Rescind on a top-level agent (USER 2026-10-31 m91787acb55ee "it performs effectively identically to retire /
                dissolve"): there is no superior grant to claw back from */}
            {node.state === 'live' && !isTopLevel(node, map) &&
              <button className="danger" onClick={() => setAsking('rescind')}>
                Rescind · {fmtCredits((node.seat ?? 0) + (node.grant ?? 0))}</button>}
            {/* retire asks too (user bug 2026-08-09) — it sat as the one
                seat-freeing action firing straight off the click, beside a
                dissolve button that asks */}
            {node.state === 'live' && !effectiveReports(node.children).some((c) => c.state !== 'archived') &&
              <button className="danger" onClick={() => setAsking('retire')}>
                Retire · {fmtCredits(node.seat! + node.grant!)}</button>}
            {node.state === 'live' && effectiveReports(node.children).some((c) => c.state !== 'archived') &&
              <button className="danger" onClick={() => setAsking('dissolve')}>
                Dissolve subtree · {fmtCredits(node.seat! + node.grant!)}</button>}
            {node.state === 'archived' &&
              <button className="primary" onClick={() =>
                op({ op: 'rehire', node: node.id }).then(close).catch(() => {})}>
                Rehire (context intact)</button>}
            <button className="danger delete"
              onClick={() => setAsking('delete')}><DeleteIcon fontSize="inherit" /> Delete permanently</button>
          </span></SetRow>
        </SetGroup>
        {/* Cache disclosure (user request 2026-09-04). ONE note for the
            common case plus a per-field line only where the blast radius
            DIFFERS — a wider scope, a different mechanism, or no cost at
            all. Eight identical subtitles would train the reader to skip
            them, and the org-wide ones are the expensive ones to miss. */}
        <p className="set-hint">Some changes restart the agent, as noted below.</p>
        <AgentCharterFields charter={charter} setCharter={setCharter} teamCharter={teamCharter}
          setTeamCharter={setTeamCharter} peerMail={peerMail} setPeerMail={setPeerMail}
          under={{ charter: staleKeys.includes('charter') ? <ChangedUnder value={node.charter ?? ''} /> : undefined,
            teamCharter: staleKeys.includes('teamCharter') ? <ChangedUnder value={node.team_charter ?? ''} /> : undefined }} />
          <StorageBlock slug={slug} node={node.id} kind="agent" active={tab === 'charter'} />
        </SettingsTabPanel>
        <SettingsTabPanel id="model" idBase={tabId} active={tab === 'model'}>
        <SetRow label="Model" hint="Choose its model; switching providers starts a new conversation."><select className="model-switch" aria-label="Model tier" title={modelChoiceTitle(model, unavailable(model))}
          value={model} onChange={(e) => {
            const next = e.target.value
            if (next === node.tier && node.pending_switch && providerOf(next) !== providerOf(model)) setAcct(node.account ?? '')
            else if (providerOf(next) !== providerOf(model)) setAcct(
              acct && ['claude', 'openai', 'google', 'muse'].includes(providerOf(next))
                ? primaryAccount(providerOf(next)) : '')
            setModel(next)
          }}>
          {([['Claude', TIERS], ['Codex', CODEX_TIERS],
             ['Antigravity', ANTIGRAVITY_TIERS],
             ['Muse', MUSE_TIERS],
             // the OpenRouter favorites, from the registry the payload fills
             // (preserving this node's own tier if it was since deselected — w76fba70b)
             ['OpenRouter', openrouterTierIds(node.tier)],
             // the models offered on the user's own servers (same keep rule)
             ['Language model servers', langserverTierIds(node.tier)]] as const)
            // the dearest seat first within a provider; the OpenRouter and
            // language model server registries keep the order they arrive in
            .map(([label, fam]) => [label, shownTiers(
              label === 'Antigravity'
                ? orderAntigravityTiers(fam, tierSeat, 'desc')
                : label === 'OpenRouter' || label === 'Language model servers'
                  ? fam : bySeatDesc(fam, tierSeat))] as const)
            .filter(([, fam]) => fam.length > 0)
            .map(([label, fam]) => (
              <optgroup key={label} label={label}>
                {fam.map(modelOption)}
              </optgroup>
            ))}
        </select></SetRow>

        {(versions.length > 1 || lostPin) && (
          <>
            <SetRow label="Model version" hint={lostPin ? `${node.model_version_note}. The choice is kept: it applies again when the version is back in the model list.`
              : 'Choose a specific version or use the latest.'}><select value={versions.includes(modelVersion) || lostPin ? modelVersion : ''}
              onChange={(e) => setModelVersion(e.target.value)}>
              {lostPin && <option value={modelVersion}>{`${modelVersion} (not in the list)`}</option>}
              <option value="">{blankVersionLabel(model)}</option>
              {versions.map((v) => (
                <option key={v} value={v}>{`${tierLabel(model)} ${v}`}</option>
              ))}
            </select></SetRow>
          </>
        )}


        {harnessRow?.lane && <AgentHarnessRow row={harnessRow} value={harness}
          onChange={(value) => setEdit((old) => ({ ...old, harness: value }))} />}
        {isGoogleModel && <AgentAntigravityTransportRow tier={model} appTransport={appAgyTransport}
          value={agyTransport} saved={node.antigravity_transport ?? ''}
          onChange={(value) => setEdit((old) => ({ ...old, agyTransport: value }))} />}

        <SetRow label="Thinking effort" hint="Choose how much effort the model spends reasoning."><EffortBar value={effort} level={tree.default_effort || tree.effort_default || 'high'}
          levels={museModel ? museEffortLevels(model, museVersion, levelsAcct) : seatEffortLevels(tree.slug, model, versions.includes(modelVersion) ? modelVersion : null, nextHarness)}
          own={ownEffort(tree.slug, model, nextHarness)} inheritLabel="Organization default" title={EFFORT_CHANGE_HELP} onSet={setEffort} /></SetRow>
        {supportsFastMode && <SetToggle label="Fast mode" checked={fastMode}
          hint={FAST_MODE_HELP} onChange={setFastMode} />}

        {/* Primary is selectable even if no registry row exists. */}
        {['claude', 'openai', 'google', 'muse'].includes(providerOf(model)) && (
          <>
        <SetRow label="Account" hint={node.account?.startsWith('missing:')
          ? `The saved account is missing: ${node.account}.`
          : usageLimitFrozen
            ? 'This agent is frozen on a usage limit. Switching to an eligible account releases the freeze, resumes its held work, and starts a new prompt-cache namespace.'
            : 'Choose the account this agent uses.'}><AccountSelect rows={acctRows} provider={providerOf(model)} value={acct}
              host={hostIdentity} onChange={value => { setAccountPicked(true); setAcct(value) }}
              eligible={museModel ? museEligible : undefined}
              ineligibleNote={museModel ? `does not offer ${tierLabel(model)}${museVersion ? ' ' + museVersion : ''}` : undefined} /></SetRow>
        {museWhy && <p className="set-hint muse-unoffered" role="note">{museWhy}; choose a Muse login that offers it.</p>}
          </>
        )}
        <AccountFallbackField provider={providerOf(model)} value={accountFallback} defaultOn={tree.account_fallback_default}
          onChange={value => setEdit(old => ({ ...old, accountFallback: value }))} />
        <FreshConversationFields mode={accMode} setMode={setAccMode} occ={accOcc} setOcc={setAccOcc} />

        {initInfo && (
          <>
            <SetBlock label="Current session" hint="The model and tools reported by the running agent.">
            <div className="initblock dim">
              <div>Model {initInfo.model ?? '?'} · {initInfo.permissionMode ?? '?'}
                {' · '}{initInfo.tools ?? '?'} tools</div>
              {(initInfo.mcp_servers ?? []).map((s) => (
                <div key={s.name}>
                  <span className={'mcpdot ' + (s.status === 'connected'
                    ? 'ok' : 'bad')} /> {s.name} · {s.status}
                </div>))}
            </div>
          </SetBlock>
          </>
        )}
        {/* D-234: the queue is visible where the switch is made, with its one
            control — cancel — which is the same op asked with the current
            tier (the ledger's cancel door). An unchanged save does NOT cancel:
            saving scope must never silently withdraw a switch. */}
        {node.pending_switch && (
          <SetRow label="Pending model change" hint={`Switch to ${tierLabel(node.pending_switch.tier)} when the current turn ends.`}>
            <button
              onClick={() => op({ op: 'switch_model', node: node.id,
                tier: node.tier ?? '' })
                .then((r) => toast(r.warnings ?? [])).catch(() => {})}>
              Cancel change</button>
          </SetRow>
        )}
        </SettingsTabPanel>
        <SettingsTabPanel id="scope" idBase={tabId} active={tab === 'scope'}>
        {node.state === 'live' && node.id !== USER && !node.isBearerOf &&
          <CreditGrant key={`${node.id}:${node.generation}`} node={node} map={map} tree={tree} op={op} />}
        <SetRow label="Visible agents" hint={VISIBLE_AGENTS_HINT}><select value={vis} onChange={(e) => setVis(e.target.value)}>
          {VIS_OPTIONS.map(([v, label]) => <option key={v} value={v}>{label}</option>)}
        </select></SetRow>

        {/* user ruling 2026-08-07: writing the machine's GLOBAL skills is
            gated above every allow-rule and hook — only bypassPermissions
            clears it, so the mode had to become settable per node. It was
            reachable by API alone before this; agents still cannot set it
            (orgtree_retool does not expose it), so raising one is the
            user's act. */}
        <SetRow label="File and command access" hint={FILE_ACCESS_HINT}><select value={pm} onChange={(e) => setPm(e.target.value)}>
          {PERMISSION_OPTIONS.map(([value, label]) => <option key={value} value={value}>{label}</option>)}
        </select></SetRow>

        {showDesktopSession && <SetRow label="Desktop session" hint={sessionHint}><select aria-label="Desktop session" value={sess} onChange={(e) => setSess(e.target.value)}>
          {sessionOptions(sess).map(([value, label]) => <option key={value} value={value}>{label}</option>)}
        </select></SetRow>}

        <SetBlock label="Folders" hint={FOLDERS_HINT}><div className="dirlist">
          {dirs.map((d, i) => (
            <div className="dirrow" key={d.path}>
              <span className="chip mono grow" data-streamer-field="path">{d.path}</span>
              <button type="button" className={'modebtn ' + d.mode}
                title="Toggle read/write vs read-only"
                onClick={() => setDirs(dirs.map((x, j) =>
                  j === i ? { ...x, mode: x.mode === 'rw' ? 'ro' : 'rw' } : x))}>
                {d.mode === 'rw' ? 'RW' : 'RO'}
              </button>
              <button type="button" className="iconbtn" title="Revoke"
                onClick={() => setDirs(dirs.filter((_, j) => j !== i))}><CloseIcon fontSize="inherit" /></button>
            </div>
          ))}
          {addable.length > 0 && (
            <div className="dirrow">
              <select value="" onChange={(e) => {
                const pd = addable.find((x) => x.path === e.target.value)
                if (pd) setDirs([...dirs, { ...pd }])
              }}>
                <option value="" disabled>+ grant a folder the {parentNode ? 'superior holds' : 'org holds'}…</option>
                {addable.map((pd) => <option key={pd.path} value={pd.path}>{pd.path} ({pd.mode})</option>)}
              </select>
            </div>
          )}
          {/* ⚠ this used to be gated on (!parent || parent === USER) — a free
              path could only be typed for a TOP-LEVEL node, because a deeper
              grant had to fit the parent. D-106 removed that constraint from
              the ledger (the chain is raised instead of the grant refused),
              and the user asked for new DIRECTORIES specifically, so the
              control has to be able to express it at any depth. */}
          <div className="dirrow">
              <input type="text" data-streamer-field="path" placeholder="Add a folder path"
              value={newPath} onChange={(e) => setNewPath(e.target.value)} />
            <button type="button" className="iconbtn" title="Browse for a folder"
              onClick={() => pickFolder(newPath).then((r) => {
                if (r.path) setDirs([...dirs, { path: r.path, mode: 'rw' }])
              }).catch(() => {})}><FolderIcon fontSize="inherit" /></button>
            <button type="button" className="addrow" onClick={() => {
              if (newPath.trim()) { setDirs([...dirs, { path: newPath.trim(), mode: 'rw' }]); setNewPath('') }
            }}>Add</button>
          </div>
        </div>

        </SetBlock>
        </SettingsTabPanel>
        <SettingsTabPanel id="tools" idBase={tabId} active={tab === 'tools'}>
        <AgentNativeTools switches={switches}
          harness={node.native_tool_harness ?? providerOf(model)} />

        <SetGroup title="MCP servers">
        <McpRefresh onRead={(names, details) => { setServers(names); setMcpDetails(details) }} />
        <p className="set-hint">{MCP_SERVERS_HINT} Changes restart this agent.</p>
        <McpSwitches switches={switches} servers={servers} details={mcpDetails} />
        </SetGroup>

        </SettingsTabPanel>
        <SettingsTabPanel id="usage" idBase={tabId} active={tab === 'usage'}
          className="app-settings-panel agent-history-tab">
          {tab === 'usage' && <AgentUsageView slug={slug} nid={node.id} nodeKind="agent"
            refreshKey={`${node.turns?.length ?? 0}:${node.turns?.at(-1)?.at ?? ''}:${node.cost_usd ?? 0}`} />}
        </SettingsTabPanel>
        {hasHistory && <SettingsTabPanel id="history" idBase={tabId} active={tab === 'history'}
          className="app-settings-panel agent-history-tab">
          <AgentDirectoryProvider value={{
            resolve: id => {
              const agent = map.get(id)
              return agent ? { tier: agent.tier } : undefined
            },
            onFocus: onFocusAgent,
            destination: node.id,
          }}>
            <AgentHistoryView slug={slug} nid={node.id} refs={refs} history={history} />
          </AgentDirectoryProvider>
        </SettingsTabPanel>}
        <SettingsTabPanel id="states" idBase={tabId} active={tab === 'states'}
          className="app-settings-panel agent-history-tab">
          {tab === 'states' && <AgentStatesView slug={slug} nid={node.id} provider={providerOf(node.tier ?? '')} liveState={liveRecordedState(node)} created={node.created} />}
        </SettingsTabPanel>
        {(tab === 'scope' || tab === 'tools') && <CascadeWarning cascade={cascade} target={node.id} />}
        {/* the other tabs: no banner, but Save must still say it */}
        {cascade.length > 0 && tab !== 'scope' && tab !== 'tools' && (
          <div className="cascade-note" title={cascade.map((c) =>
            `${c.id} gains ${c.gains.join(', ')}`).join('\n')}>
            ⚠ Save also raises <b>{cascade.map((c) => c.id).join(', ')}</b> (see Scope / Tools).
          </div>
        )}
        {/* C5: what changed underneath while it was being edited here. The two texts say so under
            themselves (AgentCharterFields); the other settings are named in one line. */}
        {!conflict && staleKeys.some((k) => k !== 'charter' && k !== 'teamCharter') && (
          <div className="save-conflict-under" role="status">{CHANGED_WHILE_EDITING} Save will say what is stored now.</div>
        )}
        {conflict ? <ConflictNotice sentence={conflictSentence(conflict, agentFieldWords)} busy={saving}
          theirs={theirTexts} onUseTheirs={theirTexts.length ? useTheirs : undefined}
          onSaveMine={() => { const over = Object.fromEntries(conflict.fields.map((f) => [f.field, f.stored])); setConflict(null); doSave(over) }}
          onCancel={() => setConflict(null)} /> : (
        <div className="row">
          <button className="primary" disabled={saving} onClick={() =>
            // D-196 (user ruling 2026-08-29, "ask me to confirm first"): a
            // switch that CROSSES PROVIDERS asks before it does anything. The
            // whole save is gated, not just the switch_model call — cancelling
            // must leave the agent exactly as it was, and a half-applied save
            // (scope written, model refused) would be worse than no dialog.
            // A within-provider switch stays a plain one-click save.
            (asksFirst ? setAsking('crossprovider') : doSave())}>{saving ? 'Saving...' : 'Save'}</button>
          <button onClick={close}>Cancel</button>
        </div>)}
      {/* every confirmation this panel raises is portaled out of it: nested in
          a pinned panel they would be trapped in its stacking context — see
          ModalOverPins */}
      {asking && <ModalOverPins>
      {asking === 'crossprovider' && (
        <ConfirmModal
          title={midTurn
            ? `Queue ${node.id}'s switch to ${tierLabel(model)}?`
            : `Move ${node.id} from ${PROVIDER_LABEL[providerOf(node.tier ?? '')]} to ${PROVIDER_LABEL[providerOf(model)]}?`}
          // names what is SPENT and what SURVIVES. Only naming the loss reads
          // as more destructive than it is, and someone would avoid a switch
          // they should make. D-234: a busy node's dialog leads with the
          // QUEUE — nothing changes until this turn ends — and names the
          // escape hatch, because the user's stated way to get an immediate
          // switch is to interrupt first; there is no separate control.
          body={(midTurn
            ? `${node.id} is MID-TURN. A model switch asked for mid-turn is QUEUED, not applied: nothing changes until this turn ends, then ${tierLabel(model)} applies from its next turn. To switch it now, interrupt the turn first (⏸ on its desk), then save.${crossProvider ? ' ' : ''}`
            : '')
            + (crossProvider
              ? `${node.id} is running on ${PROVIDER_LABEL[providerOf(node.tier ?? '')]} and ${tierLabel(model)} runs on ${PROVIDER_LABEL[providerOf(model)]}. Its conversation CANNOT move between providers, so ${midTurn ? 'when the switch applies it' : 'it'} will be reset from its next turn and it will not remember this conversation. The conversation is not lost: its current self is archived in place as the knowledge bearer ${node.id}@${node.generation ?? 0} — readable from the lineage panel, and rehireable there on ${PROVIDER_LABEL[providerOf(node.tier ?? '')]} to consult it. Its scratch files, breadcrumbs.md and mail all survive, and it is told to read them to pick up where it left off.`
              : '')}
          confirmLabel={midTurn
            ? `Queue the switch to ${tierLabel(model)}`
            : `Switch to ${tierLabel(model)} and reset the conversation`}
          onConfirm={() => doSave()}
          close={() => setAsking(null)} />
      )}
      {asking === 'retire' && (
        <ConfirmModal title={`Retire ${node.id}?`}
          body={`It stops working and frees ${fmtCredits((node.seat ?? 0) + (node.grant ?? 0))} credit(s) back to its superior. Its context is KEPT — rehire brings it back as it was, without its temp folder, which is deleted.`}
          confirmLabel="Retire"
          onConfirm={() => op({ op: 'retire', node: node.id })
            .then(r => { if (r.history_entry) toast([`${node.id} retired`], historyUndo(slug, r)); close() }).catch(() => {})}
          close={() => setAsking(null)} />
      )}
      {asking === 'dissolve' && (
        <ConfirmModal title={`Dissolve ${node.id}?`}
          body="Its entire suborganization is retired with it. Context is kept; rehire brings nodes back. Their temp folders are deleted."
          confirmLabel="Dissolve"
          onConfirm={() => op({ op: 'dissolve', node: node.id }).then(close).catch(() => {})}
          close={() => setAsking(null)} />
      )}
      {asking === 'rescind' && (
        <ConfirmModal title={`Rescind ${node.id}?`}
          body={`Retired (subtree included), AND its superior's grant shrinks by the ${fmtCredits((node.seat ?? 0) + (node.grant ?? 0))}-credit stake — the freed headroom does not return. Rehiring this seat later needs new capacity granted from above. Context is kept.`}
          confirmLabel="Rescind"
          onConfirm={() => op({ op: 'rescind', node: node.id })
            .then(close).catch(() => {})}
          close={() => setAsking(null)} />
      )}
      {asking === 'delete' && <DeleteNodeConfirm node={node} tree={tree} slug={slug}
        onConfirm={() => op({ op: 'delete', node: node.id }).then(close).catch(() => {})}
        close={() => setAsking(null)} />}
      </ModalOverPins>}
    </PinFrame>
  )
}
/** Destructive confirmation needs the complete subtree count. The explicit
 * dialog owns this full read; it never replaces or caches the canvas graph. */
export function DeleteNodeConfirm({ node, tree, slug, onConfirm, close }: {
  node: CanvasNode; tree: TreePayload; slug: string; onConfirm: () => void; close: () => void
}) {
  const identity = JSON.stringify([slug, node.id, node.generation, tree.foreground?.catalog_revision])
  const [attempt, setAttempt] = useState(0)
  const [answer, setAnswer] = useState<{ identity: string; count?: number; gens?: number; error?: string } | null>(null)
  useEffect(() => {
    if (!tree.foreground) return
    let current = true
    setAnswer(null)
    getCompleteTree(slug).then(full => {
      if (!current) return
      const stack = [...full.roots]
      let found: typeof full.roots[number] | undefined
      while (stack.length) {
        const next = stack.pop()!
        if (next.id === node.id) { found = next; break }
        // Lineage rows are identity summaries, not complete deletion scopes.
        // Only an actual org-tree node can authorize this dialog.
        stack.push(...next.children)
      }
      if (!found || found.generation !== node.generation) {
        throw new Error('This agent changed or is no longer available. Close this dialog and open it again.')
      }
      setAnswer({ identity, count: descendantCount(found), gens: lineageCount(found) })
    }).catch(error => {
      if (current) setAnswer({ identity, error: error instanceof Error ? error.message : 'Could not read the full subtree.' })
    })
    return () => { current = false }
  }, [identity, attempt, Boolean(tree.foreground)])
  const resolved: { count?: number; gens?: number; error?: string } | null =
    tree.foreground ? answer?.identity === identity ? answer : null
    : { count: descendantCount(node), gens: lineageCount(node) }
  useEsc(close, !resolved || !!resolved.error)
  if (!resolved || resolved.error) return <div className="overlay" onClick={close}>
    <div className="settings content-height" role="dialog" aria-label="Read deletion scope"
      onClick={event => event.stopPropagation()}>
      <div role={resolved?.error ? 'alert' : 'status'}>{resolved?.error ?? 'Loading full deletion scope…'}</div>
      <div className="row"><button onClick={close}>Cancel</button>
        {resolved?.error && <button onClick={() => setAttempt(value => value + 1)}>Retry</button>}</div>
    </div>
  </div>
  return <ConfirmModal title={`Permanently delete ${node.id}?`}
    body={'Erased from the organization — seats, records, mail and lineage'
      + (resolved.count ? `, plus ${resolved.count} descendant(s)` : '')
      + (resolved.gens ? ` and ${resolved.gens} prior generation(s)` : '')
      + '. Session transcripts remain on disk. This cannot be undone.'}
    confirmLabel="Delete permanently" onConfirm={onConfirm} close={close} />
}

type DescendantTree = { children: readonly DescendantTree[] }
function descendantCount(node: DescendantTree): number {
  return node.children.reduce((count, child) => count + 1 + descendantCount(child), 0)
}

// the RETIRED-PILE menu (user spec): pick which retiree sits in front — the
// front card is the one you zoom in on, message, read and can rehire; the
// rest wait stacked beneath it. The current front is highlighted.
interface PilePickerProps {
  org?: string
  reports?: boolean
  pile: Pile
  map: Map<string, CanvasNode>
  onPick: (nid: string) => void
  close: () => void
  /** optional: the delete-all row only renders when an op channel exists */
  op?: OpFn
  toast?: ToastFn
  /** No row action may use a partially loaded retired cohort. */
  ready?: boolean
}

export function PilePicker({ pile, map, onPick, close, op, toast, ready = true, org, reports = false }: PilePickerProps) {
  useEsc(close)
  const crowd = pile.kind === 'c'
  const paged = !crowd && !!org
  const pages = useRetiredPages(org, pile.parent === USER ? '' : pile.parent, paged, reports)
  // a page too short to scroll reads on (loadmore.ts useCheckWhenShort; USER 2026-12-04 "check that this isnt broken anywhere else")
  const pileRows = useRef<HTMLDivElement>(null)
  const pageOn = (el: HTMLElement) => { if (el.clientHeight > 0 && el.scrollHeight - el.scrollTop - el.clientHeight < 160) pages.loadMore() }
  useCheckWhenShort(pileRows, paged && pages.next && !pages.error ? `${pages.next}:${pages.rows.length}` : null, pageOn)
  const rowMap = paged ? new Map(pages.rows.map(n => [n.id, n])) : map
  const rowIds = paged ? pages.rows.map(n => n.id) : ready ? pileOrder(pile.list, map) : []
  const total = pile.total ?? pile.list.length
  // A page or search result cannot establish the kind of the whole pile.
  // Use a complete unfiltered cohort only; never fetch history just to label it.
  const cohort = paged && !pages.query.trim() && !pages.busy && !pages.error
    && !pages.next && pages.rows.length === total ? pages.rows
    : ready && pile.list.length === total && pile.list.every(id => map.has(id))
      ? pile.list.map(id => map.get(id)!) : []
  const countKind = crowd ? 'agents'
    : cohort.length && cohort.every(n => nodeTierOf(n) === 'project') ? 'projects'
    : cohort.length && cohort.every(n => nodeTierOf(n) !== 'project') ? 'agents'
    : 'retirees'
  const [asking, setAsking] = useState(false)
  const [wiping, setWiping] = useState(false)
  useEffect(() => { if (!ready) setAsking(false) }, [ready])
  // "delete all" (user spec 2026-07-31): clear the whole retired pile at
  // once — permanent, so it sits behind the same confirm as any delete.
  // Sequential ops; each failure is already toasted by op(), the summary
  // counts what actually went through.
  const wipeAll = async () => {
    if ((!paged && !ready) || wiping) return
    setWiping(true)
    let ok = 0
    let attempted = 0
    const remove = async (id: string) => {
      attempted++
      try { await op!({ op: 'delete', node: id }); ok++ } catch { /* op toasted it */ }
    }
    try {
      if (paged) {
        // Explicit delete-all visits bounded pages only after confirmation,
        // ignoring the search. Never silently delete just the loaded matches.
        let cursor = ''
        do {
          const page = await getRetiredPage(org!, pile.parent === USER ? '' : pile.parent, '', cursor, reports)
          for (const n of page.agents) await remove(n.id)
          cursor = page.next_cursor ?? ''
        } while (cursor)
      } else for (const id of pile.list) await remove(id)
    } catch (e) {
      toast?.([`error: ${(e as Error).message}; ${ok} agents deleted before the list read failed`])
      setWiping(false); setAsking(false); return
    }
    toast?.([`${ok} of ${attempted} archived agent(s) permanently deleted`])
    close()
  }
  return (
    <ModalOverPins><div className="overlay" onClick={close} onPointerDown={(e) => e.stopPropagation()}>
      <div className="settings content-height pile-picker" onClick={(e) => e.stopPropagation()}>
        <h3><LayersIcon fontSize="inherit" /> {crowd ? 'Team stack' : 'Retired pile'}
          <span className="dim"> · {total} {countKind}</span></h3>
        <div className="hint">
          {crowd
            ? 'A wide team stacks its leaf agents into one place. The one in '
              + 'front is the one you zoom in on and message; the rest keep '
              + 'working beneath. Pick one to bring it forward.'
            : 'The retiree in front is the one you zoom in on, read, message '
              + 'and can rehire; the rest wait beneath. Pick one to bring it '
              + 'forward.'}
        </div>
        {/* rows run MOST RECENTLY TOUCHED FIRST (user request 2026-08-27) —
            `pileOrder`, which also carries why "touched" means the last turn
            rather than the retire time. The pile's own stack order is
            untouched: this is the list, not the deck. */}
        {paged && <input type="search" className="pile-search" aria-label="Search retired agents" placeholder="Search by name…"
          maxLength={128} value={pages.query} disabled={wiping} onChange={e => pages.setQuery(e.target.value)} />}
        <div className={paged ? 'pile-rows' : 'pile-local-rows'} key={paged ? pages.query : 'local'} ref={pileRows} onScroll={e => pageOn(e.currentTarget)}>
        {(!paged && !ready) && <div role="status" className="hint">Loading retired agents…</div>}
        {rowIds.map((id) => {
          const n = rowMap.get(id)
          if (!n) return null
          // the same TurnStat the card badge reads. Absent when the agent
          // never took a turn, and then the row says nothing at all rather
          // than "never" — FR-23's rule, kept so the two surfaces match.
          const lastTurn = n.turns?.[n.turns.length - 1]
          return (
            <button key={id} data-copy-agent-name={id} {...agentNavProps(id)} className={'pile-row' + (id === pile.front ? ' on' : '')}
              disabled={wiping} onClick={() => onPick(id)}>
              {nodeTierOf(n) === 'project'
                ? <TierChip tier="project" agentName={n.id} />
                : <span className={'tier letter-chip t-' + n.tier} {...agentTooltipProps(n.id, true)}>{TIER_LETTER[n.tier!] ?? '?'}</span>}
              <span className="pile-name">{id}</span>
              {n.bearer_state && <span className="badge dim">{n.bearer_state}</span>}
              {n.busy && <span className="badge">{stateLabel('active')}</span>}
              {n.state === 'unrecoverable' && <span className="badge dim">unrecoverable</span>}
              {(n.mail_pending ?? 0) > 0 &&
                <span className={'badge free prov-' + providerOf(n.tier ?? '')}>
                  {n.mail_pending} mail</span>}
              {id === pile.front && <span className="badge free">in front</span>}
              {lastTurn && (
                <span className="badge dim pile-ago" title={turnEndedTitle(lastTurn)} aria-label={turnEndedTitle(lastTurn)}>
                  {fmtAge(lastTurn.at)} ago</span>
              )}
            </button>
          )
        })}
        {paged && pages.busy && <div role="status" className="hint">Loading retired agents…</div>}
        {paged && pages.error && <div role="alert" className="hint">{pages.error} <button onClick={pages.retry}>retry</button></div>}
        {paged && !pages.busy && !pages.error && !rowIds.length && <div className="hint">{pages.query.trim() ? 'No retired agents match this name.' : 'No retired agents here.'}</div>}
        {paged && pages.next && !pages.busy && !pages.error && <button className="pile-more" onClick={pages.loadMore}>load more</button>}
        </div>
        {(ready || paged) && !crowd && op && (
          <div className="row">
            <span className="spacer" />
            <button className="danger" disabled={wiping} onClick={() => setAsking(true)}>
              <DeleteIcon fontSize="inherit" /> {wiping ? 'deleting…' : `delete all ${total}`}
            </button>
          </div>
        )}
        {(ready || paged) && asking && (
          <ConfirmModal
            title={`permanently delete all ${total} archived agents?`}
            body="Every agent in this pile is removed for good, along with each one's knowledge-bearer lineage — no rehire, no consulting, records erased from the org. Transcript files on disk are kept. This cannot be undone."
            confirmLabel="delete all"
            onConfirm={wipeAll}
            close={() => setAsking(false)} />
        )}
      </div>
    </div></ModalOverPins>
  )
}

function AgentCharterFields({ charter, setCharter, teamCharter, setTeamCharter, peerMail, setPeerMail, under }: {
  charter: string; setCharter?: (value: string) => void; teamCharter: string; setTeamCharter: (value: string) => void
  peerMail: boolean; setPeerMail: (value: boolean) => void
  /** what a text shows under itself (the line that says it changed while it was being edited) */
  under?: { charter?: ReactNode; teamCharter?: ReactNode }
}) { return <>
        <SetBlock label="Instructions" hint="What this agent should do; changes restart its process."><textarea rows={10} className="charterbox" value={charter}
          disabled={!setCharter} onChange={(e) => setCharter?.(e.target.value)} />{under?.charter}</SetBlock>
        <SetBlock label="Team instructions" hint="Shared instructions for this agent and its team; changes restart their processes."><textarea rows={10} className="charterbox" value={teamCharter}
          onChange={(e) => setTeamCharter(e.target.value)} />{under?.teamCharter}</SetBlock>
        <SetToggle label="Subordinates may message each other"
          checked={peerMail} onChange={setPeerMail}
          hint="Off requires an audience between this manager's direct agents and hides their peer connector lines. Changes apply immediately." />
</> }

function AccountFallbackField({ provider, value, defaultOn, onChange }: {
  provider: string; value: string; defaultOn?: boolean; onChange: (value: string) => void
}) { return <>
        <SetRow label="Switch accounts when limited" hint={!['claude', 'openai', 'muse'].includes(provider) ? 'This provider does not support automatic account switching.' : provider === 'openai' ? 'Use another account when limited; switching Codex accounts starts a new conversation.' : provider === 'muse' ? 'Use another Muse account that offers this model and has room when limited; it continues on a new Muse session.' : 'Use another account with room when this one reaches its limit.'}><select aria-label="Automatic account fallback" value={value}
          disabled={!['claude', 'openai', 'muse'].includes(provider)}
          onChange={(e) => onChange(e.target.value)}>
          <option value="">Org default ({defaultOn ? 'on' : 'off'})</option>
          <option value="on">On</option>
          <option value="off">Off</option>
        </select></SetRow>

</> }

function FreshConversationFields({ mode, setMode, occ, setOcc }: {
  mode: string; setMode: (value: string) => void; occ: number | string; setOcc: (value: string) => void
}) { return <>
        <SetRow label="Start fresh when needed" field="cheap-compact" hint="Start a new conversation with a summary when reusing the old one would cost more."><select value={mode} onChange={(e) => setMode(e.target.value)}>
          <option value="">Organization default</option>
          <option value="on">On</option>
          <option value="off">Off</option>
        </select></SetRow>
        {mode === 'on' && <SetRow label="Conversation size" hint="Start fresh once the conversation reaches this share of its limit."><label><input type="number" min="5" max="95" step="5"
 value={occ}
            onChange={(e) => setOcc(e.target.value)} />%</label></SetRow>}

</> }

function AgentNativeTools<T extends Partial<ToolGrant> & { mcp: string[] }>({ switches, harness }: {
  switches: ToolSwitches<T>; harness: string
}) {
  const row = (key: ToolKey) => toolSwitch(switches, key)
  const replaced = row('orgtree_disabled')
  return <>
        <SetGroup title="Native tools">
        <p className="set-hint">{NATIVE_TOOLS_HINT}</p>
        {TOOL_LABELS.map(([k, label, hint]) => {
          const sw = row(k)
          return <SetToggle key={k} label={label} checked={sw.checked}
            hint={sw.missing ? `${hint} ${NOT_HELD_PERMISSION}` : hint} onChange={sw.onChange} />
        })}
        <NativeReplacementToggle checked={replaced.checked} missing={replaced.missing} harness={harness} onChange={replaced.onChange} />
        </SetGroup>

        <SetGroup title="Orgtree tools">
          <p className="set-hint">{ORGTREE_TOOLS_HINT}</p>
          <OrgtreeGroupToggles switches={row} />
        </SetGroup>

</> }

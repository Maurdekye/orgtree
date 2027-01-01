import { STRATEGIES as PORTABLE_STRATEGIES } from '../portable'
import { AccountRegistrySection, AddAccountDialog, useAccountRegistry } from './accountsregistry'
import type { AccountProvider } from './accountsregistry'
import { ThemeSetting } from '../themes'
import { CanvasBackgroundSetting } from './canvasbgsetting'
import { HireAutoFocusSetting, NewHirePositionSetting } from './hirepositionsetting'
import { EventHeadlineSetting } from './eventheadlinesetting'
import { ChangelogAfterUpdateSetting } from '../changelog'
import { setProjectBunchesOn, useProjectBunches, setProjectBunchRearrangeOn, useProjectBunchRearrange } from './projectbunchprefs'
import { DesktopSettings, DataLocationSetting, EngineStopSetting, RunAsAdministratorSetting } from './desktopsettings'
import { QuickStaffSetting } from './quickstaffsetting'
import { TurnLimitsSetting } from './turnlimitssetting'
import { LiveFeedGroup } from './livefeedsetting'
import { CharterDocumentsSetting, CharterTemplateDirsSetting } from './chartersettings'
import { TemplateDocumentsSetting } from './templates'
import { MailHubSettings } from './hosthub'
import { RemoteAccessSettings } from './remoteaccess'
import { BackupsSettings } from './backups'
import { useRemoteAccess } from '../remoteaccess'
import { LocalMcpSettings } from './localmcp'
import { useLocalMcp } from '../localmcp'
import { SettingsSearch, settingsSearchEscape } from './settingssearch'
import { AppInstructionsSetting } from './appinstructions'
import { useEffect, useRef, useState } from 'react'
import { useAppValue } from '../appfeed'
import { composerKeyHint, type EnterKeyBehavior } from '../composerkeys'
import { subscribeProviderLogin } from '../../../../../packages/contracts/provider-login-feed'
import { PROVIDER_THEME_PRESETS } from '../../../../../packages/contracts/visual-theme'
import type {
  AccountRegistryRow, AccountUsage, AntigravityTransport, ProviderInfo, ProvidersPayload, RuntimeSettingsPayload,
  TierStanding, ToastFn, UsageCredits, UsageLimit,
} from '../types'
import {
  getProviders, peekProviders, getRuntimeSettings, setEnterKeyBehavior, setWrapObjectMentions,
  setAntigravityClaudeEnabled, setAntigravityTransport,
  setIdleDocketRemindersEnabled, setBlockedDocketRemindersEnabled,
  setMaxConcurrentTurns,
  setProviderEnabled,
  setSuggestAgentFeedback, setProjectListenerWake, setCreditBubbleHire, setCreditBubbleAlloc, setExportStripSecrets, setImportShrinkStrategy, setVerboseLogging, setWaitForMcpToolsEnabled, setWarmingEnabled, setWorkingCheckupsEnabled,
  setApikeyFallbackEnabled, setSubscriptionInferenceEnabled,
} from '../api'
import { desktop } from '../desktop'
import { remoteSignInText, useRemoteHere } from '../remotehere'
import { copyToClipboard } from './contextmenu'
import { fmtStamp } from '../timefmt'
import type { LoginProvider, ProviderLoginStatus } from '../../../../../packages/contracts'
import {
  OPEN_APP_SETTINGS_EVENT, SetGroup, SetRow, SettingsTabPanel, SettingsTabs,
  SetToggle, ThisComputer, useSettingsTarget,
} from './settingskit'
import type { SettingsTab, SettingsTarget } from './settingskit'
import { setStreamerAuto, setStreamerCover, setStreamerMode, setStreamerType, useStreamerMode } from '../streamer'
import type { StreamerType } from '../../../../../packages/contracts/streamer'
import {
  setAttractIdleSeconds, setAttractMode, useAttractIdleSeconds, useAttractMode, validAttractIdle,
  setAttractRefuseQuestions, useAttractRefuseQuestions,
} from '../attract/pref'
import { OpenRouterSection } from './openrouter'
import { HarnessesSection } from './harnesses'
import { LanguageServerSection } from './langserver'
import { ShortcutsSettings } from './shortcutsettings'
import { ModalOverlapSettings, PinFrame } from './modalpin'
import { CanvasAnchorSettings } from './canvasanchor'
import { FitAroundPinsSetting } from './fitpins'
import {
  setAgentShortcutsOn, useAgentShortcuts, setPinSnapOn, usePinSnap, setJumpFoldOn, useJumpFold, setCrowdPilesOn, setDeskDpi, setHideRetiredOn, setShowLegacyModelsOn, setStartView, setStartZoomOn,
  legacyMark, optInLegacyDisplayNames, optInLegacyHidden, orderProviderTiers, providersWithAccounts, syncProviderRegistries, TIER_LETTER, tierLabel,
  setChartLayout, useAgyModelsRefresh, useCatalogStatus, useChartLayout, useCrowdPiles, useDeskDpi, useHideRetired, useShowLegacyModels, useStartView, useStartZoom,
} from './shared'
import { fmtWhen } from '../timefmt'
import type { StartView } from './shared'
import { AutorenewIcon, RemoteIcon } from '../icons'
import { AccessBadge } from './accessbadge'
import { AboutSection, StartupWindowsSetting, useAppVersion } from '../shell/general'
import { DefaultsForm } from '../shell/defaults'
import { setQuickChatPosition, useQuickChatPosition, type QuickChatPosition } from '../quickchat'
import { EngineDebugToggle } from './enginedebug'
import { EpicModeSwitch } from '../epic/EpicSwitch'
import { fablePipPercent, fablePipTitle, fableShareTitles, fableSharePercent, fableUnreachableFrom, fableUnreachableTitle, isFableWeekly } from './fablepip'
import {
  CLASSIC_MAILBOX_HINT, CLASSIC_MAILBOX_LABEL, OPEN_CHAT_ON_REPLY_HINT, OPEN_CHAT_ON_REPLY_LABEL,
  setClassicMailbox, setOpenChatOnReply, useClassicMailbox, useOpenChatOnReply,
} from '../mailboxpref'

// small local copies of the usage-modal label helpers (App.tsx owns the
// originals beside UsageModal; importing them here would cycle App ↔ panel)
const USAGE_LABEL: Record<string, string> = {
  session: 'session (5hr)',
  weekly_all: 'weekly (7 day)',
}
const usageLabel = (l: UsageLimit): string =>
  l.label || (l.kind === 'weekly_scoped' && l.model ? `weekly ${l.model}`
    : USAGE_LABEL[l.kind] ?? l.kind.replace(/_/g, ' ')
  )
const usageResets = (iso: string | null): string => {
  if (!iso) return ''
  const ms = new Date(iso).getTime() - Date.now()
  if (!Number.isFinite(ms)) return ''
  if (ms <= 0) return 'resets soon'
  const h = Math.floor(ms / 3600000)
  const m = Math.floor((ms % 3600000) / 60000)
  if (h >= 48) return `resets in ${Math.floor(h / 24)}d ${h % 24}h`
  return h > 0 ? `resets in ${h}h ${m}m` : `resets in ${m}m`
}
/** the wall-clock time a refresh lands, for the "until when" half of the key
 *  rows' standing view. The relative form above answers "how long"; on its own
 *  it is useless for planning past an hour or two, which is exactly the range
 *  a weekly limit sits in. Dated only when it is not today. */
const atClock = (iso: string | null): string => fmtWhen(iso)
const sevOf = (l: UsageLimit): '' | 'warn' | 'crit' => {
  const pct = Math.max(0, Math.min(100, l.percent ?? 0))
  return l.severity === 'critical' || pct >= 90 ? 'crit'
    : (l.severity && l.severity !== 'normal') || pct >= 75 ? 'warn' : ''
}

/** a key row's answer in place of percentages (user ruling 2026-08-25): the
 *  routing state this machine holds FOR THAT ACCOUNT — which models can still
 *  run on it, which are spent, and when the spent ones come back. It is the
 *  same `usage_refreshes` dict the router reads, so this view cannot describe
 *  a state a spawn would disagree with.
 *
 *  ⚠ WORD IT AS CAPACITY, NEVER AS ROUTING. "has capacity" is a fact about
 *  this account alone; where a tier actually RUNS is the gutter chips' job,
 *  and the two differ constantly — a fallback has capacity for opus the whole
 *  time opus is happily running on the primary above it. */
export function TierStandings({ tiers }: { tiers: TierStanding[] }) {
  // Gemini Pro only with "show legacy models" on, like every tier chooser
  useShowLegacyModels()
  return (
    <div className="acct-tiers">
      {tiers.filter((t) => !optInLegacyHidden(t.tier)).map((t) => (
        <div className="acct-tier-row" key={t.tier}>
          <span className={'tier letter-chip t-' + t.tier
            + (t.available ? '' : ' acct-chip-dim')}>
            {TIER_LETTER[t.tier] ?? t.tier.slice(0, 1).toUpperCase()}</span>
          <span className="acct-tier-name">{tierLabel(t.tier) + legacyMark(t.tier)}</span>
          {t.available
            ? <span className="acct-tier-ok">has capacity</span>
            : <span className="acct-tier-wait">
              {usageResets(t.refresh_at).replace('resets', 'refreshes')
                || 'refreshes soon'}
              {atClock(t.refresh_at)
                && <span className="dim"> · at {atClock(t.refresh_at)}</span>}
            </span>}
        </div>
      ))}
    </div>
  )
}

/** one account's bars — the same markup family as the header usage modal */
/** An API-key account's answer in the Usage panel: WHAT IT HAS COST, never a
 *  limit bar (user decision 2026-09-12). A metered key has no subscription
 *  window to report, so bars here could only ever read 0% — which would state
 *  "nothing spent" about the one account kind where spending is the whole
 *  fact. The figure is local metering, which IS authoritative for this row:
 *  an inference key cannot reach a billing endpoint (D-147), so nothing is
 *  being withheld in favour of a number we could have fetched. */
export function SpendTotal({ u }: { u: AccountUsage }) {
  const spend = u.spend
  const total = spend?.usd_total ?? 0
  const turns = spend?.turns ?? 0
  return <div className="acct-spend">
    <div className="acct-spend-total">
      <span className="acct-spend-amount">${total.toFixed(2)}</span>
      <span className="dim"> {u.currency ?? 'USD'} total</span>
      {u.enabled === false && <span className="badge" title={
        'This account is switched off: it is excluded from API-key fallback '
        + 'routing. What it already spent still counts.'}>off</span>}
    </div>
    {/* Zero turns and zero dollars are DIFFERENT statements — "never used"
        against "used and cost nothing measurable" — so the turn count is
        always shown rather than hidden when the total rounds to $0.00. */}
    <div className="dim">{turns === 0
      ? 'no turns billed to this key yet'
      : `${turns} turn${turns === 1 ? '' : 's'}`
        + (spend?.since ? ` since ${fmtStamp(spend.since)}` : '')}</div>
  </div>
}

/** "credits: 62,036" / "credits: 0.4" / "credits: $12.50" / "credits:
 *  unlimited", or null when there is nothing to show. Codex credits are
 *  TRUNCATED, never rounded up, so the line never claims more than the
 *  provider reported: whole credits from 1 up, and two significant digits
 *  below 1 — a reported 0.4 is a balance, and must not read as "0" (review
 *  review-sol F1). */
export function creditsText(c: UsageCredits | null | undefined): string | null {
  if (!c) return null
  if (c.unlimited) return 'credits: unlimited'
  const n = c.balance
  if (typeof n !== 'number' || !Number.isFinite(n) || n <= 0) return null
  if (c.unit === 'credits') {
    return 'credits: ' + (n >= 1
      ? Math.floor(n).toLocaleString('en-US')
      // `roundingMode` (ES2023) is supported by Electron's Chromium and Node,
      // but this repo's TypeScript lib does not declare it yet
      : n.toLocaleString('en-US', { maximumSignificantDigits: 2,
        roundingMode: 'trunc' } as Intl.NumberFormatOptions))
  }
  try {
    return 'credits: ' + new Intl.NumberFormat('en-US',
      { style: 'currency', currency: c.unit }).format(n)
  } catch {
    return `credits: ${n.toFixed(2)} ${c.unit}`
  }
}

/** One line under the account's heading, only when the provider reported
 *  credits (docket v3-usage-panel-show-extra-usage-credits-per-acco): a
 *  weekly window at 100% beside a large credit balance is not an exhausted
 *  account, and the bars alone made it look like one. */
function CreditsLine({ u }: { u: AccountUsage }) {
  const text = creditsText(u.credits)
  return text ? <div className="usage-credits">{text}</div> : null
}

export function UsageBars({ u }: { u: AccountUsage }) {
  // AN API-KEY ROW IS ANSWERED BEFORE ANY LIMIT BRANCH. It carries no tiers
  // and no limits, so falling through would render an empty card that looks
  // like a failed read rather than the settled fact that this kind of account
  // reports spend instead of windows.
  if (u.mode === 'apikey') return <SpendTotal u={u} />
  // A row that has a standing table shows THE TABLE AND NOTHING ELSE (user
  // ruling 2026-08-25): no note explaining why this row reads differently
  // from the primary's, and no footnote about the shared pool. The table
  // answers the question the button was clicked to ask; prose underneath it
  // was answering a question about our own implementation.
  if (u.tiers?.length) return <TierStandings tiers={u.tiers} />
  // ⚠ …but keep this branch. "CAN'T" AND "DIDN'T" MUST NOT LOOK ALIKE: a
  // setup-token key can never report usage (D-147), and rendering that as the
  // same dim line an outage produces invites the user to keep clicking a
  // button that will never do anything. `unsupported` is a settled fact, so
  // it reads as a note; an error is a condition that might clear, so it keeps
  // the warning styling. Unreachable for a key row today — `account_usage`
  // always sends `tiers` — this catches an account that is unsupported with
  // no standing to show, which would otherwise render as a blank modal.
  const prov = (u.provider ?? '').toLowerCase()
  const isGemini = ['antigravity', 'google', 'gemini'].includes(prov)
    || u.account === 'antigravity'
  const rawTier = u.tier ?? u.plan
  const tier = typeof rawTier === 'string' ? rawTier.trim() : ''
  const tierLine = isGemini && ['Google AI Plus', 'Google AI Pro', 'Google AI Ultra'].includes(tier)
    ? tier : null

  if (u.unsupported) {
    return <>
      {tierLine ? <div className="dim">{tierLine}</div> : null}
      <div className="acct-unsupported">{u.error
        ?? 'usage is not available for this kind of key'}</div>
    </>
  }
  const lims = u.limits ?? []
  const retained = !u.reauth_required && lims.length > 0
  if (!u.available && !retained) {
    return <>
      {tierLine ? <div className="dim">{tierLine}</div> : null}
      <CreditsLine u={u} />
      <div className="dim">{u.error ?? 'usage unavailable'}</div>
    </>
  }
  const staleOrFailed = !u.available || Boolean(u.error)
  // a retained reading whose window already reset is not current (below)
  const resetPassedOf = (l: UsageLimit) => Boolean(l.resets_at && Date.parse(l.resets_at) <= Date.now())
    && (staleOrFailed || (prov === 'muse' && l.percent == null))
  const knownOf = (l: UsageLimit) => l.percent != null && !resetPassedOf(l)
  // the Fable pip on the weekly (all models) bar (canvas/fablepip.ts): shown
  // only where both bars render, so it never outlives the readings it reads
  const fablePip = fablePipPercent(lims, knownOf)
  const fablePipText = fablePipTitle(fablePip)
  // past the pip, the Fable bar's unreachable end is red (same file)
  const fableRed = fableUnreachableFrom(lims, knownOf)
  const fableRedText = fableUnreachableTitle(fableRed)
  // the weekly bar's estimated Fable share, in a lighter shade (same file)
  const fableShare = fableSharePercent(lims, knownOf)
  const fableShareText = fableShare && fableShareTitles(fableShare)
  return (
    <>
      {/* A failed or rate-limited provider read retains last-good bars (whether
          available is true or false). Keep those numbers, but never hide the
          failure or cooldown status behind them. */}
      {u.error && <div className="usage-refresh-error" role="alert">
        {u.error.startsWith('usage updates paused') ? u.error : `refresh failed: ${u.error}`}
      </div>}
      {isGemini
        ? (tierLine ? <div className="dim">{tierLine}</div> : null)
        : (u.plan ? <div className="dim">{u.provider ?? 'Claude'} {u.plan}</div> : null)}
      <CreditsLine u={u} />
      {lims.map((l) => {
        // `percent: null` is a real state (UsageLimit's own type), not an
        // absent 0 — OpenRouter reports it for an uncapped key, where the
        // dollar figure rides `label` instead: a bar reading 0% would claim
        // nothing has been spent, which is exactly the fabrication the task
        // must not make. No bar, no badge; the label carries the fact.
        // If a retained reading's window reset time is already in the past,
        // show `reset; awaiting reading` instead of presenting the old
        // pre-reset percentage as current.
        const resetPassed = resetPassedOf(l)
        const known = knownOf(l)
        const pct = Math.max(0, Math.min(100, l.percent ?? 0))
        const sev = sevOf(l)
        return (
          <div className="usage-row"
            key={l.group + l.kind + (l.model ?? '') + (l.label ?? '')}>
            <div className="u-head">
              <span className="u-label">{usageLabel(l)}</span>
              <span className="u-reset">{resetPassed
                ? 'reset; awaiting reading' : usageResets(l.resets_at)}</span>
              {known && <span className={'u-pct' + (sev ? ' ' + sev : '')}>
                {Math.round(l.percent ?? 0)}%</span>}
            </div>
            {known && <div className="usage-track">
              <div className={'usage-fill' + (sev ? ' ' + sev : '')}
                style={{ width: pct + '%' }}
                title={l.kind === 'weekly_all' && fableShareText ? fableShareText.other : undefined} />
              {l.kind === 'weekly_all' && fableShare && fableShareText
                && <span className="usage-fable-share" style={{ width: fableShare.share + '%' }}
                  title={fableShareText.fable} aria-label={fableShareText.fable} role="img" />}
              {l.kind === 'weekly_all' && fablePip != null
                && <span className="usage-pip" style={{ left: fablePip + '%' }}
                  title={fablePipText} aria-label={fablePipText} role="img" />}
              {fableRed != null && isFableWeekly(l)
                && <span className="usage-unreachable"
                  style={{ left: fableRed + '%', width: (100 - fableRed) + '%' }}
                  title={fableRedText} aria-label={fableRedText} role="img" />}
            </div>}
          </div>
        )
      })}
      {!lims.length && <div className="dim">no limits reported</div>}
    </>
  )
}

type AppSettingsTab = 'about' | 'providers' | 'harnesses' | 'runtime' | 'backups' | 'mailhub' | 'remoteaccess' | 'otherprograms'
  | 'display' | 'streamer' | 'defaults' | 'developer' | 'shortcuts'
/** The tabs that hold only settings of this app on this computer. In a window of an
 *  organization on a remote engine they carry the badge "this computer"; the others show that
 *  engine's settings, with their few local groups marked one by one (`ThisComputer`). */
const LOCAL_APP_TABS: ReadonlySet<AppSettingsTab> = new Set(['streamer', 'mailhub', 'remoteaccess', 'otherprograms', 'shortcuts', 'about'])
// Strip order is the user's own list (2026-09-29): Providers, Runtime,
// Display, Default org settings, Mail hub, Developer, About. The panel OPENS
// on Providers, the first tab (user 2026-09-30), unless the caller asks for a
// tab (the queued-turn banner's link to Runtime) — see useState below.
// App-wide composer behavior lives in Display > Typing (user 2026-10-07).
const APP_TABS: SettingsTab<AppSettingsTab>[] = [
  { id: 'providers', label: 'Providers' },
  // every harness, installed or not, and how to install it (user
  // 2026-10-13); each harness selector's "Which harnesses are supported?"
  // opens it
  { id: 'harnesses', label: 'Harnesses' },
  { id: 'runtime', label: 'Runtime' },
  // the whole data folder, saved every night and brought back; not in a window of a remote engine,
  // whose backups are its own user's
  { id: 'backups', label: 'Backups' },
  { id: 'display', label: 'Display' },
  // Streaming (was "Streamer mode"; USER 2026-11-04 m7cc0b182821b): the streamer switch, OBS auto-detect, what it hides per type, and the attract group
  { id: 'streamer', label: 'Streaming' },
  // Default org settings USED TO BE ITS OWN WINDOW, opened from the sidebar
  // that v3 removes. It is app-wide — every new organization is born with
  // these values — so it belongs here rather than in one organization's
  // settings. The standalone window still exists and still opens; this is the
  // same fields (shell/defaults.tsx), not a copy.
  { id: 'defaults', label: 'Default org settings' },
  // one installation hosts at most one mail hub, so hosting it and granting
  // access to it are machine-wide settings — they used to sit inside a single
  // organization's Connections tab, which is where they did not belong
  { id: 'mailhub', label: 'Mail hub' },
  // what this computer lets other computers open, and where it listens for
  // them: app-wide like the mail hub (the switches are each organization's).
  // Only a desktop's own engine offers it; elsewhere the tab is not listed.
  { id: 'remoteaccess', label: 'Remote access' },
  // programs on this computer that may act as the user (Claude Code); offered
  // like Remote access, by a desktop's own engine alone
  { id: 'otherprograms', label: 'Other programs' },
  // tools for looking inside the running engine; nothing here changes behaviour
  { id: 'developer', label: 'Developer' },
  // a read-only list of every key Orgtree binds (user 2026-10-14: in Settings
  // only). Placed after the user's own list, before About, so that order is
  // unchanged.
  { id: 'shortcuts', label: 'Controls' },   // 'Keyboard shortcuts' until USER 2026-11-17 m0713cad4efde
  // About: what is actually running. The v3 shell removes the sidebar that
  // used to carry the version badge and the repository link, so this is their
  // home. It was "General" until 2026-09-29, when its one setting (the startup
  // choice) moved to Display → Startup as an ordinary dropdown.
  { id: 'about', label: 'About' },
]

function DeskTextSize() {
  const dpi = useDeskDpi()
  const apply = (v: number) => {
    const clamped = Math.min(2.5, Math.max(0.75,
      Math.round(v * 100) / 100))
    setDeskDpi(clamped)
  }
  return (
    <SetRow label="Desk text size"
      hint={'Scales agent desks, cards and canvas type. '
        + 'Panels like this one keep their own size.'}>
      <button aria-label="Smaller desk text" onClick={() => apply(dpi - 0.25)}
        disabled={dpi <= 0.75}>−</button>
      <span className="set-value" aria-live="polite">
        {Math.round(dpi * 100)}%</span>
      <button aria-label="Larger desk text" onClick={() => apply(dpi + 0.25)}
        disabled={dpi >= 2.5}>+</button>
      <button onClick={() => apply(1)} disabled={dpi === 1}>Reset</button>
    </SetRow>
  )
}

export function ProjectBunchSetting() {
  const on = useProjectBunches()
  return <SetToggle label="Bunch consecutive projects" checked={on}
    onChange={setProjectBunchesOn}
    hint="Pack direct project columns into a round, ordered bunch; splits and agents start separate bunches" />
}
export function ProjectBunchRearrangeSetting() {
  const on = useProjectBunchRearrange()
  return <SetToggle label="Rearrange projects in a bunch" checked={on}
    onChange={setProjectBunchRearrangeOn}
    hint="Drag within a bunch to change project order; off keeps ordinary subtree dragging" />
}

/** App menu › Modes, mirrored in Display (USER 2026-11-03 09:24:13Z
 *  m6164da08f4fa "also put the toggles in the display tab of app settings").
 *  Both places read and write the same native preference, so they always agree. */
/** Attract mode's quiet time, in whole seconds: 0 starts it as soon as there is
 *  no input (and again right after each canvas interaction), no maximum.
 *  The same number field as TurnLimitSetting: it commits on blur or Enter,
 *  and a value that is not a whole number of seconds from 0 up is flagged and
 *  never written. */
function AttractIdleSetting() {
  const live = useAttractIdleSeconds()
  const [draft, setDraft] = useState(String(live))
  useEffect(() => { setDraft(String(live)) }, [live])
  const n = Number(draft)
  const valid = draft.trim() !== '' && validAttractIdle(n)
  const commit = () => {
    if (!valid) return
    if (n !== live) void setAttractIdleSeconds(n)
  }
  return <SetRow label="Attract mode starts after" field="attractIdleSeconds"
    hint={'Seconds without any input (including in panels) before attract mode begins. '
      + 'Default 300. 0 starts it as soon as there is no input, and again right after '
      + 'each canvas interaction; turn the Attract mode switch off to stop it.'}>
    <input id="app-settings-attract-idle" type="number" min={0} step={1}
      aria-label="Attract mode starts after, in seconds" value={draft} aria-invalid={!valid}
      onChange={e => setDraft(e.target.value)} onBlur={commit}
      onKeyDown={e => { if (e.key === 'Enter') commit() }} />
    <span className="dim"> seconds</span>
  </SetRow>
}

/** Settings > Streaming (USER 2026-11-04 m7cc0b182821b "put all of these settings in the streamer mode tab, and rename it to just
 *  \"streaming\""): the streamer switch, OBS auto-detect, one switch per type it may hide, then the attract group. Keys and
 *  behaviour are unchanged; this is a move from Display > Modes (now gone). */
const STREAMER_SWITCHES: { type: StreamerType; label: string; hint: string }[] = [
  { type: 'paths', label: 'Local file paths', hint: 'Absolute paths on this computer, e.g. C:\Users\you\project or /home/you/notes. Off by default.' },
  { type: 'ips', label: 'IP addresses', hint: 'IPv4 and IPv6 addresses, e.g. 192.168.1.20 or 2001:db8::1.' },
  { type: 'emails', label: 'Email addresses', hint: 'Email addresses in text and the account email shown in the usage panel, e.g. you@example.com.' },
  { type: 'secrets', label: 'Secrets and keys', hint: 'API keys, bearer and OAuth tokens, passwords and private keys, e.g. api_key=sk-live-… or password=hunter2.' },
  { type: 'phones', label: 'Phone numbers', hint: 'International and grouped phone numbers, e.g. +1 (415) 555-0123.' },
  { type: 'tokenUrls', label: 'Token URLs', hint: 'Links that carry a credential: a token, key, signature or auth parameter, an invite or magic link, or user:pass@ in the address.' },
  { type: 'externals', label: 'External addresses', hint: 'Hub and organization addresses such as @net:name.id and @org:slug, and org-mailbox senders and recipients.' },
  { type: 'orgs', label: 'Other orgs', hint: 'The names of the other organizations on this installation, in text and in the org switcher. This org is always visible.' },
]
function StreamingSettings() {
  const streamer = useStreamerMode(), attract = useAttractMode(), refuse = useAttractRefuseQuestions()
  return (
    <>
      <SetGroup title="Streamer mode">
        <SetToggle label="Streamer mode" field="streamerMode" checked={streamer.enabled}
          onChange={v => { void setStreamerMode(v) }}
          hint="Blurs the types of private information chosen below while you share your screen. Copying, links and agents still use the originals." />
        {desktop() && <SetToggle label="Turn on automatically while OBS is running" field="streamerAuto" checked={streamer.autoSetting}
          onChange={v => { void setStreamerAuto(v) }}
          hint="Turns Streamer mode on when OBS, Streamlabs or XSplit starts and off again when the last one closes, unless you had it on yourself. Turning it off by hand while one runs keeps it off until it restarts." />}
      </SetGroup>
      <SetGroup title="What Streamer mode hides" note=" · agent, project, account and model names, timestamps and commit ids are never hidden">
        {STREAMER_SWITCHES.map(sw => (
          <SetToggle key={sw.type} label={sw.label} field={'streamer-' + sw.type} checked={streamer.types[sw.type]}
            onChange={v => { void setStreamerType(sw.type, v) }} hint={sw.hint} />
        ))}
        <SetToggle label="Cover HTML apps, HTML presentations and video" field="streamerCover" checked={streamer.cover}
          onChange={v => { void setStreamerCover(v) }}
          hint="These cannot be searched for the types above, so while Streamer mode is on they sit behind a Hidden in Streamer mode cover you can dismiss per surface." />
      </SetGroup>
      <SetGroup title="Attract mode">
        <SetToggle label="Attract mode" field="attractMode" checked={attract}
          onChange={v => { void setAttractMode(v) }}
          hint="After the quiet time below, an organization window shows its own new activity by itself. Interacting with the canvas stops it." />
        <AttractIdleSetting />
        <SetToggle label="Refuse questions to the user while attract mode runs" field="attractRefuseQuestions" checked={refuse}
          onChange={v => { void setAttractRefuseQuestions(v) }}
          hint="While attract mode runs in any window, new questions agents ask you are refused and they are told to message you on Hubchat instead. Mail to you is not affected; questions already open stay." />
      </SetGroup>
    </>
  )
}

function CrowdStackToggle() {
  const on = useCrowdPiles()
  return (
    <SetToggle label="Collapse crowded teams into one stack" checked={on}
      onChange={setCrowdPilesOn}
      hint={'A team with more than 8 active agents draws as a single '
        + 'stack instead of 8+ separate cards'} />
  )
}

function AgentShortcutsToggle() {
  const on = useAgentShortcuts()
  return <SetToggle label="Show agent card shortcuts" checked={on}
    onChange={setAgentShortcutsOn}
    hint="Show action buttons beneath agent names on canvas cards" />
}

/* user 2026-09-30: Gemini Pro is "a legacy option", hidden by default. Off, no
   hire or tier chooser offers it; on, it comes back marked "legacy". Terra
   left the switch on 2026-10-26 (GPT-6.1 Terra is current). Flash joined
   2026-11-13 and Argon joined permanently 2026-11-19 / 2026-12-01. Carbon
   left the switch 2026-12-13 (USER m07b40268a72a) and joined it permanently
   2026-12-18 (USER m4d51625d1e65 "like argon"). */
function ShowLegacyModelsToggle() {
  const on = useShowLegacyModels()
  const names = optInLegacyDisplayNames()
  const label = names.length ? `Show legacy models (${names.join(', ')})` : 'Show legacy models'
  return (
    <SetGroup title="Legacy models">
      <SetToggle label={label} checked={on}
        onChange={setShowLegacyModelsOn}
        hint={'Off: hire and model choices, and the model tier lists, leave the legacy models out. '
          + 'Agents already on a legacy model keep running and show their model either way.'} />
    </SetGroup>
  )
}

/* user 2026-09-30: "make pinned window snapping an optional toggle in
   display". On by default; off, dragging and resizing a pinned panel never
   snaps (pins.tsx and modalpin.tsx read it at each gesture). */
function JumpFoldToggle() {
  const on = useJumpFold()
  return <SetToggle label="Collapse many jump cards on desks" checked={on}
    onChange={setJumpFoldOn}
    hint={'A desk with more than 16 jump cards (reports and watchdogs) shows '
      + 'them behind one counted button; off, every card is always shown'} />
}

function PinSnapToggle() {
  const on = usePinSnap()
  return <SetToggle label="Snap pinned panels to edges" checked={on}
    onChange={setPinSnapOn}
    hint={'Dragging or resizing a pinned panel snaps it to the window edges '
      + 'and beside other pinned panels; off, it goes exactly where you put it'} />
}

export function ChartLayoutSetting() {
  const mode = useChartLayout()
  return (
    <SetRow label="Org chart layout"
      hint={mode === 'circular'
        ? 'The top-level node sits at the centre; each team fans out behind its parent and each level is a further ring'
        : 'Agents sit in a row under the top-level node, one row per level'}>
      <select aria-label="Org chart layout" value={mode}
        onChange={e => setChartLayout(e.target.value === 'circular' ? 'circular' : 'row')}>
        <option value="row">row (default)</option>
        <option value="circular">circular</option>
      </select>
    </SetRow>
  )
}

function HideRetiredToggle() {
  const on = useHideRetired()
  return (
    <SetToggle label="Hide retired agents" checked={on}
      onChange={setHideRetiredOn}
      hint={'Retired agents leave the canvas and agent lists; reach them '
        + 'through the "N retired" token on their old team, or the '
        + 'switchboard’s archived rows'} />
  )
}

/* THE USER'S MAILBOX PANEL (4.7.0): its chats, or the classic mailbox (USER
   2026-11-22 m1454e651500e: "have the check aslo in app display settings");
   and whether a reply made on a presentation or a ticket opens that agent's
   chat (USER 2026-11-23 me0241bccf7b4, on by default). Both are this
   computer's, for every org, and live in every window: the panel's own title
   bar holds the first one too (dm/classictoggle.tsx). */
function ClassicMailboxSetting() {
  const on = useClassicMailbox()
  return <SetToggle label={CLASSIC_MAILBOX_LABEL} checked={on} onChange={setClassicMailbox} hint={CLASSIC_MAILBOX_HINT} />
}
function OpenChatOnReplySetting() {
  const on = useOpenChatOnReply()
  return <SetToggle label={OPEN_CHAT_ON_REPLY_LABEL} checked={on} onChange={setOpenChatOnReply} hint={OPEN_CHAT_ON_REPLY_HINT} />
}

/* D-228: where an org opens, and whether the camera glides there. Two rows
   because they are two decisions — a destination and a manner — and the
   second is moot under "where I left off", which the toggle says by going
   inert (disabled, hint rewritten) rather than by vanishing: a control that
   disappears reads as a bug, one that explains itself reads as a rule. */
const START_VIEW_OPTIONS: [StartView, string][] = [
  ['org', 'The full org'],
  ['switchboard', 'The switchboard'],
  ['remember', 'Where I left off'],
]
/* WHERE QUICK CHAT SITS (user 2026-10-10 19:23Z; Top by default, 19:24Z).
   App-wide and live in every window; the hint says what each choice means,
   including that None leaves the Attention view with no new-chat box. */
const QUICK_CHAT_POSITIONS: [QuickChatPosition, string, string][] = [
  ['top', 'Top', 'In the window header, centred — the empty header around it still drags the window'],
  ['bottom', 'Bottom', 'In the footer status strip, centred — the header stays empty for dragging the window'],
  ['none', 'None', 'Hidden everywhere — the Attention view then has no box for starting a new chat'],
]
function QuickChatPositionSetting() {
  const at = useQuickChatPosition()
  return (
    <SetRow label="Quick chat position" hint={QUICK_CHAT_POSITIONS.find(([v]) => v === at)?.[2]}>
      <select aria-label="Quick chat position" value={at}
        onChange={(e) => setQuickChatPosition(e.target.value as QuickChatPosition)}>
        {QUICK_CHAT_POSITIONS.map(([v, label]) => <option key={v} value={v}>{label}</option>)}
      </select>
    </SetRow>
  )
}

function StartupView() {
  const mode = useStartView()
  const zoom = useStartZoom()
  const remember = mode === 'remember'
  return (
    <>
      <SetRow label="Open an org at"
        hint={remember
          ? 'The camera comes back exactly where it was in that org. A brand-new '
            + 'org, with nowhere to come back to, plays the starting zoom once.'
          : mode === 'switchboard'
            ? 'Straight to the eye’s desk, every agent in one row'
            : 'The whole tree, fitted to the window'}>
        <select aria-label="Open an org at" value={mode}
          onChange={(e) => setStartView(e.target.value as StartView)}>
          {START_VIEW_OPTIONS.map(([v, label]) =>
            <option key={v} value={v}>{label}</option>)}
        </select>
      </SetRow>
      <SetToggle label="Play the starting zoom" checked={zoom}
        disabled={remember}
        title={remember ? 'Not used by “Where I left off”' : undefined}
        onChange={setStartZoomOn}
        hint={remember
          ? 'Not used by “Where I left off” — a restored view never glides'
          : 'Wakes on the eye, then glides out to the org (or in to the switchboard)'} />
    </>
  )
}

function ProviderSwitch({ provider, busy, onChange }: {
  provider: ProviderInfo | undefined
  busy: boolean
  onChange: (provider: ProviderInfo, enabled: boolean) => void
}) {
  if (!provider || (!provider.status.installed && provider.user_enabled !== false))
    return null
  const enabled = provider.user_enabled !== false
  return (
    <SetToggle label={`${provider.label} enabled for new agents`} labelContent="Enabled" checked={enabled} disabled={busy}
      title="Make this provider available when hiring agents."
      onChange={next => onChange(provider, next)} />
  )
}

/** Whether each provider's door needs a code typed anywhere (D-231
 *  expansion) — see providerlogin.ts's module docstring for the evidence.
 *  Claude's CLI waits on stdin for a pasted code; Codex's own local
 *  redirect server needs nothing typed anywhere and never leaves
 *  'starting'. Antigravity has NO scriptable login door (no `agy login`,
 *  no documented headless contract — see the coordinator report), so its
 *  "code" support is false the same as Codex's; unlike either of them it
 *  never reaches 'starting'/'awaiting_code' at all — see the `ok === null`
 *  branch below, which is unique to it. */
const LOGIN_LABELS: Record<LoginProvider, string> = { claude: 'Claude', codex: 'Codex', antigravity: 'Antigravity',
  muse: 'Muse' }

const PROVIDER_HEADINGS: Record<string, { family: string; harness: string }> = {
  claude: { family: 'Claude', harness: 'Claude Code' },
  openai: { family: 'ChatGPT', harness: 'Codex' },
  google: { family: 'Gemini', harness: 'Antigravity' },
  muse: { family: 'Muse', harness: 'Muse Code' },
}
function ProviderHeaderText({ provider }: { provider: ProviderInfo }) {
  const { family, harness } = PROVIDER_HEADINGS[provider.id] ?? { family: provider.label, harness: provider.cli }
  return <span>{family}{harness !== family && <span className="dim"> · {harness}</span>}</span>
}

// Muse's `muse login` shows its code in the terminal it opens (the `ok:
// null` branch below, shared with Antigravity): nothing is typed here
const SUPPORTS_CODE: Record<LoginProvider, boolean> = { claude: true, codex: false, antigravity: false,
  muse: false }

/** One provider's sign-in control — the settings panel's own row AND the
 *  usage panel's 403-triggered button are the SAME component (imported into
 *  App.tsx's UsageModal), so the two cannot drift on behavior the way two
 *  hand-written copies would. The actual child process is spawned by the
 *  MAIN process (providerlogin.ts), never the engine — see its module
 *  docstring — so every call here rides the native bridge, not HTTP. */
export function ProviderSignIn({ provider, connected, toast, onRefresh,
  profileDir, accountId }: {
  provider: LoginProvider
  connected: boolean
  toast: ToastFn
  onRefresh: () => void
  /** multi-account: sign in AS this account — same flow, the provider's
   *  profile selector pointed at the row's directory; verification reads
   *  that account's own identity */
  profileDir?: string
  accountId?: string
}) {
  const bridge = desktop()
  // An organization on a remote engine: its providers' profiles are on that engine's computer,
  // and this control would run a CLI on THIS one. It says where to sign in instead.
  const remote = useRemoteHere()
  const label = LOGIN_LABELS[provider]
  const supportsCode = SUPPORTS_CODE[provider]
  const [status, setStatus] = useState<ProviderLoginStatus | null>(null)
  const [code, setCode] = useState('')
  const [busy, setBusy] = useState(false)
  const phase = status?.phase ?? 'idle'
  const subscription = useRef<ReturnType<typeof subscribeProviderLogin> | null>(null)
  useEffect(() => {
    if (!bridge || remote) return
    const current = subscribeProviderLogin(bridge, provider, setStatus)
    subscription.current = current
    return () => { current.close(); subscription.current = null }
  }, [provider, bridge, remote])
  useEffect(() => {
    if (phase === 'done' && status?.ok) onRefresh()
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [phase, status?.ok])
  if (remote) return (
    <div className="acct-claude-login">
      <span className="dim">{remoteSignInText(remote.name, profileDir)}</span>
      {profileDir && <button onClick={(e) => {
        void copyToClipboard(e.currentTarget, profileDir).then(ok => toast([ok ? 'Copied path' : 'Could not copy — clipboard unavailable']))
      }}>Copy path</button>}
    </div>
  )
  if (!bridge) return null
  const begin = () => {
    setBusy(true)
    subscription.current?.action(bridge.startProviderLogin(provider,
      (profileDir || accountId) ? { profileDir, accountId } : undefined)).then((s) => {
      if (s.phase === 'error') toast([s.error === 'not-installed'
        ? `${label} is not installed` : (s.error || 'could not start sign-in')])
    }).catch((e: Error) => toast([e.message])).finally(() => setBusy(false))
  }
  const submit = () => {
    const trimmed = code.trim()
    if (!trimmed || !supportsCode) return
    setBusy(true)
    subscription.current?.action(bridge.submitProviderLoginCode(provider, trimmed))
      .catch((e: Error) => toast([e.message]))
      .finally(() => { setBusy(false); setCode('') })
  }
  const cancel = () => {
    setBusy(true)
    subscription.current?.action(bridge.cancelProviderLogin(provider)).catch(() => {})
      .finally(() => setBusy(false))
  }
  if (phase === 'awaiting_code' && supportsCode) {
    return (
      <div className="acct-claude-login">
        <input className="acct-claude-code" placeholder="Verification code"
          aria-label={`${label} verification code`} value={code}
          onChange={(e) => setCode(e.target.value)}
          onKeyDown={(e) => { if (e.key === 'Enter') submit() }}
          disabled={busy} autoFocus />
        <button onClick={submit} disabled={busy || !code.trim()}>Submit code</button>
        <button onClick={cancel} disabled={busy}>Cancel</button>
      </div>
    )
  }
  if (phase === 'starting' || phase === 'awaiting_code') {
    return (
      <div className="acct-claude-login">
        <span className="dim">
          {supportsCode ? 'Starting sign-in…' : `Waiting for the browser sign-in to ${label}…`}
        </span>
        <button onClick={cancel} disabled={busy}>Cancel</button>
      </div>
    )
  }
  if (phase === 'done' && status?.ok === null) {
    // Antigravity and Muse: providerlogin.ts resolves this the instant it opens
    // a terminal window, without verifying anything — there is nothing to
    // poll (see providerlogin.ts's launchAntigravityTerminal docstring), so
    // this is a manual action, not the auto-refresh the true/false cases
    // below get from the effect above.
    return (
      <div className="acct-claude-login">
        <span className="dim">Terminal opened — sign in there, then refresh.</span>
        <button onClick={onRefresh} disabled={busy}>Refresh</button>
      </div>
    )
  }
  const failed = phase === 'error' || (phase === 'done' && status?.ok === false)
  return (
    <div className="acct-claude-login">
      <button onClick={begin} disabled={busy}>
        {connected ? 'Sign in again' : 'Sign in'}
      </button>
      {failed && <span className="ask-warn">
        {status?.timedOut ? 'Sign-in timed out.' : 'Sign-in did not complete.'}
      </span>}
    </div>
  )
}

/** The machine-wide limit on agent turns running at once (user ruling
 *  2026-09-26: a setting, default 16, applied live). Turns beyond it wait in
 *  a fair queue — first come first served within an org, taking turns across
 *  orgs — and a queued agent's desk points here. */
export function TurnLimitSetting({ runtime, busy, onSave }: {
  runtime: RuntimeSettingsPayload | null
  busy: boolean
  onSave: (limit: number) => void
}) {
  const live = runtime?.max_concurrent_turns
  const [draft, setDraft] = useState('')
  useEffect(() => { if (live !== undefined) setDraft(String(live)) }, [live])
  if (live === undefined) return null
  const n = Number(draft)
  const valid = Number.isInteger(n) && n >= 1 && n <= 512
  const slots = runtime?.turn_slots
  const commit = () => { if (valid && n !== live) onSave(n) }
  return <SetRow label="Most agent turns running at once" field="max_concurrent_turns"
    hint={'Default 16, shared by every organization on this machine. Extra '
      + 'turns wait their turn: first come, first served within an '
      + 'organization, and taking turns across organizations. A change applies '
      + 'at once; lowering it lets running turns finish.'
      + (slots ? ` Now: ${slots.held} running, ${slots.waiting} waiting.` : '')}>
    <input id="app-settings-max-concurrent-turns" type="number" min={1} max={512}
      aria-label="Most agent turns running at once" value={draft}
      aria-invalid={!valid} disabled={busy}
      onChange={e => setDraft(e.target.value)} onBlur={commit}
      onKeyDown={e => { if (e.key === 'Enter') commit() }} />
  </SetRow>
}

export function AccountsPanel({ toast, close, initialTab, target }: {
  toast: ToastFn; close: () => void; initialTab?: AppSettingsTab
  /** open AT a control (the turn-slot banner's "Open settings"): the tab, the
   *  row (`field`) and a `seq` that makes the next ask a new one
   *  (canvas/settingskit.tsx) */
  target?: SettingsTarget | null
}) {
  const [tab, setTab] = useState<AppSettingsTab>((target?.tab as AppSettingsTab | undefined) ?? initialTab ?? 'providers')
  const remote = useRemoteHere()
  // this computer's own engine lets other computers in (a standalone engine and an older one do not)
  const sharing = !!useRemoteAccess()
  const programs = !!useLocalMcp()
  const stripRef = useRef<HTMLDivElement | null>(null)
  useEffect(() => { if (target) setTab(target.tab as AppSettingsTab) }, [target?.seq])  // eslint-disable-line react-hooks/exhaustive-deps
  useSettingsTarget(stripRef, target, !!target && tab === target.tab)
  // the providers page lists each provider's tiers: re-read agy's model list
  useAgyModelsRefresh(tab === 'providers')
  const [openingLogs, setOpeningLogs] = useState(false)
  // a search reads every tab's rows: the Mail hub section loads its settings
  // only once shown, so a search wakes it too (canvas/settingssearch.tsx)
  const [searching, setSearching] = useState(false)
  // the Model tiers list leaves Gemini Pro out unless "show legacy models" is on
  useShowLegacyModels()
  useEffect(() => {
    const open = (e: Event) => {
      const requested = (e as CustomEvent<{ tab?: string }>).detail?.tab
      const tab = requested === 'general' ? 'display' : requested
      if (tab && APP_TABS.some(t => t.id === tab)) setTab(tab as AppSettingsTab)
    }
    window.addEventListener(OPEN_APP_SETTINGS_EVENT, open)
    return () => window.removeEventListener(OPEN_APP_SETTINGS_EVENT, open)
  }, [])
  const appVersion = useAppVersion()
  const registry = useAccountRegistry()
  const [addAccount, setAddAccount] = useState<AccountProvider | null>(null)
  const [providers, setProviders] = useState<ProviderInfo[] | null>(() => peekProviders()?.providers ?? null)
  // The two machine-wide lane choices ride the same providers document, so
  // they are refreshed from every read AND every write rather than tracked
  // separately — a toggle response cannot disagree with the panel.
  const [lanes, setLanes] = useState<Pick<ProvidersPayload,
    'apikey_fallback' | 'subscription_inference'>>(() => {
    const seed = peekProviders()
    return { apikey_fallback: seed?.apikey_fallback,
             subscription_inference: seed?.subscription_inference }
  })
  const [runtime, setRuntime] = useState<RuntimeSettingsPayload | null>(null)
  const [error, setError] = useState('')
  const [busy, setBusy] = useState(false)
  const [pickerOpen, setPickerOpen] = useState(false)
  const [dataLocationDialogOpen, setDataLocationDialogOpen] = useState(false)
  const [discovering, setDiscovering] = useState(true)
  const pushedProviders = useAppValue<ProvidersPayload>('providers')
  const catalogStatus = useCatalogStatus() ?? pushedProviders?.catalog ?? null
  const enterKey = useAppValue<EnterKeyBehavior>('enter_key_behavior')
  const wrapMentions = useAppValue<boolean>('wrap_object_mentions')
  useEffect(() => {
    if (!pushedProviders) return
    syncProviderRegistries(pushedProviders)
    setProviders(pushedProviders.providers)
    setLanes({ apikey_fallback: pushedProviders.apikey_fallback,
      subscription_inference: pushedProviders.subscription_inference })
    setDiscovering(false)
  }, [pushedProviders])
  const loadProviders = (force = false, forceProvider?: string) => {
    setDiscovering(true)
    return getProviders(force, forceProvider).then(p => {
      syncProviderRegistries(p)
      setProviders(p.providers)
      setLanes({ apikey_fallback: p.apikey_fallback,
                 subscription_inference: p.subscription_inference })
      setError('')
    }).catch((e: Error) => setError(e.message))
      .finally(() => setDiscovering(false))
  }
  useEffect(() => {
    void loadProviders()
    getRuntimeSettings().then(setRuntime).catch((e: Error) => setError(e.message))
  }, [])
  const changeRuntime = (put: (value: boolean) => Promise<RuntimeSettingsPayload>, value: boolean) => {
    setBusy(true)
    put(value).then(r => { setRuntime(r); setError('') })
      .catch((e: Error) => { setError(e.message); toast([e.message]) })
      .finally(() => setBusy(false))
  }
  const toggleProvider = (provider: ProviderInfo, value: boolean) => {
    setBusy(true)
    setProviderEnabled(provider.id, value).then(p => { setProviders(p.providers); setError('') })
      .catch((e: Error) => { setError(e.message); toast([e.message]) })
      .finally(() => setBusy(false))
  }
  /** Both lane toggles answer with the whole providers document (see
   *  api.ts), so one handler shape serves both and the panel re-seats every
   *  provider's state from the response rather than patching one key. */
  const changeLane = (
    put: (provider: string, value: boolean) => Promise<ProvidersPayload>,
    provider: string, value: boolean,
  ) => {
    setBusy(true)
    put(provider, value).then(p => {
      setProviders(p.providers)
      setLanes({ apikey_fallback: p.apikey_fallback,
                 subscription_inference: p.subscription_inference })
      setError('')
    }).catch((e: Error) => { setError(e.message); toast([e.message]) })
      .finally(() => setBusy(false))
  }
  /** ⚠ THE FALLBACK TOGGLE IS HIDDEN UNTIL THERE IS SOMETHING FOR IT TO ROUTE
   *  TO (ticket requirement): a switch that can only ever do nothing is worse
   *  than absent, because it reads as a capability the machine has. A
   *  DISABLED key account does not count — turning fallback on would still
   *  route nowhere. */
  const hasEnabledKeyAccount = (provider: string): boolean =>
    registry.rows.some(r => r.provider === provider && r.mode === 'apikey'
      && r.enabled !== false)

  const downloads: Record<string, string> = {
    claude: 'https://code.claude.com/docs/en/setup',
    openai: 'https://developers.openai.com/codex/cli/',
    google: 'https://antigravity.google/download',
    muse: 'https://dev.meta.ai/docs/muse-code',
  }
  const openrouter = providers?.find(p => p.id === 'openrouter')
  const langserver = providers?.find(p => p.id === 'langserver')
  // the two lanes that are not a CLI's own sign-in have their own sections below
  const gateway = (id: string) => id === 'openrouter' || id === 'langserver'
  const providerRank = (id: string) => {
    const rank = PROVIDER_THEME_PRESETS.findIndex(([provider]) => provider === id)
    return rank < 0 ? PROVIDER_THEME_PRESETS.length : rank
  }
  // In a window of an organization on a remote engine the engine's settings here are that
  // engine's (remotehere.ts); the panel says so and marks what is this computer's.
  const appTabs = (remote ? APP_TABS.map(item => LOCAL_APP_TABS.has(item.id) ? { ...item, note: 'this computer' } : item) : APP_TABS)
    .filter(item => (item.id !== 'remoteaccess' || sharing) && (item.id !== 'otherprograms' || programs) && (item.id !== 'backups' || !remote))
  return <><PinFrame kind="app-settings" title={remote ? `App settings of ${remote.name}` : 'App settings'} panel="settings acct-panel"
    close={close} onEsc={() => addAccount || dataLocationDialogOpen ? undefined : pickerOpen ? setPickerOpen(false)
      : settingsSearchEscape() ? undefined : close()}>
    <h3>{remote ? <>App settings of <span data-streamer-field="external">{remote.name}</span></> : 'App settings'}</h3>
    <SettingsSearch tabs={APP_TABS} idBase="app-settings" setTab={setTab} target={target}
      onSearching={setSearching} label="Search app settings" />
    <SettingsTabs tabs={appTabs} tab={tab} setTab={setTab} stripRef={stripRef} idBase="app-settings" label="Application settings sections" />
    {remote && <div className="settings-remote-note" role="note">
      <p><RemoteIcon fontSize="inherit" /> <b>These settings belong to <span data-streamer-field="external">{remote.name}</span>, not to this computer.</b> <AccessBadge access={remote.access ?? (remote.scope === 'member' ? 'org' : 'full')} /></p>
      <p className="dim">{remote.scope === 'member' ? <>With org access they can be read here. A change is refused with “This belongs to {remote.name}.”</>
        : <>What you change here changes {remote.name}.</>}{' '}
        Tabs and groups marked “This computer” belong to this app on this computer.{' '}
        What only works at {remote.name} itself isn't here: its windows, sounds, shortcuts, updates, data folder and sign-in windows.</p>
    </div>}
    {error && <div className="ask-warn" role="alert">{error}</div>}
    <SettingsTabPanel id="about" idBase="app-settings" active={tab === 'about'}>
      <AboutSection appVersion={appVersion} />
    </SettingsTabPanel>
    <SettingsTabPanel id="providers" idBase="app-settings" active={tab === 'providers'}>
      {registry.error && <p className="ask-warn" role="alert">Could not load the account list: {registry.error} <button onClick={() => { void registry.reload() }}>Retry</button></p>}
      {catalogStatus && !catalogStatus.valid && catalogStatus.errors.length > 0 && (
        <div className="ask-warn" role="alert" data-testid="model-catalog-errors">
          <strong>The model list file has an error and was not applied. {catalogStatus.source === 'last_good'
            ? 'The last version that worked is in use.' : 'The models that come with Orgtree are in use.'}</strong>
          {catalogStatus.path && <div className="mono">{catalogStatus.path}</div>}
          <ul>
            {catalogStatus.errors.map((d, i) => (
              <li key={`${d.path}-${i}`}><code>{d.path}</code>: {d.message}</li>
            ))}
          </ul>
          <div>Fix the file, then restart Orgtree.</div>
        </div>
      )}
      {!!catalogStatus?.missing?.length && (
        <div className="ask-warn" role="alert" data-testid="model-catalog-missing">
          <strong>Some agents can’t start: their model isn’t in the model list.</strong>
          <ul>
            {catalogStatus.missing.map((m) => (
              <li key={m.tier}><code>{m.tier}</code>: {m.agents.map((a) => `${a.name} (${a.org})`).join(', ')}</li>
            ))}
          </ul>
          <div>Put the model back in {catalogStatus.path ? <span className="mono">{catalogStatus.path}</span> : 'model-catalog.json'} and
            restart Orgtree, or move these agents to another model.</div>
        </div>
      )}
      {!providers && !error && <p className="dim">Detecting harnesses…</p>}
      {providers && (
        <div className="acct-providers-bar" role="status">
          {discovering && <span className="acct-providers-msg dim">
            Refreshing provider status… Showing the last result.
          </span>}
          <button
            type="button"
            className="acct-secondary-btn acct-refresh-btn"
            aria-label="Refresh provider status"
            title="Refresh provider status"
            disabled={discovering}
            onClick={() => { void loadProviders(true) }}
          >
            <AutorenewIcon fontSize="inherit" className={discovering ? 'cc-spin' : undefined} />
            <span>{discovering ? 'Refreshing…' : 'Refresh'}</span>
          </button>
        </div>
      )}
      {/* A gateway counts when the engine reports it runnable: a language model server offering a model on an
          installed harness (OpenCode, say), or an OpenRouter key with one (GitHub #12: an OpenCode + vLLM setup
          was told no harness was found). */}
      {providers && !providers.some(p => gateway(p.id) ? p.status.installed && p.status.connected === true : p.status.installed) &&
        <p className="ask-warn">No supported harness was found. Install and sign in to Claude Code, Codex, Antigravity or Muse Code, or install OpenCode for a language model server or OpenRouter, to run agents.</p>}
      {providers?.filter(p => !gateway(p.id)).sort((a, b) => providerRank(a.id) - providerRank(b.id)).map(p => <div key={p.id} className='set-group acct-provider-group'>
        <div className={'set-group-head acct-provider-head prov-' + p.id}>
          <ProviderHeaderText provider={p} />
          <span className='set-head-right'>
            <button className="acct-secondary-btn" aria-label="Add secondary account" onClick={() => setAddAccount(p.id as AccountProvider)}>Add account</button>
            {p.status.installed && p.user_enabled !== false && !providersWithAccounts([p], registry.rows as AccountRegistryRow[])[0]!.hire_enabled && <span className='acct-preview-tag'>preview</span>}
            <ProviderSwitch provider={p} busy={busy} onChange={toggleProvider} />
          </span>
        </div>
        <div className='acct-provider-status'>
          <span className={'acct-provider-state ' + (!p.status.installed ? 'missing' : p.status.connected === true ? 'connected' : p.status.connected === false ? 'requires-signin' : 'unknown')}>
            {p.status.installed ? (p.status.connected === true ? 'Installed · connected' : p.status.connected === false ? 'Installed · sign-in required' : 'Installed · connection unknown') : 'Not installed'}
          </span>
          {p.status.version && <span className='acct-provider-meta'>version {p.status.version}</span>}
          {p.status.email && <span className='acct-provider-meta'>account <span data-streamer-field="email">{p.status.email}</span></span>}
          {p.status.kind && <span className='acct-provider-meta'>sign-in {p.status.kind}</span>}
          {p.status.source && <span className='acct-provider-meta'>source {p.status.source}</span>}
        </div>
        {p.status.path && <p className='dim mono acct-provider-path'>{p.status.path}</p>}
        {!p.status.installed && downloads[p.id] && <a className='acct-provider-download' href={downloads[p.id]} target='_blank' rel='noopener noreferrer'>Download {p.label}</a>}
        {/* user 2026-09-30: an OFF provider's reason is always "turned off in App
            settings → Providers" — redundant beside its own switch, so it is
            not shown here. Surfaces outside settings keep that pointer. */}
        {p.reason && p.user_enabled !== false && <p className='dim acct-provider-note'>{p.reason}</p>}
        {p.tiers.length ? <div className='acct-provider-tiers' aria-label={p.label + ' model tiers'}>
          {orderProviderTiers(p.id, p.tiers).filter(t => !optInLegacyHidden(t.tier)).map(t => <div className='acct-provider-tier' key={t.tier}>
            <span className={'tier letter-chip t-' + t.tier} title={tierLabel(t.tier)}>{t.letter}</span>
            <span className='acct-provider-tier-name'>{(t.name ?? tierLabel(t.tier)) + legacyMark(t.tier)}</span>
            <span className='acct-provider-tier-model'>{t.model}</span>
            <span className='acct-provider-tier-seat'>seat {t.seat}</span>
          </div>)}
        </div> : <p className='dim acct-provider-empty'>No model tiers reported</p>}
        {p.cli_version?.update_available === true && <p className='acct-provider-update'>CLI update available: {p.cli_version.latest ?? 'newer version'}</p>}
        {/* Each account row carries its own active checkbox (user 2026-10-06);
            the native subscription's is the provider's subscription switch. */}
        <AccountRegistrySection provider={p.id as AccountProvider} registry={registry} toast={toast}
          cliVersion={p.status.version}
          native={{ installed: p.status.installed, connected: p.status.connected, email: p.status.email,
            active: lanes.subscription_inference?.[p.id] === undefined ? undefined : lanes.subscription_inference[p.id] !== false,
            busy: busy || (p.id === 'google' && discovering),
            onActive: v => changeLane(setSubscriptionInferenceEnabled, p.id, v),
            // Native sign-in already verified OpenAI with a forced, scoped
            // engine read; Google's row Refresh runs a scoped Google recheck.
            onRefresh: p.id === 'google'
              ? () => { void loadProviders(true, 'google') }
              : () => { void loadProviders() } }} />
        {/* THE MACHINE-WIDE FALLBACK CHOICE sits under the account list
            because it is a statement ABOUT these accounts: in what order they
            may serve a turn. Omitted when the backend does not publish the map
            at all — an old build has no such lane, which is not the same as
            having it off. */}
        {lanes.apikey_fallback?.[p.id] !== undefined && hasEnabledKeyAccount(p.id) &&
          <SetToggle label={`Fall back to ${p.label} API-key accounts`}
            checked={lanes.apikey_fallback[p.id] === true}
            disabled={busy}
            onChange={v => changeLane(setApikeyFallbackEnabled, p.id, v)}
            hint={'Off by default. When on, a turn may bill an API-key account '
              + 'only after every applicable subscription limit is exhausted.'} />}
      </div>)}
      <OpenRouterSection provider={openrouter} toast={toast} pickerOpen={pickerOpen}
        setPickerOpen={setPickerOpen} onChanged={() => { void loadProviders() }}
        headRight={<ProviderSwitch provider={openrouter} busy={busy} onChange={toggleProvider} />} />
      <LanguageServerSection provider={langserver} toast={toast} onChanged={() => { void loadProviders() }}
        headRight={<ProviderSwitch provider={langserver} busy={busy} onChange={toggleProvider} />} />
    </SettingsTabPanel>
    <SettingsTabPanel id="harnesses" idBase="app-settings" active={tab === 'harnesses'}>
      <HarnessesSection active={tab === 'harnesses'} />
    </SettingsTabPanel>
    <SettingsTabPanel id="runtime" idBase="app-settings" active={tab === 'runtime'}>
      <ThisComputer on={!!remote}>
        <DesktopSettings />
        <RunAsAdministratorSetting />
        <EngineStopSetting />
        <DataLocationSetting onDialogChange={setDataLocationDialogOpen} />
      </ThisComputer>
      <QuickStaffSetting />
      <TurnLimitsSetting />
      <CharterDocumentsSetting />
      <CharterTemplateDirsSetting />
      <TemplateDocumentsSetting />
      <SetGroup title="Antigravity models">
        <SetToggle label="Enable Claude Sonnet 5.5 and Opus 5.5 through Antigravity"
          checked={runtime?.antigravity_claude_enabled === true}
          disabled={!runtime || busy} onChange={v => changeRuntime(setAntigravityClaudeEnabled, v)}
          hint="Uses your Antigravity account and its Claude and GPT model limits." />
        <SetRow label="Antigravity transport"
          hint={'Default transport for Antigravity Gemini seats. ACP (agy acp) enables native mid-turn steering, '
            + 'non-destructive cancel, live thinking, native compaction, inline images and in-place model switches '
            + 'on CLI 1.5.30+; older CLIs, failed handshakes and Claude-on-Antigravity seats fall back to Stream JSON. '
            + 'Live seats switch at their next process start, keeping the conversation with one cold prompt-cache turn.'}>
          <select aria-label="Antigravity transport"
            value={runtime?.antigravity_transport ?? 'acp'}
            disabled={!runtime || busy}
            onChange={(event) => {
              setBusy(true)
              setAntigravityTransport(event.target.value as AntigravityTransport).then(r => { setRuntime(r); setError('') })
                .catch((e: Error) => { setError(e.message); toast([e.message]) })
                .finally(() => setBusy(false))
            }}>
            <option value="acp">ACP (default, CLI 1.5.30+)</option>
            <option value="stream-json">Stream JSON</option>
          </select>
        </SetRow>
      </SetGroup>
      <SetGroup title="Agent processes">
        <SetToggle label="Keep agent processes warm" checked={runtime?.warming_enabled !== false}
          disabled={!runtime || busy} onChange={v => changeRuntime(setWarmingEnabled, v)}
          hint={'Every live agent’s CLI starts with Orgtree and on hire, and stays ready between turns '
            + '(at most 64 idle at once, the longest idle closed first; warming pauses when the machine is '
            + 'low on memory). Off: close each CLI when its turn ends.'} />
      </SetGroup>
      <SetGroup title="Turns">
        <TurnLimitSetting runtime={runtime} busy={busy} onSave={limit => {
          setBusy(true)
          setMaxConcurrentTurns(limit).then(r => { setRuntime(r); setError('') })
            .catch((e: Error) => { setError(e.message); toast([e.message]) })
            .finally(() => setBusy(false))
        }} />
        <SetToggle label="Check on working agents after 20 minutes" checked={runtime?.working_checkups_enabled !== false}
          disabled={!runtime || busy} onChange={v => changeRuntime(setWorkingCheckupsEnabled, v)} />
        <SetToggle label="Wait until the MCP tool surface is ready" checked={runtime?.wait_for_mcp_tools_enabled === true}
          disabled={!runtime || busy} onChange={v => changeRuntime(setWaitForMcpToolsEnabled, v)} />
        <SetToggle label="Remind idle agents about unfinished docket items" checked={runtime?.idle_docket_reminders_enabled === true}
          disabled={!runtime || busy} onChange={v => changeRuntime(setIdleDocketRemindersEnabled, v)} />
        <SetToggle label="Also remind about blocked items when every ticket is blocked" checked={runtime?.blocked_docket_reminders_enabled === true}
          disabled={!runtime || busy} onChange={v => changeRuntime(setBlockedDocketRemindersEnabled, v)} />
      </SetGroup>
      <SetGroup title="Projects">
        <SetToggle label="Wake an agent to listen for project mail" checked={runtime?.project_listener_wake_enabled !== false}
          disabled={!runtime || busy} onChange={v => changeRuntime(setProjectListenerWake, v)}
          hint={'When you write to a project and no agent watches it with a fair_queue watchdog, one agent '
            + 'directly under it (an idle one first) is woken and asked to arm one. Off: the mail waits in '
            + 'the project’s mailbox until someone arms one.'} />
      </SetGroup>
      <LiveFeedGroup />
      <SetGroup title="Credit cost bubbling">
        <SetToggle label="Your hires bubble their cost up the chain" checked={runtime?.credit_bubble_hire_enabled !== false}
          disabled={!runtime || busy} onChange={v => changeRuntime(setCreditBubbleHire, v)}
          hint={'Applies to hires and re-hires you make, in every organization. On: ancestor grants are raised when a '
            + 'hire needs more credits. Off: the hire’s superior must hold the free credits itself. '
            + 'Agents always bubble their cost, up to their own allocation.'} />
        <SetToggle label="Your allocations & model upgrades bubble their cost up the chain" checked={runtime?.credit_bubble_alloc_enabled !== false}
          disabled={!runtime || busy} onChange={v => changeRuntime(setCreditBubbleAlloc, v)}
          hint={'Applies to allocations and model upgrades you make, in every organization. On: ancestor grants are raised '
            + 'when one needs more credits. Off: limited to the superior’s own free credits. '
            + 'Agents always bubble their cost, up to their own allocation.'} />
      </SetGroup>
      <SetGroup title="Export and import">
        <SetToggle label="Strip secrets from exports" checked={runtime?.export_strip_secrets === true}
          disabled={!runtime || busy} onChange={v => changeRuntime(setExportStripSecrets, v)}
          hint={'Applies to every export, yours and your agents’. On: detected passwords, tokens, key files and watchdog '
            + 'credentials are taken out of the file. Off: nothing is taken out, and your own export asks you first '
            + 'when it finds any.'} />
        <SetRow label="Shrink grants that do not fit"
          hint={'When you import or duplicate a team whose saved grants cost more credits than can be drawn there, spare '
            + 'credits are taken away this way. The dialog says how many are lost. '
            + 'Agents name a strategy themselves.'}>
          <select aria-label="Shrink grants that do not fit" value={runtime?.import_shrink_strategy ?? 'bottom-up'} disabled={!runtime || busy}
            onChange={(event) => {
              setBusy(true)
              setImportShrinkStrategy(event.target.value as 'bottom-up' | 'top-down' | 'even').then(r => { setRuntime(r); setError('') })
                .catch((e: Error) => { setError(e.message); toast([e.message]) })
                .finally(() => setBusy(false))
            }}>
            {PORTABLE_STRATEGIES.map((s) => <option key={s.value} value={s.value} title={s.hint}>{s.label}</option>)}
          </select>
        </SetRow>
      </SetGroup>
      <ShowLegacyModelsToggle />
      {/* app-wide prompt text sits with the other app-wide prompt setting,
          right above it (coordinator ruling 7, 2026-10-31) */}
      <AppInstructionsSetting toast={toast} />
      <SetGroup title="Orgtree feedback">
        <SetToggle label="Suggest agents to give feedback to Orgtree"
          checked={runtime?.suggest_agent_feedback_enabled !== false}
          disabled={!runtime || busy} onChange={v => changeRuntime(setSuggestAgentFeedback, v)}
          hint="When enabled, agents with a connected GitHub account are encouraged to report bugs or issues you or they find to github.com/Maurdekye/orgtree under that account. They show you a redacted draft and wait for your OK before posting. Applies from their next turn." />
      </SetGroup>
    </SettingsTabPanel>
    {!remote && <SettingsTabPanel id="backups" idBase="app-settings" active={tab === 'backups'}>
      <BackupsSettings toast={toast} active={tab === 'backups' || searching} />
    </SettingsTabPanel>}
    <SettingsTabPanel id="mailhub" idBase="app-settings" active={tab === 'mailhub'}>
      <MailHubSettings active={tab === 'mailhub' || searching} />
    </SettingsTabPanel>
    {sharing && <SettingsTabPanel id="remoteaccess" idBase="app-settings" active={tab === 'remoteaccess'}>
      <RemoteAccessSettings toast={toast} />
    </SettingsTabPanel>}
    {programs && <SettingsTabPanel id="otherprograms" idBase="app-settings" active={tab === 'otherprograms'}>
      <LocalMcpSettings toast={toast} />
    </SettingsTabPanel>}
    <SettingsTabPanel id="streamer" idBase="app-settings" active={tab === 'streamer'}>
      <StreamingSettings />
    </SettingsTabPanel>
    <SettingsTabPanel id="display" idBase="app-settings" active={tab === 'display'}>
      <ThisComputer on={!!remote}>
        <ThemeSetting />
        <CanvasBackgroundSetting />
      </ThisComputer>
      <SetGroup title="Text">
        <SetToggle label="Wrap object mentions" checked={(wrapMentions ?? runtime?.wrap_object_mentions) === true}
          disabled={!runtime || busy} onChange={v => changeRuntime(setWrapObjectMentions, v)}
          hint="Let long ticket, presentation, app and panel links continue onto the next line within a sentence. Off by default." />
      </SetGroup>
      <ThisComputer on={!!remote}>
      <SetGroup title="Desk"><ChartLayoutSetting /><NewHirePositionSetting /><HireAutoFocusSetting /><EventHeadlineSetting /><ProjectBunchSetting /><ProjectBunchRearrangeSetting /><DeskTextSize /><CrowdStackToggle /><HideRetiredToggle /><AgentShortcutsToggle /><ModalOverlapSettings /><PinSnapToggle /><JumpFoldToggle /><CanvasAnchorSettings /><FitAroundPinsSetting /></SetGroup>
      <SetGroup title="Quick chat"><QuickChatPositionSetting /></SetGroup>
      <SetGroup title="Mailbox"><ClassicMailboxSetting /><OpenChatOnReplySetting /></SetGroup>
      </ThisComputer>
      <SetGroup title="Typing">
        <SetRow label="Enter key" hint={composerKeyHint(enterKey ?? runtime?.enter_key_behavior ?? 'send')}>
          <select aria-label="Enter key" value={enterKey ?? runtime?.enter_key_behavior ?? 'send'}
            disabled={!runtime || busy} onChange={e => {
              const mode = e.target.value as EnterKeyBehavior
              setBusy(true)
              setEnterKeyBehavior(mode).then(r => { setRuntime(r); setError('') })
                .catch((err: Error) => { setError(err.message); toast([err.message]) })
                .finally(() => setBusy(false))
            }}>
            <option value="send">Send message</option>
            <option value="newline">Insert new line</option>
          </select>
        </SetRow>
      </SetGroup>
      <ThisComputer on={!!remote}>
        <SetGroup title="Startup"><StartupWindowsSetting /><StartupView /><ChangelogAfterUpdateSetting /></SetGroup>
      </ThisComputer>
    </SettingsTabPanel>
    <SettingsTabPanel id="defaults" idBase="app-settings" active={tab === 'defaults'}>
      <DefaultsForm toast={toast} onDone={close} />
    </SettingsTabPanel>
    <SettingsTabPanel id="developer" idBase="app-settings" active={tab === 'developer'}>
      <SetGroup title="Debug">
        <EngineDebugToggle />
        {runtime?.verbose_logging !== undefined &&
          <SetToggle label="Verbose engine logging"
            checked={runtime.verbose_logging}
            disabled={busy || runtime.verbose_logging_pinned === true}
            onChange={next => changeRuntime(setVerboseLogging, next)}
            hint={runtime.verbose_logging_pinned
              ? 'Fixed for this run by ORGTREE_LOG_VERBOSE.'
              : 'Writes every engine method call and return, and each request’s headers, to the engine log. '
                + 'Off: requests, responses, warnings and errors only. Takes effect at once.'}
            action={desktop()?.openLogsFolder && <button disabled={openingLogs} onClick={async () => {
              setOpeningLogs(true)
              try {
                const result = await desktop()!.openLogsFolder!()
                if (!result.ok) toast([`Could not open logs folder: ${result.error || 'Unknown error'}`])
              } catch (error) {
                toast([`Could not open logs folder: ${error instanceof Error ? error.message : String(error)}`])
              } finally { setOpeningLogs(false) }
            }}>{openingLogs ? 'Opening…' : 'Open logs folder'}</button>} />}
      </SetGroup>
      {/* BELOW ALL THE OTHERS, AND INVISIBLE UNTIL HOVERED (user 2026-10-14
          23:42Z): the secret EPIC Mode switch. See epic/EpicSwitch.tsx. */}
      <EpicModeSwitch />
    </SettingsTabPanel>
    <SettingsTabPanel id="shortcuts" idBase="app-settings" active={tab === 'shortcuts'}>
      <ShortcutsSettings />
    </SettingsTabPanel>
  </PinFrame>{addAccount && <AddAccountDialog key={addAccount} provider={addAccount} cliVersion={providers?.find(p => p.id === addAccount)?.status.version} onAdded={registry.reload} close={() => setAddAccount(null)} />}</>
}

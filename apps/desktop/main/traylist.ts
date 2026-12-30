// The primary-click tray org list (user spec 2026-09-10): clicking the tray
// icon lists every organization as one row of aligned columns — an activity
// spinner (only while that org has agents executing a turn), the org name,
// and an always-visible n/m count where n = agents active right now and
// m = currently hired agents. Selecting a row opens that org in the main
// window, which restores the org's own saved pins, popouts and camera.
//
// A native Windows context menu cannot render an animated spinner or true
// columns (one proportional-font label per item), so the list is a small
// frameless always-on-top popup window. Its document is built HERE, as a
// complete data: URL — static HTML + CSS only, no scripts, no preload, no
// bridge: the popup never gets any capability beyond looking like a list.
// Row selection travels as a link navigation to a reserved .invalid origin
// that the main process intercepts and cancels (nothing is ever fetched);
// everything in this module is pure so the whole surface is testable
// without Electron.

export interface OrgActivityRow { slug: string; name: string; working: number; live: number
  /** open questions + unread urgent mail + attention-flagged tickets (engine `attention`) */
  attention: number
  /** Set on an organization that runs on a remote engine (docs/rust-engine/remote-org.md): the
   *  connection's name, and whether its link is connected. Counts of a link that is not connected
   *  are the last ones it sent, so the list shows none. */
  remote?: { name: string; connected: boolean } }
export interface Rect { x: number; y: number; width: number; height: number }
import { themeAccent, type VisualTheme } from '../../../packages/contracts/visual-theme'

// the backend's own org path-segment alphabet (api.py route patterns)
const SLUG_RE = /^[a-z0-9@-]+$/

/** Validate GET /api/orgs into tray rows, or null when the payload is not a
 *  well-formed listing (same all-or-nothing rule as Engine.stats): a half
 *  parsed list would silently drop organizations, and "some rows" is
 *  indistinguishable from "all rows" on screen. `working` is
 *  supervisor.working_count() and present on every admin row; it is still
 *  defaulted (not required) so a row built without it reads as idle rather
 *  than poisoning the list. */
export function orgActivityRows(raw: unknown): OrgActivityRow[] | null {
  if (!Array.isArray(raw)) return null
  const out: OrgActivityRow[] = []
  for (const value of raw) {
    if (!value || typeof value !== 'object') return null
    const row = value as Record<string, unknown>
    if (typeof row.slug !== 'string' || !SLUG_RE.test(row.slug)) return null
    if (typeof row.name !== 'string') return null
    if (!Number.isInteger(row.live) || (row.live as number) < 0) return null
    const working = Number.isInteger(row.working) && (row.working as number) >= 0
      ? row.working as number : 0
    // This scriptless popup can only open orgs. Retry lives in the renderer
    // org list, so unavailable orgs must not become tray navigation links.
    if (row.state === 'unavailable') continue
    const attention = Number.isInteger(row.attention) && (row.attention as number) > 0 ? row.attention as number : 0
    const entry: OrgActivityRow = { slug: row.slug, name: row.name || row.slug, working, live: row.live as number, attention }
    // a malformed mark is no mark: the row still opens its organization
    const mark = row.remote && typeof row.remote === 'object' ? row.remote as Record<string, unknown> : null
    if (mark && typeof mark.name === 'string' && mark.name) entry.remote = { name: mark.name, connected: mark.state === 'connected' }
    out.push(entry)
  }
  return out
}

/** Explicit opens are most-recent-first. Orgs without history retain the
 * current engine listing order; stale history cannot add an absent org. */
export function sortTrayRows(rows: readonly OrgActivityRow[] | null, recent: readonly string[]): OrgActivityRow[] | null {
  if (rows === null) return null
  const rank = new Map<string, number>()
  for (const [index, slug] of recent.entries()) if (!rank.has(slug)) rank.set(slug, index)
  return [...rows].sort((a, b) => {
    const ar = rank.get(a.slug) ?? Infinity, br = rank.get(b.slug) ?? Infinity
    return ar === br ? 0 : ar - br
  })
}

/** A reserved, non-resolvable origin (.invalid, RFC 2606): row hrefs are
 *  `<prefix><slug>`, the will-navigate/window-open interceptors cancel the
 *  navigation unconditionally and act only on URLs this parser accepts. */
export const TRAY_NAV_PREFIX = 'https://orgtree-tray.invalid/open/'
export function trayNavigationSlug(url: string): string | null {
  if (typeof url !== 'string' || !url.startsWith(TRAY_NAV_PREFIX)) return null
  const slug = url.slice(TRAY_NAV_PREFIX.length)
  return SLUG_RE.test(slug) ? slug : null
}

const escapeHtml = (s: string): string => s.replace(/[&<>"']/g, c =>
  ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c]!)

export const TRAY_ROW_H = 28
export const TRAY_LIST_W = 200
export const TRAY_MAX_VISIBLE_ROWS = 10
// The unavailable sentence is wider than an org row's ellipsized name.
const TRAY_STATUS_W = 260
const TRAY_LIST_PAD = 12

/** The spinning-arrows working icon matching AutorenewIcon and active agents. */
export const AUTORENEW_SVG =
  '<svg class="spin" viewBox="0 0 24 24" width="13" height="13" fill="currentColor" aria-hidden="true">' +
  '<path d="M12 6v3l4-4-4-4v3c-4.42 0-8 3.58-8 8 0 1.57.46 3.03 1.24 4.26L6.7 14.8c-.45-.83-.7-1.79-.7-2.8 0-3.31 2.69-6 6-6m6.76 1.74L17.3 9.2c.44.84.7 1.79.7 2.8 0 3.31-2.69 6-6 6v-3l-4 4 4 4v-3c4.42 0 8-3.58 8-8 0-1.57-.46-3.03-1.24-4.26"/>' +
  '</svg>'

/** The popup's complete document. One CSS grid holds every row and each row
 *  is a `subgrid`, so all three columns align ACROSS rows (an INDEPENDENT
 *  grid per row would size its own columns) while the row itself is still a
 *  single box. The spinner cell exists in every row — the animation only when
 *  that org is active — so names start flush.
 *
 *  ⚠ THE ROW IS ONE BOX ON PURPOSE (user bug 2026-09-17). The rows used to be
 *  `display: contents` and the highlight was painted on each CELL. Because
 *  the grid centred its items instead of stretching them, the empty activity
 *  cell of an idle org was only its own 10px of padding tall while the name
 *  and count cells were the full 28px — so a highlighted row rendered as a
 *  short stub block beside a tall one, the "two-section split" the user
 *  reported. A subgridded row keeps the cross-row alignment the columns need
 *  and gives the highlight ONE element to paint: one wide rounded rectangle
 *  spanning activity, name and count, with no internal seam in any state. */
export function trayListHtml(rows: OrgActivityRow[] | null, theme?: VisualTheme | string | null, softwareDrawing = false): string {
  const accent = themeAccent(theme)
  const gutter = (rows?.length ?? 0) > TRAY_MAX_VISIBLE_ROWS ? 'stable' : 'auto'
  const body = rows === null
    ? '<div class="empty">The organization list is unavailable.</div>'
    : rows.length === 0
      ? '<div class="empty">No organizations yet.</div>'
      : '<div class="list" tabindex="0" autofocus role="navigation" aria-label="Organizations">' + rows.map(r => {
        // an organization on a remote engine: its engine's name after its own, and no numbers
        // while the link is not connected (they would be the last ones it sent)
        const away = r.remote && !r.remote.connected
        const where = r.remote ? ` — on ${escapeHtml(r.remote.name)} (remote engine)${away ? ', not connected' : ''}` : ''
        return `<a class="row${r.attention > 0 ? ' attn' : ''}" href="${TRAY_NAV_PREFIX}${escapeHtml(r.slug)}"` +
        ` title="${escapeHtml(r.name)}${away ? '' : ` — ${r.working} active / ${r.live} hired`}` +
        `${r.attention > 0 ? ` — ${r.attention} need${r.attention === 1 ? 's' : ''} your attention` : ''}${where}">` +
        // an org with things waiting on the user: its number takes the spinner's cell
        `<span class="act">${r.attention > 0 ? `<b class="badge">${r.attention > 99 ? '99+' : r.attention}</b>`
          : r.working > 0 ? AUTORENEW_SVG : ''}</span>` +
        `<span class="name">${escapeHtml(r.name)}${r.remote ? `<i class="on"> · ${escapeHtml(r.remote.name)}</i>` : ''}</span>` +
        `<span class="ct">${away ? '–' : `${r.working}/${r.live}`}</span></a>` }).join('') + '</div>'
  return '<!doctype html><html><head><meta charset="utf-8">' +
    '<meta http-equiv="Content-Security-Policy" content="default-src \'none\'; style-src \'unsafe-inline\'">' +
    '<style>' +
    `:root{color-scheme:dark;--accent:${accent}}*{box-sizing:border-box;margin:0;padding:0}` +
    'html,body{height:100%;background:#181818;color:#dedede;overflow:hidden}' +
    'body{font:13px \'Segoe UI\',system-ui,sans-serif;border:1px solid #333;padding:5px}' +
    `.list{display:grid;grid-template-columns:minmax(18px,max-content) minmax(0,1fr) max-content;line-height:${TRAY_ROW_H - 10}px;` +
    `height:100%;overflow-y:auto;scrollbar-gutter:${gutter};scroll-snap-type:y mandatory;outline:none}` +
    '.row{display:grid;grid-column:1/-1;grid-template-columns:subgrid;align-items:center;' +
    'border-radius:6px;padding:5px 0;color:inherit;text-decoration:none;cursor:default;scroll-snap-align:start}' +
    '.row>span{padding:0 5px;white-space:nowrap;min-width:0}' +
    '.row:hover{background:color-mix(in srgb,var(--accent) 10%,transparent);color:#f0f0f0}' +
    '.row:focus-visible{background:color-mix(in srgb,var(--accent) 15%,transparent);color:#fff;outline:none}' +
    '.name{overflow:hidden;text-overflow:ellipsis}' +
    '.ct{text-align:right;font-variant-numeric:tabular-nums;color:#9a9a9a}' +
    '.on{font-style:normal;color:#9a9a9a}' +
    '.act{display:inline-flex;align-items:center;justify-content:center}' +
    '.row.attn{background:color-mix(in srgb,var(--accent) 14%,transparent);color:#fff}' +
    '.row.attn .name{font-weight:600}' +
    '.badge{display:inline-flex;align-items:center;justify-content:center;min-width:16px;height:16px;padding:0 4px;' +
    'border-radius:8px;background:var(--accent);color:#181818;font-size:10.5px;font-weight:700;line-height:1}' +
    '.spin{display:inline-block;line-height:1;color:var(--accent);animation:actspin 1.6s linear infinite;flex:none}' +
    // without a graphics card a smooth turn costs a frame at every refresh (renderer/src/slowmotion.ts)
    (softwareDrawing ? '.spin{animation-timing-function:steps(12,end)}' : '') +
    '@keyframes actspin{to{transform:rotate(360deg)}}' +
    `.empty{height:${TRAY_ROW_H}px;display:flex;align-items:center;padding:0 7px;` +
    'white-space:nowrap;line-height:18px;color:#9a9a9a}' +
    '</style></head><body>' + body + '</body></html>'
}

/** Where the popup goes: horizontally centred on the tray icon, above it when
 *  the taskbar is at the bottom (the normal case), below when there is no
 *  room above — always clamped inside the icon's display work area. */
export function popupBounds(anchor: Rect, workArea: Rect, rowCount: number): Rect {
  const available = Math.min(workArea.height, Math.round(workArea.height * 0.6))
  const visibleRows = Math.min(Math.max(rowCount, 1), TRAY_MAX_VISIBLE_ROWS,
    Math.max(1, Math.floor((available - TRAY_LIST_PAD) / TRAY_ROW_H)))
  const height = Math.min(workArea.height, visibleRows * TRAY_ROW_H + TRAY_LIST_PAD)
  const width = Math.min(workArea.width, rowCount > 0 ? TRAY_LIST_W : TRAY_STATUS_W)
  let x = Math.round(anchor.x + anchor.width / 2 - width / 2)
  x = Math.max(workArea.x, Math.min(x, workArea.x + workArea.width - width))
  let y = anchor.y - height - 4
  if (y < workArea.y) y = anchor.y + anchor.height + 4
  y = Math.max(workArea.y, Math.min(y, workArea.y + workArea.height - height))
  return { x, y: Math.round(y), width, height }
}

// shortcuts.ts — every keyboard shortcut Orgtree binds, as data.
//
// User 2026-10-14: "we need a keyboard shortcuts explainer somewhere in the
// app"; ruled a "Keyboard shortcuts" section in App settings only (no
// overlay, no tray or menu entry). The section renders this list.
//
// ⚠ THIS LIST IS CHECKED AGAINST THE SOURCE (tests/shortcuts.test.tsx). The
// test scans renderer/src and main for key literals (`e.key === 'Escape'`,
// `[...].includes(e.key)`, menu `accelerator:`) and fails both ways: a key a
// file binds with no entry naming that file, and an entry whose key its
// listed files no longer bind. A new binding therefore lands with its entry,
// or as a BUILTIN below with the reason it is not worth showing.
//
// Keys are written as combos: `Mod` is Ctrl (⌘ on macOS), then `Alt`,
// `Shift`, and the KeyboardEvent key name ('Escape', 'ArrowUp', 'N', 'Space').
// `A-Z` is "type a letter" (typeahead). `sources` are paths from
// apps/desktop.

import type { EnterKeyBehavior } from './composerkeys'
import { desktop, isWindowsDesktop } from './desktop'
import { APP_FKEYS, ORG_NAV_KEYS } from './shell/appshortcuts'

export interface Shortcut {
  /** alternatives; each is one combo, e.g. 'Alt+ArrowUp' */
  keys: string[]
  action: string
  /** a short condition, e.g. "on the first line" */
  note?: string
  sources: string[]
}

export interface ShortcutGroup {
  title: string
  items: Shortcut[]
}

const R = (file: string) => `renderer/src/${file}`

/** Keyboard literals that the inventory scanner sees but that are not app
 * commands. EPIC Mode only turns these events into optional audiovisual cues;
 * it does not consume them or change the focused control. Keep these explicit
 * so future real shortcuts in the same file still need a user-facing entry. */
export const NON_SHORTCUT_BINDINGS = [{
  source: R('epic/director.ts'),
  keys: ['Tab', 'Enter', 'Backspace', 'Delete', 'z', 'y', 'c', 'v', 'x'],
  reason: 'EPIC Mode visual and sound cues only; no app command or key behavior is bound.',
}] as const

/** The composer rows follow Display → Typing → Enter key, so the list shows
 *  what Enter does on this machine rather than both readings at once. */
export function shortcutGroups(enter: EnterKeyBehavior = 'send', windows = isWindowsDesktop()): ShortcutGroup[] {
  const composer = R('composerkeys.ts')
  return [
    { title: 'Anywhere', items: [
      { keys: ['Escape'], action: 'Close the topmost menu, pop-up or dialog',
        note: 'One at a time',
        sources: [R('canvas/shared.ts'), R('App.tsx'), R('canvas/OrgCanvas.tsx'),
          R('shell/menu.tsx'), R('canvas/lightbox.ts'), R('picker.tsx'),
          R('canvas/desk.tsx'), R('canvas/registermenu.tsx'),
          R('canvas/apps/ui.tsx'), R('canvas/apps/permissions.tsx'), R('canvas/apps/files-ui.tsx')] },
      { keys: ['Mod+Z'], action: 'Undo the latest action',
        note: 'Persistent move, hire, retire and settings history; not while typing in a field',
        sources: [R('undokeys.ts'), R('historyui.tsx'), R('toasts.tsx')] },
      { keys: ['Ctrl+Y', 'Mod+Shift+Z'], action: 'Redo the last undone action',
        note: 'Not while typing in a field', sources: [R('undokeys.ts'), R('historyui.tsx')] },
    ] },
    // F1-F10 and assigned Shift+F keys, the main window's function keys (usage-query-sol's
    // shell/appshortcuts.ts); its matcher reads the same table
    { title: 'Function keys', items: APP_FKEYS.map(({ keys, action }) =>
      ({ keys, action, sources: [R('shell/appshortcuts.ts')] })) },
    { title: 'Organization navigation', items: ORG_NAV_KEYS.map(({ keys, action, id }) =>
      ({ keys, action, sources: [R('shell/appshortcuts.ts')],
        note: id === 'switchboard' ? 'Physical S key, including Hebrew layouts.'
          : id === 'fitOrg' ? (windows ? 'Windows may reserve Alt+Shift / Alt+Space. No OS setting is changed.' : undefined)
          : id === 'previousAgent' ? 'Session history per org, up to 256 visits; skips unavailable agents.'
            : 'Projects are stops. With no focused desk, continue from the last live visible agent/project desk in this org. Outside editors, dropdowns, sliders, IME composition, dialogs and menus.' })) },
    { title: 'Desk tabs', items: [
      { keys: ['Alt+ArrowLeft', 'Alt+ArrowRight'], action: 'Previous or next displayed desk tab, wrapping',
        note: 'Agent and project desks; question cards keep their own Alt arrows; outside editors and widgets',
        sources: [R('canvas/deskshell.tsx')] },
    ] },
    { title: 'Writing a message', items: [
      enter === 'send'
        ? { keys: ['Enter', 'Mod+Enter'], action: 'Send', sources: [composer] }
        : { keys: ['Mod+Enter'], action: 'Send', sources: [composer] },
      { keys: enter === 'send' ? ['Shift+Enter'] : ['Enter'], action: 'New line',
        note: 'Change in Display → Typing', sources: [composer] },
      { keys: ['ArrowUp', 'ArrowDown'], action: 'Previous or next message you sent',
        note: 'Caret on the first or last line', sources: [R('canvas/desk.tsx'), R('canvas/projectdesk.tsx')] },
      { keys: ['Mod+Z'], action: 'Unsend the last message you sent',
        note: 'In an empty chat message box, until the recipient picks it up', sources: [R('canvas/mail.tsx')] },
      { keys: ['Alt+N'], action: 'Send as a notice (does not wake the agent)',
        note: 'Toggles', sources: [R('canvas/desk.tsx'), R('canvas/mail.tsx'), R('canvas/projectdesk.tsx')] },
      { keys: ['Alt+B'], action: 'Send to every agent under the project',
        note: 'Project desks and their presentation replies; toggles',
        sources: [R('canvas/projectdesk.tsx'), R('canvas/mail.tsx')] },
      { keys: ['Tab', 'Enter'], action: 'Complete the agent or project you are mentioning',
        note: 'In the list @ opens', sources: [R('canvas/agentmentions.tsx')] },
      { keys: ['ArrowUp', 'ArrowDown'], action: 'Choose a name to mention',
        note: 'In the list @ opens', sources: [R('canvas/agentmentions.tsx')] },
      { keys: ['Escape'], action: 'Close the mention list', sources: [R('canvas/agentmentions.tsx')] },
      { keys: ['Escape'], action: 'Cancel the reply you are preparing',
        sources: [R('canvas/desk.tsx'), R('canvas/projectdesk.tsx'), R('canvas/mail.tsx'), R('QuickChatBox.tsx')] },
    ] },
    { title: 'Project desk', items: [
      { keys: ['Enter'], action: "Fire the project's event", note: 'In the events tab message box',
        sources: [R('canvas/listenersdesk.tsx')] },
    ] },
    { title: 'Inbox', items: [
      { keys: ['Alt+ArrowUp', 'Alt+ArrowDown'], action: 'Previous or next message',
        sources: [R('canvas/mail.tsx')] },
    ] },
    { title: 'Presentations and tickets', items: [
      { keys: ['Alt+ArrowUp', 'Alt+ArrowDown'], action: 'Open the previous or next entry',
        note: 'In the focused panel; leaves editors and unfinished drafts alone',
        sources: [R('canvas/panelsteps.ts')] },
    ] },
    { title: 'Questions and requests', items: [
      { keys: ['Mod+Enter'], action: 'Submit the answer', sources: [R('canvas/asks.tsx')] },
      { keys: ['Alt+ArrowLeft', 'Alt+ArrowRight'], action: 'Previous or next question',
        sources: [R('canvas/asks.tsx')] },
      { keys: ['Alt+ArrowUp', 'Alt+ArrowDown'], action: 'Raise or lower a credit offer',
        sources: [R('canvas/asks.tsx')] },
    ] },
    { title: 'Docket', items: [
      { keys: ['Enter'], action: 'Open the top result', note: 'In the search box',
        sources: [R('canvas/docket.tsx')] },
      { keys: ['Escape'], action: 'Clear the search, or close view options',
        sources: [R('canvas/docket.tsx')] },
      { keys: ['ArrowUp', 'ArrowDown'], action: 'Choose a recipient', note: 'In the reply recipient list; type to narrow it',
        sources: [R('canvas/pickfield.tsx')] },
      { keys: ['Enter'], action: 'Pick the chosen recipient', note: 'In the reply recipient list',
        sources: [R('canvas/pickfield.tsx')] },
      { keys: ['Escape'], action: 'Close the recipient list', note: 'The window around it stays open',
        sources: [R('canvas/pickfield.tsx')] },
    ] },
    { title: 'Settings', items: [
      { keys: ['Mod+F'], action: 'Search this settings window', note: 'App, Org and Agent settings',
        sources: [R('canvas/settingssearch.tsx')] },
      { keys: ['ArrowUp', 'ArrowDown'], action: 'Choose a result', note: 'In the search box',
        sources: [R('canvas/settingssearch.tsx')] },
      { keys: ['Enter'], action: 'Open the chosen result', note: 'In the search box',
        sources: [R('canvas/settingssearch.tsx')] },
      { keys: ['Escape'], action: 'Clear the search', note: 'In the search box',
        sources: [R('canvas/settingssearch.tsx')] },
    ] },
    { title: 'Canvas', items: [
      { keys: ['Escape'], action: 'Cancel a drag', note: 'Agent, pin or window',
        sources: [R('canvas/OrgCanvas.tsx'), R('canvas/pins.tsx'), R('canvas/modalpin.tsx')] },
      { keys: ['Shift'], action: 'Place a pinned window freely, without snapping',
        note: 'Hold while dragging', sources: [R('canvas/pins.tsx'), R('canvas/modalpin.tsx')] },
      { keys: ['Escape'], action: 'Cancel a new agent you are drafting',
        sources: [R('canvas/cards.tsx')] },
      { keys: ['Enter'], action: 'Hire the drafted agent', note: 'Shift+Enter: new line in the charter',
        sources: [R('canvas/cards.tsx')] },
      { keys: ['Escape'], action: 'Cancel a new project you are drafting',
        sources: [R('canvas/newproject.tsx')] },
      { keys: ['Enter'], action: 'Create the drafted project', note: 'In the name or summary; Shift+Enter: new line in the summary',
        sources: [R('canvas/newproject.tsx')] },
      { keys: ['Escape'], action: 'Discard the project summary edit', note: 'While editing the summary',
        sources: [R('canvas/projectdesk.tsx')] },
    ] },
    { title: 'Attention view', items: [
      { keys: ['Escape'], action: 'Clear the selected row', note: 'With the queue focused',
        sources: [R('attention/AttentionQueue.tsx')] },
      { keys: ['ArrowLeft', 'ArrowRight'], action: 'Switch between canvas and attention',
        note: 'On the view switch', sources: [R('shell/modetoggle.tsx')] },
      { keys: ['ArrowUp', 'ArrowDown', 'Home', 'End'], action: 'Move through the queue or agent list',
        sources: [R('attention/AttentionQueue.tsx'), R('attention/AgentDeskPanel.tsx')] },
      { keys: ['ArrowLeft', 'ArrowRight', 'Home', 'End'], action: 'Resize the split',
        note: 'On the divider; hold Shift for bigger steps', sources: [R('attention/AttentionView.tsx')] },
    ] },
    { title: 'Quick chat', items: [
      { keys: ['Enter'], action: 'Hire a new agent and send', note: 'Single-line input; Shift+Enter does not submit',
        sources: [R('QuickChatBox.tsx')] },
      { keys: ['ArrowUp', 'ArrowDown', 'Enter'], action: 'Pick the superior', note: 'In the superior list',
        sources: [R('QuickChatBox.tsx')] },
      { keys: ['Escape'], action: 'Close the open picker', sources: [R('canvas/pickerpopover.tsx')] },
    ] },
    { title: 'Menus', items: [
      { keys: ['ArrowUp', 'ArrowDown', 'Home', 'End'], action: 'Move through the items',
        sources: [R('shell/menu.tsx'), R('canvas/contextmenu.tsx')] },
      { keys: ['ArrowRight'], action: 'Open a submenu',
        sources: [R('shell/menu.tsx'), R('canvas/contextmenu.tsx')] },
      { keys: ['Enter'], action: 'Run the item itself, not its submenu',
        note: 'On an item with a submenu', sources: [R('canvas/contextmenu.tsx')] },
      { keys: ['ArrowLeft', 'Escape'], action: 'Back out of a submenu',
        sources: [R('shell/menu.tsx'), R('canvas/contextmenu.tsx')] },
      { keys: ['Escape'], action: 'Close the tray pop-up', sources: ['main/index.ts'] },
    ] },
    // not 'Controls': that is the tab's own name since 2026-11-17
    { title: 'Other controls', items: [
      { keys: ['ArrowLeft', 'ArrowRight', 'ArrowUp', 'ArrowDown'], action: 'Move the logo crop square',
        note: 'With the crop square or a corner handle focused', sources: [R('canvas/SquareCrop.tsx')] },
      { keys: ['Shift+ArrowLeft', 'Shift+ArrowUp'], action: 'Shrink the logo crop square',
        note: 'With the crop square or a corner handle focused', sources: [R('canvas/SquareCrop.tsx')] },
      { keys: ['Shift+ArrowRight', 'Shift+ArrowDown'], action: 'Enlarge the logo crop square',
        note: 'With the crop square or a corner handle focused', sources: [R('canvas/SquareCrop.tsx')] },
      { keys: ['ArrowLeft', 'ArrowRight', 'ArrowUp', 'ArrowDown', 'Home', 'End'],
        action: 'Switch settings tabs', sources: [R('canvas/settingskit.tsx')] },
      { keys: ['ArrowLeft', 'ArrowRight', 'Home', 'End'], action: 'Change the effort level',
        sources: [R('canvas/effortbar.tsx')] },
      { keys: ['Backspace', 'Delete'], action: 'Clear a set effort level',
        sources: [R('canvas/effortbar.tsx')] },
      { keys: ['ArrowLeft', 'ArrowRight', 'Home', 'End'], action: 'Adjust a credit grant',
        note: 'Escape cancels', sources: [R('canvas/creditgrant.tsx')] },
    ] },
    { title: 'Text fields', items: [
      { keys: ['Mod+Z'], action: 'Undo text editing', sources: ['main/editmenu.ts'] },
      { keys: ['Ctrl+Y', 'Mod+Shift+Z'], action: 'Redo text editing', sources: ['main/editmenu.ts'] },
      { keys: ['Mod+X', 'Mod+C', 'Mod+V'], action: 'Cut, copy, paste',
        note: 'Also on the right-click menu', sources: ['main/editmenu.ts'] },
      { keys: ['Mod+A'], action: 'Select all', sources: ['main/editmenu.ts'] },
      { keys: ['Mod+Shift+V', 'Mod+Alt+Shift+V'], action: 'Paste as plain text',
        note: 'Rich editable text; platform convention', sources: ['main/editmenu.ts'] },
      { keys: ['Delete'], action: 'Delete selected text', sources: ['main/editmenu.ts'] },
    ] },
  ]
}

/** The canvas's mouse gestures, shown first in App settings > Controls (USER 2026-11-17 11:37:50Z
 *  m0713cad4efde: "document all these canvas mouse controls in the keyboard controls menu, and rename it to
 *  just \"controls\""). The key scan cannot see a gesture, so each row names a `marker` that a file in
 *  `sources` must still contain (tests/shortcuts.test.tsx). */
export interface MouseControl {
  gesture: string
  action: string
  note?: string
  sources: string[]
  marker: string
}
export const MOUSE_CONTROLS: MouseControl[] = [
  { gesture: 'Click', action: 'Open the desk of an agent, project or the switchboard',
    sources: [R('canvas/OrgCanvas.tsx')], marker: 'a plain click → walk to the desk' },
  { gesture: 'Middle click', action: 'Open the desk of an agent, project or the switchboard',
    note: 'Even over its buttons and links', sources: [R('canvas/OrgCanvas.tsx')], marker: 'middleClickRef.current(e, target)' },
  { gesture: 'Double middle click', action: 'Fit the whole org', note: 'Anywhere on the canvas',
    sources: [R('canvas/OrgCanvas.tsx')], marker: 'DOUBLE_MIDDLE_MS' },
  { gesture: 'Drag', action: 'Pan the canvas', note: 'On empty canvas',
    sources: [R('canvas/OrgCanvas.tsx')], marker: 'background pan' },
  { gesture: 'Middle drag', action: 'Pan the canvas', note: 'From anywhere, desks and pinned windows too',
    sources: [R('canvas/OrgCanvas.tsx')], marker: 'middlePanPointer.current = e.pointerId' },
  { gesture: 'Wheel', action: 'Zoom at the pointer', note: 'Over a desk it scrolls the desk instead',
    sources: [R('canvas/OrgCanvas.tsx')], marker: "addEventListener('wheel', onWheel" },
  { gesture: 'Drag', action: 'Move an agent and its team under another agent', note: 'Drop it on the new superior',
    sources: [R('canvas/OrgCanvas.tsx')], marker: 'dropTargetAt(toWorld(e), id)' },
  { gesture: 'Drag', action: 'Reorder an agent among its siblings', note: 'Drop it between two of them',
    sources: [R('canvas/OrgCanvas.tsx')], marker: 'ReorderMarker' },
  { gesture: 'Right-click', action: 'Open the menu of an agent, project or link',
    sources: [R('canvas/contextmenu.tsx')], marker: 'contextmenu' },
]

/** Bindings the scan finds that are not shown: each only gives a widget the
 *  keyboard behaviour any button, form or scroller already has. Listed so the
 *  test can tell them from a forgotten shortcut. */
export const BUILTIN: (Shortcut & { why: string })[] = [
  { keys: ['Enter', 'Space'], action: 'Activate a focused button-like item',
    why: 'role="button" and role="link" elements (a reply preview) answer Enter/Space like a <button>',
    sources: [R('App.tsx'), R('shell/statusbar.tsx'), R('shell/orgrows.tsx'),
      R('canvas/pins.tsx'), R('canvas/desk.tsx'), R('shell/menu.tsx'), R('canvas/replypreview.tsx'),
      R('canvas/mentionwrap.tsx')] },
  { keys: ['Enter'], action: 'Save a single-line field',
    why: 'Enter submits a one-line form field',
    sources: [R('canvas/accounts.tsx'), R('canvas/chartersettings.tsx'),
      R('canvas/openrouterkeys.tsx'), R('canvas/templates.tsx'), R('canvas/turnlimitssetting.tsx'),
        R('canvas/lsbrowser.tsx'), R('canvas/deskcount.tsx'), R('canvas/backups.tsx')] },
  { keys: ['Tab'], action: 'Move focus',
    why: 'keeps Tab inside a dialog, or closes a menu as focus leaves it',
    sources: [R('canvas/modals.tsx'), R('canvas/tempdesk.tsx'), R('shell/menu.tsx'),
      R('canvas/contextmenu.tsx')] },
  { keys: ['ArrowUp', 'ArrowDown', 'PageUp', 'PageDown', 'Home', 'End', 'Space'],
    action: 'Scroll a conversation',
    why: 'native scrolling; the desk only notes which way you scrolled',
    sources: [R('canvas/desk.tsx')] },
  { keys: ['ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight', 'Escape'],
    action: 'Arrow keys on a credit grant', why: 'same control as the Other controls row; vertical arrows mirror horizontal',
    sources: [R('canvas/creditgrant.tsx')] },
  { keys: ['ArrowUp', 'ArrowDown'], action: 'Vertical arrows on the effort level',
    why: 'mirror the horizontal arrows of the Other controls row', sources: [R('canvas/effortbar.tsx')] },
  { keys: ['Tab'], action: 'Move focus', why: 'the recipient list closes as focus leaves it',
    sources: [R('canvas/pickfield.tsx')] },
  { keys: ['ArrowDown'], action: 'Open the Orgtree menu', why: 'standard menu-button behaviour',
    sources: [R('shell/menu.tsx')] },
]

const MAC_NAMES: Record<string, string> = { Mod: '⌘', Alt: '⌥', Shift: '⇧' }
const NAMES: Record<string, string> = {
  Mod: 'Ctrl', Escape: 'Esc', ArrowUp: '↑', ArrowDown: '↓', ArrowLeft: '←', ArrowRight: '→',
  PageUp: 'Page Up', PageDown: 'Page Down', Delete: 'Del',
}

/** One combo as the keycaps to draw, with platform-correct modifier names. */
export function keyCaps(combo: string, mac: boolean): string[] {
  return combo.split('+').map(k => (mac && MAC_NAMES[k]) || NAMES[k] || k)
}

export function isMacPlatform(nav?: { platform?: string; userAgent?: string }): boolean {
  if (nav !== undefined) return /Mac/i.test(nav.platform || nav.userAgent || '')
  const p = desktop()?.platform
  if (typeof p === 'string' && p) return p === 'darwin'
  const current = typeof navigator === 'undefined' ? undefined : navigator
  return /Mac/i.test(current?.platform || current?.userAgent || '')
}

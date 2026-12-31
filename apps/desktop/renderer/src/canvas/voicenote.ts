// What a voice note is, and its Download in the menu of whatever it is shown in (USER 2026-12-31 me3c9dead366f).
import type { ToastFn } from '../types'
import type { MenuItem } from './contextmenu'
import { downloadFile } from './filedownload'

/** A recording made in Hubchat, by its name (Hubchat's lib/media.ts and hubchat-core media.rs). */
export const isVoiceNote = (name?: string | null): boolean => /^voice-note-\d+\.(m4a|webm|ogg)$/i.test(name ?? '')
/** What it is called where only a line of text fits. */
export const VOICE_NOTE = 'Voice note'

/** The voice note a press is on. Its player has no card, so every menu opened on it starts with Download (contextmenu.tsx). */
export function voiceNoteAt(target: EventTarget | null, within?: Element): HTMLElement | null {
  const el = (target as Element | null)?.closest?.('[data-voice-href]') as HTMLElement | null
  return el && (!within || within.contains(el)) ? el : null
}

export const voiceNoteEntry = (el: HTMLElement, toast?: ToastFn): MenuItem => {
  const href = el.dataset.voiceHref!, name = el.dataset.voiceName!, owner = el.ownerDocument
  return { label: 'Download', onSelect: () => {
    downloadFile(owner, href, name).catch((e: Error) => toast?.([`error: ${e.message}`]))
  } }
}

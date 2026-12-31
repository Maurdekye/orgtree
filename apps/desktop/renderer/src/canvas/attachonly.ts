import { isVoiceNote, VOICE_NOTE } from './voicenote'

/** A MESSAGE THAT IS ONLY FILES HAS NO TEXT LINE (USER 2026-11-26 m2b7a281ca223: "if i send just a picture
 *  with no message, dont say "(file attached)" in the message"). Composers send such a message with an empty
 *  text; earlier versions sent this placeholder instead, so mail already saved with it renders the same way. */
export const OLD_ATTACHMENT_PLACEHOLDER = '(file attached)'

/** Whether `body` is no text of its own beside `attachments`: empty, or the old placeholder, on a message that
 *  carries at least one file. A message that says "(file attached)" with no file keeps its words. */
export function attachmentOnlyBody(body: unknown, attachments: unknown): boolean {
  if (!Array.isArray(attachments) || attachments.length === 0 || typeof body !== 'string') return false
  const t = body.trim()
  return t === '' || t === OLD_ATTACHMENT_PLACEHOLDER
}

/** What a message without text is called in a list row and a quote: by its file, or by how many it has. A voice note's
 *  file name says nothing, so it is "Voice note" (USER 2026-12-31 me3c9dead366f). Empty without files. */
export function filesLine(files: readonly { name?: string | null }[]): string {
  if (files.length !== 1) return files.length ? `${files.length} files` : ''
  const name = files[0]!.name
  return isVoiceNote(name) ? VOICE_NOTE : name || 'a file'
}

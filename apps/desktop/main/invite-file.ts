// main/invite-file.ts — OS double-click / Open With handling for `.mailhub-invite`
// files (USER 2026-12-15 mee4bf758c437, md7d75b5017b3; docket
// secure-hubs-one-step-invite-files-open-the-file-t).
//
// Reads the file in the main process with a strict 16 KiB cap and passes the
// text to the renderer confirm dialog via the held `open-invite-file` event.
// Never logs file contents or invite secrets, and never auto-redeems without
// explicit confirmation in the renderer.
import fs from 'node:fs'
import path from 'node:path'

export const INVITE_FILE_EXT = '.mailhub-invite'
export const INVITE_FILE_MAX_BYTES = 16 * 1024

export interface InviteFileOpenPayload {
  fileName: string
  content?: string
  error?: string
  defaultOrg?: string | null
}

/** True when `arg` looks like a `.mailhub-invite` file path argument (never a flag or URL). */
export function isInviteFileArg(arg: string): boolean {
  if (typeof arg !== 'string') return false
  const trimmed = arg.trim()
  if (!trimmed || trimmed.startsWith('-') || /^[a-z][a-z0-9+.-]*:\/\//i.test(trimmed)) return false
  return trimmed.toLowerCase().endsWith(INVITE_FILE_EXT)
}

/** Extract a single `.mailhub-invite` file path from `process.argv` or a
 *  `second-instance` command line, skipping the executable path at index 0. */
export function inviteFilePathFromArgv(argv: readonly string[]): string | null {
  const matches = argv.slice(1).filter(isInviteFileArg)
  if (matches.length !== 1) return null
  return matches[0]!.trim()
}

/** Read a `.mailhub-invite` file safely with a 16 KiB hard cap.
 *  Never logs or echoes file contents into error strings. */
export function readInviteFilePayload(filePath: string): InviteFileOpenPayload {
  const fileName = path.basename(filePath) || 'invite.mailhub-invite'
  let fd: number | undefined
  try {
    const stat = fs.statSync(filePath)
    if (!stat.isFile()) {
      return { fileName, error: 'That path is not a regular invite file.' }
    }
    if (stat.size > INVITE_FILE_MAX_BYTES) {
      return { fileName, error: `This invite file is too large (maximum ${INVITE_FILE_MAX_BYTES / 1024} KiB).` }
    }
    fd = fs.openSync(filePath, 'r')
    const buf = Buffer.alloc(INVITE_FILE_MAX_BYTES + 1)
    let total = 0
    while (total < buf.length) {
      const n = fs.readSync(fd, buf, total, buf.length - total, null)
      if (n <= 0) break
      total += n
    }
    if (total > INVITE_FILE_MAX_BYTES) {
      return { fileName, error: `This invite file is too large (maximum ${INVITE_FILE_MAX_BYTES / 1024} KiB).` }
    }
    const content = buf.subarray(0, total).toString('utf8')
    return { fileName, content }
  } catch (err) {
    const code = (err as NodeJS.ErrnoException | null)?.code
    if (code === 'ENOENT') return { fileName, error: 'That invite file could not be found.' }
    if (code === 'EACCES' || code === 'EPERM') return { fileName, error: 'Orgtree does not have permission to read that invite file.' }
    return { fileName, error: 'Orgtree could not read that invite file.' }
  } finally {
    if (fd !== undefined) {
      try { fs.closeSync(fd) } catch { /* ignore */ }
    }
  }
}

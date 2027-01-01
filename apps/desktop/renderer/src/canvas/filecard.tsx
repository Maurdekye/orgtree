import type { MailAttachment } from '../types'
import { fileUrl } from '../api'
import { DownloadIcon } from '../icons'
import { fmtBytes, ImgCardCaption, isImg } from './img'
import { openLightbox } from './lightbox'
import { InviteCard, isInviteFile } from './invitecard'
import { MediaCard, mediaFormat } from './media'

/** Download-card renderer for transcript deliveries; Files uses compact rows. */
export function SentFileCard({ slug, nid, file, eventId, quote }: {
  slug: string; nid: string; file: Pick<MailAttachment, 'name' | 'path' | 'bytes'> & { note?: string | null }
  eventId?: string; quote?: string
}) {
  const href = fileUrl(slug, nid, file.path!)
  const reply = { 'data-reply-event': eventId ?? '', 'data-reply-quote': quote ?? '' }
  const plain = (why?: string, marks: Partial<typeof reply> = reply) => <a className="filecard" {...marks} href={href} download={file.name ?? undefined} title="download">
    <DownloadIcon fontSize="inherit" className="fc-ico" />
    <span className="fc-body"><span className="fc-name">{file.name}</span>
      <span className="dim"> · {fmtBytes(file.bytes)}</span>
      {why && <span className="fc-note">{why}</span>}
      {file.note && <span className="fc-note">{file.note}</span>}
    </span>
  </a>
  return mediaFormat(file.name) ? <div {...reply}><MediaCard href={href} name={file.name ?? 'file'} bytes={file.bytes} note={file.note} /></div>
    : isImg(file.name) ? <div className="filecard imgcard" {...reply}>
    <img className="imgcard-img" src={href} alt={file.name ?? ''} loading="lazy"
      title={`${file.name} — click to view`}
      onClick={e => openLightbox(href, { name: file.name, download: href }, e.currentTarget.ownerDocument)} />
    <ImgCardCaption name={file.name} bytes={file.bytes} href={href} note={file.note} />
  </div> : isInviteFile(file.name, file.bytes, href) ? <div {...reply}>
    <InviteCard href={href} name={file.name!} note={file.note} fallback={why => plain(why, {})} /></div> : plain()
}

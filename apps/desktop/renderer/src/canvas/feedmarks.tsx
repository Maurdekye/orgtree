// canvas/feedmarks.tsx — the feed's hexagon and its two neutral badges (Orgtree 4.14.0; feeds design rev 14
// sections 5.4, 5.5 and 6.4, and the mockup's own drawing).
//
// A FEED IS A FLAT HEXAGON (USER rulings: "we'll go with the hexagon"; "tilt the hexagon background by half a symmetry
// turn so that the flat faces are on the top and bottom"): a regular hexagon with flat edges at top and bottom and
// points left and right, the corners rounded the way the mockup rounds them (its polygon stroked with round joins).
// It carries the feed's picture, cropped to the shape, or its initials. People are circles and orgs rounded squares,
// so a feed with a person's photo still doesn't look like that person. Here it is drawn as a CSS mask over one
// element (feeds.css `.feed-hex`), so the picture and the tint take the same rounded outline in React and in the
// Markdown walk's DOM chips alike.
//
// THE BADGES ("use the crossed bell and bell"): in Orgtree's hub connection list the bell (`--ink-strong`) means at
// least one agent of the org is subscribed wakefully, the crossed bell (`--dim`) anything else (6.4). Both neutral,
// never the accent colour. The glyphs are Material's Notifications and NotificationsOff, the paths the mockup draws.
import { netInitials } from './netmentions'

/** Hubchat's initials (5.1: "from the display name, or from the slug"): netmentions' verbatim copy of Hubchat's
 *  format.initials, on the name, else on the slug (its hyphens split words: `release-notes` is RN). */
export function feedInitials(name: string | null | undefined, slug: string): string {
  return netInitials((name ?? '').trim() || slug)
}

/** The hexagon, as React: `picture` is a data URL (cropped to the shape), else the initials, drawn by CSS from
 *  `data-initials` so the text around it (a chip's name, a copy of it) stays exactly the name. `size` picks the
 *  list's 24 px form; without it the mark is text-sized. `chip`: the mention chip's inverted form (6.1). */
export function FeedHex({ initials, picture, size, chip }: {
  initials: string
  picture?: string | null
  size?: 'row'
  chip?: boolean
}) {
  return (
    <span className={feedHexClass(!!picture, size, chip)} aria-hidden="true" data-initials={picture ? undefined : initials}>
      {picture ? <img src={picture} alt="" draggable={false} /> : null}
    </span>
  )
}

const feedHexClass = (picture: boolean, size?: 'row', chip?: boolean) =>
  'feed-hex' + (picture ? ' feed-hex-picture' : ' feed-hex-letters') + (size ? ` feed-hex-${size}` : '') + (chip ? ' feed-hex-chip' : '')

/** The same hexagon as DOM, for chips the Markdown walk builds (refmd.tsx). Never parses markup. */
export function createFeedHexEl(doc: Document, initials: string, picture?: string | null, chip?: boolean): HTMLElement {
  const span = doc.createElement('span')
  span.className = feedHexClass(!!picture, undefined, chip)
  span.setAttribute('aria-hidden', 'true')
  if (picture) {
    const img = doc.createElement('img')
    img.src = picture
    img.alt = ''
    img.draggable = false
    span.appendChild(img)
  } else span.setAttribute('data-initials', initials)
  return span
}

// Material Notifications and NotificationsOff, as the mockup draws them (feeds-mockup.html i-bell, i-belloff)
export const BELL_PATH = 'M12 22c1.1 0 2-.9 2-2h-4c0 1.1.89 2 2 2zm6-6v-5c0-3.07-1.64-5.64-4.5-6.32V4c0-.83-.67-1.5-1.5-1.5s-1.5.67-1.5 1.5v.68C7.63 5.36 6 7.92 6 11v5l-2 2v1h16v-1l-2-2z'
export const BELL_OFF_PATH = 'M20 18.69L7.84 6.14 5.27 3.49 4 4.76l2.8 2.8v.01c-.52.99-.8 2.16-.8 3.42v5l-2 2v1h13.73l2 2L21 19.72l-1-1.03zM12 22c1.11 0 2-.89 2-2h-4c0 1.11.89 2 2 2zm6-7.32V11c0-3.08-1.64-5.64-4.5-6.32V4c0-.83-.67-1.5-1.5-1.5s-1.5.67-1.5 1.5v.68c-.15.03-.29.08-.42.12-.1.03-.2.07-.3.11h-.01c-.01 0-.01 0-.02.01-.23.09-.46.2-.68.31 0 0-.01 0-.01.01L18 14.68z'

/** The words a feed's badge means, as its hover and its accessible name. */
export const FEED_BELL_WORD = 'Subscribed wakefully'
export const FEED_BELL_OFF_WORD = 'No agent subscribed wakefully'

/** A feed's badge in the connection list, where a client has its presence dot: the bell when an agent of the org is
 *  subscribed wakefully, the crossed bell otherwise (6.4). `title` overrides the hover. */
export function FeedBell({ wakeful, title }: { wakeful: boolean; title?: string }) {
  const word = title ?? (wakeful ? FEED_BELL_WORD : FEED_BELL_OFF_WORD)
  return (
    <span className={'feed-bell ' + (wakeful ? 'on' : 'off')} role="img" aria-label={word} title={word}>
      <svg viewBox="0 0 24 24" focusable="false" aria-hidden="true"><path d={wakeful ? BELL_PATH : BELL_OFF_PATH} /></svg>
    </span>
  )
}

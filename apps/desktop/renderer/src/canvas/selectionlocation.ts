import { createContext } from 'react'
import { verifySelectionProjection } from './selectionprojection'
import type { SourceIdentity, SourcePart } from '../replySelection'
import type { SelectionSource } from './replyselection'
import { sourceDomRange } from './selectionmap'
import { FEED_SHOW, type FeedShow } from '../popout'

/** The desk a part or a quote is drawn in: one object per mounted desk. */
export type SelectionDesk={ org: string; agent: string; generation: number }
export const TranscriptSelectionContext = createContext<SelectionDesk | null>(null)

const eventName='orgtree-selection-location'
type Location={key:string;target:SourceIdentity;part:SourcePart;hash:string;start:number;end:number;at:number;desk:SelectionDesk|null}
const pending=new WeakMap<Document,Location>()
/** One agent's chat may be open twice in a window (its desk on the canvas behind its pinned desk), and both draw the
 *  part. The click belongs to the desk it was made in: the other copy leaves it alone. */
const otherCopy=(wanted:Location,desk:SelectionDesk|null)=>!!wanted.desk&&!!desk&&wanted.desk!==desk&&wanted.desk.org===desk.org&&wanted.desk.agent===desk.agent
/** Every part on screen. One mail may be open in the mail window and drawn in a desk as well: the copy where the click
 *  was made (that desk, or outside every desk) goes first, and any other answers only when there is none. */
const parts=new Set<{root:HTMLElement;desk:SelectionDesk|null;key:()=>string}>()
const nearer=(wanted:Location,desk:SelectionDesk|null,doc:Document)=>wanted.desk!==desk
  &&[...parts].some(p=>p.desk===wanted.desk&&p.root.isConnected&&p.root.ownerDocument===doc&&p.key()===wanted.key)
function key(target:SourceIdentity,part:SourcePart) {
  // A mail's text is the mail's, however the quote names it: by its id, as a mail, or by the chat event that delivered it
  // (a sent reply's form). Compared as three names, a click never got past the message to the passage.
  const mail=typeof target==='string'?target:'kind'in target?target.kind==='mail'?target.id:undefined:part.part.startsWith('mail.')?target.mail_id:undefined
  const identity=typeof target==='string'||mail!==undefined?['mail',mail]:'source_event_ref'in target
    ? ['event',target.source_event_ref.org,target.source_event_ref.agent,target.source_event_ref.generation,target.source_event_ref.eventId,target.mail_id??'']
    : [target.kind==='presentation'?'document':target.kind,target.org,'slug'in target?target.slug:target.id]
  return JSON.stringify([identity,part.part,part.tool_id??'',part.pointer??'',part.role??'value',part.entry??null])
}
export function requestSelectionLocation(doc:Document,target:SourceIdentity,part:SourcePart,hash:string,start:number,end:number,desk:SelectionDesk|null=null) {
  pending.set(doc,{key:key(target,part),target,part,hash,start,end,at:Date.now(),desk})
  doc.dispatchEvent(new (doc.defaultView?.Event??Event)(eventName))
}
export function listenSelectionLocation(root:HTMLElement,source:SelectionSource,desk:SelectionDesk|null=null) {
  const doc=root.ownerDocument;let active=true
  const part={root,desk,key:()=>key(source.target,source.part)};parts.add(part)
  const locate=()=>{
    const wanted=pending.get(doc)
    if(!wanted||Date.now()-wanted.at>15000||wanted.key!==part.key()||otherCopy(wanted,desk)||nearer(wanted,desk,doc))return
    const offset=source.offset??0,shown=source.shown??source.text
    if(wanted.start<offset||wanted.end>offset+[...shown].length)return
    void verifySelectionProjection(source,wanted.hash).then(()=>{
      if(!active||!root.isConnected||pending.get(doc)!==wanted)return
      let revealed=false
      for(let owner:Element|null=root;owner&&owner!==doc.body;owner=owner.parentElement){
        const selector=owner.matches('.docket-detail-section-body[hidden]') ? '.docket-detail-toggle[aria-expanded="false"]'
          : owner.matches('.docket-desc-fold.folded') ? '.docket-desc-toggle[aria-expanded="false"]'
          : owner.matches('.turn-mail-preview.folded') ? '.turn-mail-toggle[aria-expanded="false"]' : null
        if(selector){const button=(owner.matches('.docket-detail-section-body')?owner.parentElement:owner)?.querySelector<HTMLButtonElement>(selector);if(button){button.click();revealed=true}}
        if(owner instanceof doc.defaultView!.HTMLDetailsElement&&!owner.open){owner.open=true;revealed=true}
      }
      if(revealed){doc.defaultView?.requestAnimationFrame(locate);return}
      const range=sourceDomRange(root,shown,wanted.start-offset,wanted.end-offset,source.format)
      if(!range){
        const thought=root.querySelector<HTMLButtonElement>('.thoughtline[title="read the thought process"]')
        if(thought){thought.click();doc.defaultView?.requestAnimationFrame(locate)}
        return
      }
      pending.delete(doc)
      const selection=doc.getSelection();selection?.removeAllRanges();selection?.addRange(range)
      // Scroll only the owning overflow surface, never the canvas or every ancestor as scrollIntoView would.
      // Fold/paging remains the caller's route. Inside a feed that follows its newest item, that is each box around
      // the passage that scrolls by itself (tool output, also one inside this part), then the feed: it owns its
      // scrollTop, so it makes the jump itself, and holds the passage.
      if(typeof range.getBoundingClientRect!=='function')return
      const feed=root.closest('[data-follow]'),from=range.commonAncestorContainer
      for(let owner=from.nodeType===1?from as Element:from.parentElement;owner&&owner!==doc.body;owner=owner.parentElement){
        if(!/(auto|scroll)/.test(doc.defaultView!.getComputedStyle(owner).overflowY))continue
        const Custom=doc.defaultView?.CustomEvent??CustomEvent
        if(owner===feed&&!owner.dispatchEvent(new Custom<FeedShow>(FEED_SHOW,{cancelable:true,detail:{root,at:range}})))break
        // (rects are in screen pixels, scrollTop in layout pixels: a desk on the canvas is scaled)
        const box=range.getBoundingClientRect(),view=owner.getBoundingClientRect(),tall=(owner as HTMLElement).offsetHeight,k=tall&&view.height?view.height/tall:1
        owner.scrollTop+=(box.top-view.top+box.height/2)/k-owner.clientHeight/2
        if(!feed||owner===feed)break
      }
    }).catch(()=>{/* The retained quote stays readable when the projection changed. */})
  }
  doc.addEventListener(eventName,locate);locate()
  return()=>{active=false;parts.delete(part);doc.removeEventListener(eventName,locate)}
}

/** A folded tool has no input DOM until opened. Reveal its retained call by
 * exact event/tool identity, then the mounted part performs digest validation. */
export function listenSelectionReveal(doc:Document,target:SourceIdentity,tool:string,reveal:()=>void,desk:SelectionDesk|null=null) {
  const check=()=>{const wanted=pending.get(doc);if(!wanted||Date.now()-wanted.at>15000||wanted.part.tool_id!==tool||otherCopy(wanted,desk))return
    if(key(wanted.target,{part:wanted.part.part})===key(target,{part:wanted.part.part}))reveal()}
  doc.addEventListener(eventName,check);check();return()=>doc.removeEventListener(eventName,check)
}

import { useEffect, useRef, useState } from 'react'
import { getReaderAvailability } from '../api'
import type { ReaderAvailability } from '../api'
import { onLiveBump } from '../livebus'
import { useOrgCommits } from '../recordsession'
import { useDeskMemory } from './desktabs'

/** Display availability follows the list's Show options, never its search or
 * badge count. An active tab stays available until the reader leaves it. */
export function deskReaderVisible(tab:string,shown:string,available:boolean | undefined):boolean {
  return tab===shown || available===true
}
/** The agent desk's Files tab: hidden with no delivered file, by the same rule as Docket and Presented. Before the first answer
 *  it is hidden like them; an older engine's reply has no `files` fact and keeps the tab shown (4.5.10 behaviour). */
export function deskFilesVisible(shown:string,availability:ReaderAvailability | null | undefined):boolean {
  return shown==='files' || (!!availability && (availability.files===undefined || availability.files.own))
}
/** a desk asks again for the org's commits at most this often */
export const READER_LAG_MS = 2000
/** Which reader tabs have something in them. Asked again at once after a live bump (the user's own actions) and
 *  after a commit of the org (the next ones within READER_LAG_MS together, at its end), and every 15 s. The desk is drawn only when the answer changes: every open desk
 *  used to send its request, and draw itself twice, after every commit of the org. */
export function useDeskReaderAvailability(org:string,nid:string,archived=false,backlogged=false,retired=false) {
  const commits=useOrgCommits(org)
  const key=JSON.stringify([org,nid,archived,backlogged,retired])
  const [packet,setPacket]=useState<{key:string;value:ReaderAvailability} | null>(null)
  useEffect(()=>{
    let dead=false, shown='', issued=0, accepted=0, last=-Infinity, timer:ReturnType<typeof setTimeout> | null=null
    const read=()=>{
      if(timer)clearTimeout(timer)
      timer=null
      const seq=++issued
      // a failed read keeps the last confirmed answer
      void getReaderAvailability(org,nid,archived,backlogged,retired).then(value=>{
        if(dead || seq<accepted)return
        accepted=seq
        const said=JSON.stringify(value)
        // compared before the state is set: React may draw once more even for an update that changes nothing
        if(said!==shown){shown=said;setPacket({key,value})}
      },()=>{})
    }
    const again=()=>{
      if(timer)return
      const wait=last+READER_LAG_MS-Date.now()
      const go=()=>{last=Date.now();read()}
      if(wait<=0)go(); else timer=setTimeout(go,wait)
    }
    read()
    const every=setInterval(read,15000), offBump=onLiveBump(read), offCommit=commits.listen(again)
    return ()=>{dead=true; if(timer)clearTimeout(timer); clearInterval(every); offBump(); offCommit()}
  },[key,org,nid,archived,backlogged,retired,commits])
  return packet?.key===key ? packet.value : null
}
export function useDeskReaderTeam(org:string,nid:string,kind:'work'|'presented',
  rows:ReaderAvailability['work'] | undefined,active:boolean) {
  const [saved,save]=useDeskMemory(org,nid,kind==='work'?'work-team':'presented-team','auto',['auto','off','on'])
  const own=rows?.own
  // Arrival of own content ends the remembered manual opt-out. Do not move
  // an already-open reader merely because the default has changed.
  useEffect(()=>{if(own && saved==='off')save('auto')},[own,saved,save])
  const defaultTeam=saved==='on' || (!own && rows?.team===true && saved!=='off')
  const key=JSON.stringify([org,nid,kind])
  const hold=useRef({key,active:false,team:defaultTeam,ready:false})
  if(hold.current.key!==key)hold.current={key,active:false,team:defaultTeam,ready:false}
  if(!active)hold.current={key,active:false,team:defaultTeam,ready:!!rows}
  else if(!hold.current.active || !hold.current.ready)hold.current={key,active:true,team:defaultTeam,ready:!!rows}
  const team=active ? hold.current.team : defaultTeam
  const setTeam=(next:boolean)=>{
    hold.current={key,active,team:next,ready:true}
    save(next?'on':own?'auto':'off')
  }
  return {team,setTeam,ready:active ? hold.current.ready : !!rows}
}

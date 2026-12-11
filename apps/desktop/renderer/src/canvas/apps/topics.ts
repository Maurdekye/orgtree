import type {AppEventDeclaration} from './types'

/** App topics (4.11.0; engine domain/apps/topics.rs; USER 2026-12-11 m0429175d5e85 "lets actually
 *  just have it be an extension of events entirely"): an app event's name is a topic. A declared
 *  entry with filter:true is an MQTT topic filter, and the app may fire any name it matches; an
 *  entry without it is an exact event, matched literally as before. */
export const NAME_MAX=2048

/** MQTT 3.1.1 §4.7, as the engine's mqtt/topic.rs: `+` one level, `#` the rest (its parent too);
 *  a name starting with `$` only under a filter that does not start with a wildcard. */
export function topicMatches(filter:string,name:string):boolean{
  if(name.startsWith('$')&&(filter.startsWith('+')||filter.startsWith('#')))return false
  const f=filter.split('/'),t=name.split('/')
  for(let i=0;;i++){
    if(f[i]==='#')return true
    if(i>=f.length||i>=t.length)return i>=f.length&&i>=t.length
    if(f[i]!=='+'&&f[i]!==t[i])return false
  }
}

/** Whether the app may fire `name`: an exact declaration names it, or a filter declaration
 *  matches it (a name with `+` or `#` is never fired under a filter). */
export function firable(events:readonly AppEventDeclaration[],name:string):boolean{
  if(!name||[...name].length>NAME_MAX)return false
  const wild=name.includes('+')||name.includes('#')
  return events.some(e=>e.filter?!wild&&topicMatches(e.name,name):e.name===name)
}

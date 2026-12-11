import type {AppEventDeclaration} from './types'

/** App topics (4.11.0; engine domain/apps/topics.rs): an app event's name is a topic. A declared
 *  entry with filter:true is an MQTT topic filter, and the app may fire any name it matches.
 *  RED STAND-IN: exact names only. */
export const NAME_MAX=2048
export function topicMatches(filter:string,name:string):boolean{return filter===name}
export function firable(events:readonly AppEventDeclaration[],name:string):boolean{return events.some(e=>e.name===name)}

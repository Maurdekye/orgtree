// Provisional4.5 API: opaque HTML talks only to its bound host. No credential,
// arbitrary endpoint, caller identity or permission-decision method is exposed.
// Dedicated Workers may run locally built blob: scripts (user 2026-10-26:
// game-like background work); they inherit this policy, so no network either.
// The live channel (USER 2026-11-11 m27cc41f6b6d1) never opens it either: orgtree.net.connect asks the engine, which\n// holds the socket; messages come back by long poll through the same bridge.
// Internet access (USER 2026-10-26 m95c57abc95fb) never opens this policy:
// orgtree.net.fetch asks the engine, which makes the request for the app.
// Theme colors (USER 2026-10-27 m4e1fae02a0ca, m164909566caf) only flow IN:
// the host posts each change on the panel's own port; orgtree.theme reads them
// and a zero-specificity sheet defines the --orgtree-* variables (frametheme.ts).
// A repeat of the colors a panel already has (each connection repeats them)
// changes nothing and calls no onChange listener.
// storage.setItem and removeItem change one key: the host applies each in
// request order from the state revision it read, re-reading on a conflict, so
// calls in flight never drop each other's keys (4.5.0 review C11).
import {frameTheme,type FrameThemeSheet} from '../../frametheme'
export const PANEL_PROTOCOL = 'orgtree-panel-v1'
export const PANEL_CSP = "default-src 'none'; script-src 'unsafe-inline' data:; style-src 'unsafe-inline' data:; img-src data: blob:; media-src data: blob:; font-src data:; connect-src 'none'; frame-src 'none'; worker-src blob:; object-src 'none'; base-uri 'none'; form-action 'none'"
export interface PanelRequest {id:string;method:string;args:unknown}
export function panelRequest(event:MessageEvent,source:Window|null,channel:string):PanelRequest|null {
  if(!source || event.source!==source || event.origin!=='null')return null
  const d=event.data
  if(!d || typeof d!=='object' || Array.isArray(d) || d.protocol!==PANEL_PROTOCOL || d.channel!==channel)return null
  if(typeof d.id!=='string'||d.id.length>80||!d.id||typeof d.method!=='string'||d.method.length>80)return null
  if(Object.keys(d).some(k=>!['protocol','channel','id','method','args'].includes(k)))return null
  try{if(JSON.stringify(d).length>2*1024*1024+8192)return null}catch{return null}
  return{id:d.id,method:d.method,args:d.args}
}
export function panelDocument(html:string,channel:string,mediaSource?:string,theme:FrameThemeSheet=frameTheme()):string {
  // Prefix before ANY author markup: even a script placed before <head> must
  // follow the restrictive policy. Additional app CSP can only restrict it.
  const sdk=String.raw`(()=>{'use strict';const protocol='orgtree-panel-v1',channel=CHANNEL;
let ready=false,seq=0;const pending=new Map(),queued=[],listeners=new Map();
let palette=null,painted='';const themed=new Set(),sheet=typeof document==='object'&&document?document.createElement('style'):null;
const paint=(t,css)=>{const next=Object.freeze({colorScheme:t.colorScheme==='light'?'light':'dark',colors:Object.freeze({...(t.colors||{})})}),key=JSON.stringify([next,css]);if(key===painted)return false;painted=key;palette=next;if(sheet)sheet.textContent=css;return true};
{const first=THEME;paint(first.theme,first.css)}if(sheet)(document.head||document.documentElement).appendChild(sheet);
let transport;const hello=()=>{transport?.close();const link=new MessageChannel();transport=link.port1;transport.onmessage=e=>receive(e.data);transport.start();parent.postMessage({protocol,channel,id:'ready',method:'host.ready'},'*',[link.port2])};const handshake=setInterval(hello,250);hello();setTimeout(()=>clearInterval(handshake),30000);
const send=m=>{if(ready)parent.postMessage(m,'*');else queued.push(m)};
const call=(method,args)=>new Promise((resolve,reject)=>{if(pending.size>=64){reject(Error('Too many pending panel requests'));return}const id=String(++seq),timer=setTimeout(()=>{pending.delete(id);reject(Error('Panel request timed out'))},method==='engine.call'||method==='files.call'?150000:30000);pending.set(id,{resolve,reject,timer});send({protocol,channel,id,method,args})});
const on=(name,fn)=>{if(typeof fn!=='function')throw Error('Expected an event listener');if(!listeners.has(name))listeners.set(name,new Set());listeners.get(name).add(fn);return()=>listeners.get(name)?.delete(fn)};
const receive=d=>{if(!d||d.protocol!==protocol||d.channel!==channel)return;
if(d.kind==='ready'){clearInterval(handshake);if(!ready){ready=true;for(const m of queued.splice(0))parent.postMessage(m,'*')}return}
if(d.kind==='event'){for(const fn of listeners.get(d.name)||[])try{fn(d.payload)}catch{};return}
if(d.kind==='theme'){if(!d.theme||typeof d.theme!=='object'||typeof d.css!=='string')return;if(paint(d.theme,d.css))for(const fn of themed)try{fn(palette)}catch{};return}
const p=pending.get(d.id);if(!p)return;pending.delete(d.id);clearTimeout(p.timer);d.error?p.reject(Error(d.error)):p.resolve(d.result)};
const state=Object.freeze({get:()=>call('state.get'),set:value=>call('state.set',value),patch:value=>call('state.patch',value),onChange:fn=>on('state.changed',fn)});
const theme=Object.freeze({get:()=>palette,onChange:fn=>{if(typeof fn!=='function')throw Error('Expected a theme listener');themed.add(fn);return()=>themed.delete(fn)}});
const storage=Object.freeze({getItem:async key=>{const s=await state.get();return Object.prototype.hasOwnProperty.call(s,key)?s[key]:null},setItem:async(key,value)=>call('storage.setItem',{key:String(key),value}),removeItem:async key=>call('storage.removeItem',{key:String(key)}),clear:()=>state.set({})});
const files=Object.freeze({choose:()=>call('files.call',{action:'choose'}),open:(root,path)=>call('files.call',{action:'open',root,path}),read:(file,options={})=>call('files.call',{action:'read',file,offset:options.offset,limit:options.limit}),media:file=>call('files.call',{action:'media',file}),roots:()=>call('files.call',{action:'roots'}),grant:(scope,mode='read')=>call('files.call',{action:'grant',scope,mode}),list:(directory,options={})=>call('files.call',{action:'list',directory,after:options.after,limit:options.limit}),collection:(root,options={})=>call('files.call',{action:'list',root,after:options.after,limit:options.limit}),child:(directory,path)=>call('files.call',{action:'child',directory,path}),write:(directory,name,base64,options={})=>call('files.call',{action:'write',directory,name,base64,replace:options.replace??false}),delete:file=>call('files.call',{action:'delete',file})});
const b64=bytes=>{let s='';for(let i=0;i<bytes.length;i+=32768)s+=String.fromCharCode.apply(null,bytes.subarray(i,i+32768));return btoa(s)};
const unb64=text=>{const raw=atob(text),out=new Uint8Array(raw.length);for(let i=0;i<raw.length;i++)out[i]=raw.charCodeAt(i);return out};
const connect=async(url,options)=>{const protocols=options&&Array.isArray(options.protocols)?options.protocols.map(String):[];
const made=await call('engine.call',{action:'net.connect',args:{url:String(url),protocols}});const id=made.channel,messages=new Set(),states=new Set();let after=0,done=false,errors=0;
const emit=(set,value)=>{for(const fn of set)try{fn(value)}catch{}};
const finish=reason=>{if(done)return;done=true;emit(states,{state:'closed',reason,login:!!made.login})};
(async()=>{while(!done){try{const r=await call('engine.call',{action:'net.recv',args:{channel:id,after}});errors=0;for(const e of r.events||[]){after=e.seq;if(e.type==='message')emit(messages,e.text);else{const {seq,type,...change}=e;emit(states,change);if(e.state==='closed')done=true}}if(r.closed)done=true}catch{if(done)break;if(++errors>=5){finish('host');break}await new Promise(r=>setTimeout(r,Math.min(500*errors,5000)))}}})();
const listen=(set,fn,what)=>{if(typeof fn!=='function')throw Error('Expected a '+what+' listener');set.add(fn);return()=>set.delete(fn)};
return Object.freeze({onMessage:fn=>listen(messages,fn,'message'),onState:fn=>listen(states,fn,'state'),send:text=>call('engine.call',{action:'net.send',args:{channel:id,text:String(text)}}),close:async()=>{done=true;try{await call('engine.call',{action:'net.close',args:{channel:id}})}catch{}}})};
const net=Object.freeze({connect,fetch:async(input,init)=>{const request=new Request(input,init),method=request.method.toUpperCase(),bytes=method==='GET'||method==='HEAD'?null:new Uint8Array(await request.arrayBuffer());
const out=await call('engine.call',{action:'net.fetch',args:{url:request.url,method,headers:[...request.headers],...(bytes&&bytes.length?{body:b64(bytes)}:{})}});
const headers=new Headers();for(const [name,value] of out.headers||[])try{headers.append(name,value)}catch{}
const response=new Response(method==='HEAD'||[204,205,304].includes(out.status)?null:unb64(out.body||''),{status:out.status,headers});
Object.defineProperties(response,{url:{value:out.url},redirected:{value:!!out.redirected},login:{value:!!out.login}});return response}});
Object.defineProperty(window,'orgtree',{value:Object.freeze({version:1,state,storage,theme,files,net,on,events:Object.freeze({fire:(name,payload,options)=>call('engine.call',{action:'events.fire',args:options&&options.retain===true?{name,payload,retain:true}:{name,payload}})}),emit:(name,payload)=>call('event.emit',{name,payload}),call:(action,args)=>call('engine.call',{action,args})}),writable:false,configurable:false});
})();`.replace('CHANNEL',JSON.stringify(channel)).replace('THEME',()=>JSON.stringify({theme:theme.theme,css:theme.css}).replace(/</g,'\\u003c'))
  let csp=PANEL_CSP
  if(mediaSource){
    const url=new URL(mediaSource)
    if(!['http:','https:'].includes(url.protocol)||url.username||url.password||url.search||url.hash||!/^\/api\/orgs\/[^/]+\/apps\/media$/.test(url.pathname)||/[\s;<>"']/.test(url.href))throw Error('Invalid host media source.')
    csp=csp.replace('media-src data: blob:;',`media-src data: blob: ${url.href};`)
  }
  return '<!doctype html><meta http-equiv="Content-Security-Policy" content="'+csp+'"><meta name="referrer" content="no-referrer"><script>'+sdk+'</script>'+html.replace(/^\s*<!doctype[^>]*>/i,'')
}

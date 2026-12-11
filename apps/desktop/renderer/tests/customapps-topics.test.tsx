import {flush,inAct,mountView} from './harness'
import test from 'node:test'
import assert from 'node:assert/strict'
import vm from 'node:vm'
import {AppEvents,PanelFireEvent,PanelConnections} from '../src/canvas/apps/events'
import {AppActionClient} from '../src/canvas/apps/actions'
import {panelDocument} from '../src/canvas/apps/sdk'
import {firable,topicMatches} from '../src/canvas/apps/topics'
import {appDogTitle,appDogSummary} from '../src/canvas/appdog'
import type {CustomApp,CustomPanel} from '../src/canvas/apps/types'
import type {Watchdog} from '../src/types'

// App topics (4.11.0; docket app-topics-apps-publish-on-per-panel-mqtt-like-t). USER
// 2026-12-11 m0429175d5e85: "lets actually just have it be an extension of events
// entirely / replace them semantically. should be fully backwards compatible right";
// md18142502db7 "all recs, increase name limit to 2048 and app budget to 3600/min".
// A declared entry with filter:true is an MQTT topic filter: the app may fire any name it
// matches. An app_listener dog listens to an exact event_name or to a topic filter.
const tick=async()=>{for(let i=0;i<8;i++)await flush()}
const app={id:'sensors',name:'Sensors',description:'',rev:1,width:360,height:280,capabilities:['events.fire'],
  events:[{name:'ended',description:'A run ended'},{name:'sensors/#',filter:true,description:'Every sensor reading'},{name:'C#'}],permissions:{},created_by:'maker',updated_at:''} as CustomApp
const panel={id:'sensors-panel-1',app:'sensors',label:'Panel 1',rev:1,open:false,placement:{mode:'float' as const,x:0,y:0,width:360,height:280},used_at:'',event_seq:0,updated_at:''} as CustomPanel
const set=(el:HTMLInputElement|HTMLSelectElement|HTMLTextAreaElement,value:string,event:string)=>{Object.getOwnPropertyDescriptor(Object.getPrototypeOf(el),'value')!.set!.call(el,value);el.dispatchEvent(new window.Event(event,{bubbles:true}))}
function serve(t:{after:(fn:()=>void)=>void},listeners:object[]=[]){
  const calls:Record<string,any>[]=[],original=globalThis.fetch
  globalThis.fetch=async(raw,init)=>{const url=new URL(String(raw),'http://local'),input=init?.method==='POST'?JSON.parse(String(init.body)):JSON.parse(url.searchParams.get('request')??'{}');calls.push(input);let out:unknown
    if(input.action==='events')out={panel:panel.id,events:[],next_cursor:null,oldest_retained:null}
    else if(input.action==='fire_event')out={accepted:true,subscribers:1,event:'fire-1'}
    else if(input.action==='listeners')out={items:listeners,next_cursor:null}
    else if(input.action==='refs')out={apps:[],panels:[]}
    else throw Error('Unexpected '+input.action)
    return new Response(JSON.stringify(out),{headers:{'Content-Type':'application/json'}})}
  t.after(()=>{globalThis.fetch=original})
  return calls
}

test('topic filters match as MQTT filters, and an app fires only names its declarations match',()=>{
  assert.ok(topicMatches('sensors/#','sensors')&&topicMatches('sensors/#','sensors/a/b')&&topicMatches('a/+/c','a/b/c'))
  assert.ok(!topicMatches('a/+/c','a/b/c/d')&&!topicMatches('a/+','a')&&!topicMatches('#','$sys/x'))
  const events=app.events!
  assert.ok(firable(events,'ended')&&firable(events,'C#')&&firable(events,'sensors/kitchen/temp'))
  assert.ok(!firable(events,'rooms/x'),'no declaration matches')
  assert.ok(!firable(events,'sensors/+')&&!firable(events,'sensors/#'),'a wildcard is never a fired name under a filter')
  assert.ok(!firable([{name:'a/#'}],'a/b'),'an exact entry is literal')
  assert.ok(!firable(events,'x'.repeat(2049)))
})

test('App settings > Events marks a topic filter',async t=>{
  const view=await mountView(<AppEvents app={app}/>,e=>e);t.after(()=>view.unmount())
  const items=[...view.el.querySelectorAll<HTMLElement>('ul[aria-label="Declared events"] > li')]
  assert.equal(items.length,3)
  const mark=(li:HTMLElement)=>li.querySelector('.custom-app-event-filter')
  assert.equal(mark(items[0]),null,'an exact event has no mark')
  assert.equal(mark(items[1])?.textContent,'Topic filter')
  assert.match(mark(items[1])!.getAttribute('title')??'',/\+.*#/,'its title explains the wildcards')
  assert.equal(mark(items[2]),null,'C# is an exact event')
})

test('Fire event offers the exact events and, for a filter, Other topic with its own name',async t=>{
  const calls=serve(t)
  const view=await mountView(<PanelFireEvent slug="topics-fire" app={app} panel={panel}/>,e=>e);t.after(()=>view.unmount());await inAct(tick)
  const select=view.el.querySelector<HTMLSelectElement>('select')!
  assert.deepEqual([...select.options].map(o=>o.textContent),['ended','C#','Other topic…'],'a filter is not itself a firable event')
  assert.equal(view.el.querySelector('input[aria-label="Topic"]'),null,'no topic box for an exact event')
  await inAct(async()=>{set(select,[...select.options].at(-1)!.value,'change');await tick()})
  const topic=view.el.querySelector<HTMLInputElement>('input[aria-label="Topic"]')!
  assert.ok(topic,'Other topic shows a topic box')
  assert.match(view.el.textContent??'',/sensors\/#/,'the filters it may use are named')
  const fire=()=>[...view.el.querySelectorAll<HTMLButtonElement>('button')].find(b=>b.textContent==='Fire')!
  await inAct(async()=>{set(topic,'rooms/x','input');await tick();fire().click();await tick()})
  assert.match(view.el.querySelector('[role="alert"]')?.textContent??'',/no declared event or topic filter matches/i)
  assert.equal(calls.filter(c=>c.action==='fire_event').length,0,'refused before any request')
  await inAct(async()=>{set(topic,'sensors/kitchen/temp','input');await tick();fire().click();await tick()})
  const fired=calls.filter(c=>c.action==='fire_event')
  assert.equal(fired.length,1);assert.equal(fired[0].name,'sensors/kitchen/temp');assert.equal('retain' in fired[0],false)
  assert.ok(calls.some(c=>c.action==='events'&&c.name==='sensors/kitchen/temp'),'its fires list follows the typed topic')
})

test('an app that declares only a filter still offers Fire event',async t=>{
  serve(t)
  const only={...app,events:[{name:'#',filter:true}]} as CustomApp
  const view=await mountView(<PanelFireEvent slug="topics-only" app={only} panel={panel}/>,e=>e);t.after(()=>view.unmount());await inAct(tick)
  assert.ok(view.el.querySelector('input[aria-label="Topic"]'),'the topic box is the whole choice')
  assert.doesNotMatch(view.el.textContent??'',/declares no events/)
})

test('a Connections row shows a topic filter where an event row shows its event',async t=>{
  serve(t,[
    {id:'w1/temps',owner:'w1',name:'temps',topic:'sensors/+/temp',match:'mqtt',panel:panel.id,all_panels:false,state:'armed',once:false,notice:true,fired:2},
    {id:'w2/re',owner:'w2',name:'re',topic:'sensors/(a|b)/.*',match:'regex',panel:null,all_panels:true,state:'armed',once:false,notice:false,fired:0},
    {id:'w3/ended',owner:'w3',name:'ended',event_name:'ended',panel:panel.id,all_panels:false,state:'armed',once:false,notice:false,fired:1},
  ])
  const view=await mountView(<PanelConnections slug="topics-conn" app={app} panel={panel} fireEvent={()=>{}}/>,e=>e);t.after(()=>view.unmount());await inAct(tick)
  const rows=[...view.el.querySelectorAll<HTMLElement>('ul[aria-label="Connections"] > li')]
  assert.equal(rows.length,3)
  assert.equal(rows[0].querySelector('.custom-app-connection-topic')?.textContent,'sensors/+/temp')
  assert.equal(rows[0].querySelector('.custom-app-connection-event'),null,'a filter is not one firable event, so no Fire event link')
  assert.equal(rows[0].querySelector('.custom-app-connection-regex'),null)
  assert.equal(rows[1].querySelector('.custom-app-connection-regex')?.textContent,'regex')
  assert.equal(rows[2].querySelector('.custom-app-connection-event')?.textContent,'ended','an event row is as before')
})

test('a topic watchdog names its filter where an event watchdog names its event',()=>{
  const base={id:'w1/temps',owner:'w1',name:'temps',kind:'app_listener',target:'sensors',state:'armed',interval_s:0,fired:0,once:false,spent:false,at:'',events:[],panel:panel.id,all_panels:false,app_name:'Sensors',panel_name:'Panel 1'}
  const topic={...base,topic:'sensors/+/temp',match:'mqtt'} as unknown as Watchdog
  const regex={...base,topic:'sensors/.*',match:'regex',payload_pattern:'hot'} as unknown as Watchdog
  assert.equal(appDogTitle(topic),'app event · app "Sensors" · panel "Panel 1" · topic "sensors/+/temp"')
  assert.equal(appDogTitle(regex),'app event · app "Sensors" · panel "Panel 1" · topic regex "sensors/.*"')
  assert.match(appDogSummary(topic,'wakes you'),/topic filter “sensors\/\+\/temp”/)
  assert.equal(appDogTitle({...base,event_name:'ended'} as unknown as Watchdog),'app event · app "Sensors" · panel "Panel 1" · event "ended"','an event watchdog is as before')
})

test('a panel may ask to retain a fire; without it the request is as before',async t=>{
  const original=globalThis.fetch,calls:Record<string,any>[]=[];globalThis.fetch=async(_raw,init)=>{const input=JSON.parse(String(init?.body));calls.push(input);return new Response(JSON.stringify(input.action==='session_open'?{session:'s',app:'sensors',app_rev:1,expires_in:1800}:{accepted:true}))};t.after(()=>{globalThis.fetch=original})
  const client=new AppActionClient('topics-retain','sensors',1,panel.id,async()=>null);t.after(()=>client.dispose())
  await client.call({action:'events.fire',args:{name:'sensors/a',payload:1,retain:true}})
  assert.deepEqual(calls.at(-1)!.request,{name:'sensors/a',payload:1,retain:true,action:'events.fire'})
  const sent:Record<string,unknown>[]=[],ports:{onmessage?:(e:{data:unknown})=>void}[]=[]
  const context={window:{} as Record<string,any>,parent:{postMessage:(m:Record<string,unknown>)=>sent.push(m)},setInterval:()=>1,setTimeout:()=>1,clearInterval:()=>{},clearTimeout:()=>{},MessageChannel:class{port1={close(){},start(){},onmessage:undefined as undefined|((e:{data:unknown})=>void)};port2={};constructor(){ports.push(this.port1)}}}
  vm.runInNewContext(panelDocument('<p>App</p>','topics-channel').match(/<script>([\s\S]*?)<\/script>/)![1],context)
  ports[0].onmessage!({data:{protocol:'orgtree-panel-v1',channel:'topics-channel',kind:'ready'}})
  void context.window.orgtree.events.fire('sensors/a',{v:1},{retain:true})
  assert.deepEqual(JSON.parse(JSON.stringify(sent.at(-1)!.args)),{action:'events.fire',args:{name:'sensors/a',payload:{v:1},retain:true}})
  void context.window.orgtree.events.fire('ended',{v:1})
  assert.deepEqual(JSON.parse(JSON.stringify(sent.at(-1)!.args)),{action:'events.fire',args:{name:'ended',payload:{v:1}}},'an old call sends exactly what it sent before')
})

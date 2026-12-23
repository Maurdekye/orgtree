import test from 'node:test'
import assert from 'node:assert/strict'
import vm from 'node:vm'
import {buildSync} from 'esbuild'

const source=buildSync({entryPoints:['apps/desktop/main/core-lifecycle.ts'],bundle:true,platform:'node',format:'cjs',write:false}).outputFiles[0].text
function fixture({native={stopped:false}, nativeError=null, stderr='', bridgeResult=false, coreStatusResult}={}) {
  const calls=[], records=[], module={exports:{}}
  let stopped=0, now=1000
  vm.runInNewContext(source,{module,exports:module.exports,require:name=>{
    assert.equal(name,'node:child_process')
    return {execFile:(binary,args,options,done)=>{
      calls.push({binary,args,options})
      done(typeof nativeError === 'function' ? nativeError(args) : nativeError,
        JSON.stringify(typeof native === 'function' ? native(args) : native), stderr)
    }}
  },process:{pid:123},Date:{now:()=>now},setInterval:()=>({unref(){}}),clearInterval(){}})
  const bridge={core:async(...args)=>{calls.push({bridge:args});if(bridgeResult instanceof Error)throw bridgeResult;return bridgeResult}}
  if (coreStatusResult !== undefined) {
    bridge.coreStatus = async (...args) => {
      calls.push({bridgeStatus: args})
      const r = typeof coreStatusResult === 'function' ? coreStatusResult(args) : coreStatusResult
      if (r instanceof Error) throw r
      return r
    }
  }
  const core=new module.exports.CoreLifecycle('engine.exe','rig-root',bridge,()=>({origin:'http://127.0.0.1:1234',token:'rig-only'}),()=>stopped++,
    failure=>records.push(failure))
  return {core,calls,records,stopped:()=>stopped,advance:ms=>{now+=ms}}
}
const failed=(fields)=>Object.assign(new Error('Command failed'),fields)
test('automatic login does not clear a stopped generation',async()=>{
  const f=fixture({native:{stopped:true}})
  assert.equal(await f.core.begin(true),true)
  assert.equal(f.calls[0].args[1],'status')
  assert.equal(f.calls.some(c=>c.args?.[1]==='begin'),false)
})
test('explicit launch asks native guard to release old generation',async()=>{
  const f=fixture()
  assert.equal(await f.core.begin(false),false)
  assert.deepEqual(Array.from(f.calls[0].args),['core-control','begin','rig-root'])
  assert.equal(f.calls[0].options.windowsHide,true)
})
test('explicit stopped journal ends desktop without another registration',async()=>{
  const f=fixture({native:{stopped:true}});await f.core.tick()
  assert.equal(f.stopped(),1);assert.equal(f.calls.length,1)
})
test('uncertain native probe does not become process death',async()=>{
  const f=fixture({nativeError:new Error('busy')});await f.core.tick()
  assert.equal(f.stopped(),0)
})
test('HTTP failure does not become process death',async()=>{
  const f=fixture({bridgeResult:new Error('timeout')});await f.core.tick()
  assert.equal(f.stopped(),0)
})
test('authenticated stop response ends a healthy-looking desktop',async()=>{
  const f=fixture({bridgeResult:true});await f.core.tick()
  assert.equal(f.stopped(),1)
})
test('install and completion use distinct authenticated actions',async()=>{
  const f=fixture();await f.core.transition(true);await f.core.complete()
  assert.deepEqual(f.calls.filter(c=>c.bridge).map(c=>c.bridge[2]),['install',undefined,'complete'])
})


test('known engine death recovers that component after native admission, keeping desktop alive',async()=>{
  const f=fixture({native:args=>args[0]==='core-recovery'?{admitted:true}:{generation:'a',engineGone:true}})
  let recovered=0
  f.core.configureRecovery(async()=>recovered++,false)
  await f.core.tick();assert.equal(recovered,0)
  f.advance(5000);await f.core.tick()
  assert.equal(recovered,1);assert.equal(f.stopped(),0)
  await f.core.tick();assert.equal(recovered,1)
})

test('low resources or exhausted native admission leave surviving desktop alive',async()=>{
  const f=fixture({native:args=>args[0]==='core-recovery'?{admitted:false}:{generation:'a',engineGone:true}})
  let recovered=0;f.core.configureRecovery(async()=>recovered++,false)
  await f.core.tick();f.advance(6000);await f.core.tick()
  f.advance(120000);await f.core.tick()
  assert.equal(recovered,0);assert.equal(f.stopped(),0)
})

test('manual Quit invalidates pending and later recovery ticks',async()=>{
  const f=fixture({native:args=>args[0]==='core-recovery'?{admitted:true}:{generation:'a',engineGone:true}})
  let recovered=0;f.core.configureRecovery(async()=>recovered++,false)
  await f.core.tick();await f.core.cancelRecovery();f.advance(10000);await f.core.tick()
  assert.equal(recovered,0)
  assert.equal(f.calls.some(c=>c.args?.[0]==='core-recovery'&&c.args?.[1]==='quit'),true)
})

test('intentional replacement does not compete with automatic engine recovery',async()=>{
  const f=fixture({native:{generation:'a',engineGone:true,transitioning:true}})
  let recovered=0;f.core.configureRecovery(async()=>recovered++,false)
  await f.core.tick();f.advance(200000);await f.core.tick()
  assert.equal(recovered,0);assert.equal(f.stopped(),0)
})


test('a host-replaced engine is reattached without admitting another launch',async()=>{
  let generation='old'
  const f=fixture({native:()=>({generation,engineGone:false})})
  const modes=[];f.core.configureRecovery(async allowSpawn=>modes.push(allowSpawn),false)
  await f.core.complete();generation='new'
  await f.core.tick();await f.core.tick()
  assert.deepEqual(modes,[false]);assert.equal(f.stopped(),0)
  assert.equal(f.calls.some(c=>c.args?.[1]==='engine'),false)
})

test('failed reattachment stays retryable without spending launch permission',async()=>{
  let generation='old';let attempts=0
  const f=fixture({native:()=>({generation,engineGone:false})})
  f.core.configureRecovery(async allowSpawn=>{assert.equal(allowSpawn,false);if(++attempts===1)throw Error('not ready')},false)
  await f.core.complete();generation='new'
  await f.core.tick();await f.core.tick();await f.core.tick()
  assert.equal(attempts,2);assert.equal(f.stopped(),0)
})

// A refused launch must say why afterwards (laptop incident 2026-10-13: the
// refusal's cause could not be recovered). The user's message is unchanged.
test('a refused launch records which members held it back, never raw stderr',async()=>{
  const line=JSON.stringify({refused:'members',message:'still stopping',path:'C:\\Users\\someone\\private',
    members:[{role:'engine',life:'alive'},{role:'helper',life:'unknown',stage:'open',os:5,note:'C:\\Users\\someone'}]})
  const f=fixture({nativeError:failed({code:1,killed:false,signal:null}),stderr:line+'\r\nmore text'})
  await assert.rejects(f.core.begin(false),/previous Orgtree session has not finished stopping/)
  // records come from the sandbox's realm: compare their JSON, as the log holds it
  assert.deepEqual(JSON.parse(JSON.stringify(f.records)),[{event:'core-control-failed',command:'core-control',action:'begin',ms:0,exit:1,errno:null,
    signal:null,timedOut:false,refusal:{refused:'members',members:[{role:'engine',life:'alive'},{role:'helper',life:'unknown',stage:'open',os:5}]}}])
  assert.doesNotMatch(JSON.stringify(f.records),/Users|someone|still stopping|more text/)
})
test('a refusal line outside the fixed shape keeps only how the command failed',async()=>{
  for(const stderr of ['The previous Orgtree session is still stopping.',JSON.stringify({refused:'members',members:[{role:'other',life:'alive'}]}),
    JSON.stringify({refused:'members',members:[{role:'engine',life:'unknown',stage:'open',os:'5'}]})]){
    const f=fixture({nativeError:failed({code:1}),stderr})
    await assert.rejects(f.core.begin(false))
    assert.equal(f.records[0].exit,1);assert.equal(f.records[0].refusal,null)
  }
})
test('a timed-out or unstartable lifecycle command records how it failed',async()=>{
  const slow=fixture({nativeError:failed({killed:true,signal:'SIGTERM',code:null})})
  await assert.rejects(slow.core.begin(false))
  assert.deepEqual([slow.records[0].timedOut,slow.records[0].signal,slow.records[0].exit],[true,'SIGTERM',null])
  const missing=fixture({nativeError:failed({code:'ENOENT'})})
  await missing.core.tick()
  assert.equal(missing.stopped(),0,'an uncertain status is still not process death')
  assert.deepEqual([missing.records[0].action,missing.records[0].errno,missing.records[0].exit],['status','ENOENT',null])
})
test('a check of the previous session that is only slow is asked again, a refusal is not, and Quit still holds',async()=>{
  const slow=failed({killed:true,signal:'SIGTERM',code:null})
  let n=0
  const busy=fixture({nativeError:()=>++n<3?slow:null})
  assert.equal(await busy.core.begin(false),false)
  assert.deepEqual(busy.calls.map(c=>c.args[1]),['begin','begin','begin'])
  n=0
  const stopped=fixture({native:{stopped:true},nativeError:()=>++n<2?slow:null})
  assert.equal(await stopped.core.begin(true),true,'an automatic start after a manual Quit stays out')
  assert.deepEqual(stopped.calls.map(c=>c.args[1]),['status','status'],'and never clears the Quit')
  const always=fixture({nativeError:slow})
  await assert.rejects(always.core.begin(false),/previous Orgtree session/)
  assert.equal(always.calls.length,3,'bounded')
  const refused=fixture({nativeError:failed({code:1})})
  await assert.rejects(refused.core.begin(false))
  assert.equal(refused.calls.length,1)
})
test('once Quit was chosen, the previous session is not checked again: that would erase the Quit',async()=>{
  const slow=failed({killed:true,signal:'SIGTERM',code:null})
  let quitting
  const f=fixture({nativeError:args=>{
    if(args[0]==='core-recovery') return null
    quitting??=f.core.cancelRecovery(); return slow
  }})
  const begins=()=>f.calls.filter(c=>c.args?.[1]==='begin').length
  await assert.rejects(f.core.begin(false),/stopping/)
  await quitting
  assert.equal(begins(),1,'no second try after Quit')
  await assert.rejects(f.core.begin(false),/stopping/)
  await assert.rejects(f.core.begin(true),/stopping/)
  assert.equal(begins(),1,'nor by Retry')
  const g=fixture({nativeError:args=>args[0]==='core-recovery'?failed({code:1}):null})
  await assert.rejects(g.core.cancelRecovery())
  assert.equal(await g.core.begin(false),false,'a Quit that could not be recorded leaves Retry working')
})
test('a repeating status failure is recorded at most once a minute',async()=>{
  const f=fixture({nativeError:failed({code:1})})
  await f.core.tick();await f.core.tick();assert.equal(f.records.length,1)
  f.advance(60000);await f.core.tick();assert.equal(f.records.length,2)
})
test('a failed recovery control is recorded and Quit stays retryable',async()=>{
  const f=fixture({nativeError:args=>args[0]==='core-recovery'?failed({code:1}):null})
  await assert.rejects(f.core.cancelRecovery(),/Native recovery control failed/)
  assert.deepEqual([f.records[0].command,f.records[0].action,f.records[0].exit],['core-recovery','quit',1])
  assert.equal(f.records.length,1)
})

test('healthy coreStatus heartbeat skips core-control status and core-recovery arm subprocesses',async()=>{
  const f=fixture({coreStatusResult:{stopped:false,generation:'g1',engineGone:false,transitioning:false,watcherAlive:true}})
  f.core.configureRecovery(async()=>{},true)
  await f.core.tick()
  f.advance(2000);await f.core.tick()
  f.advance(65000);await f.core.tick()
  assert.equal(f.calls.filter(c=>c.binary).length,0,'no core-control status or core-recovery arm spawned while healthy')
  assert.equal(f.calls.filter(c=>c.bridgeStatus).length,3,'authenticated heartbeat runs on every tick')
  assert.equal(f.calls.filter(c=>c.bridge).length,0,'does not double-call bridge.core on the same tick')
  assert.equal(f.stopped(),0)
})

test('coreStatus stopped:true ends desktop without spawning core-control status',async()=>{
  const f=fixture({coreStatusResult:{stopped:true}})
  await f.core.tick()
  assert.equal(f.stopped(),1)
  assert.equal(f.calls.filter(c=>c.binary).length,0)
})

test('coreStatus watcherAlive:false arms desktop recovery immediately and throttles failed retries',async()=>{
  let watcherAlive=false
  const f=fixture({
    coreStatusResult:()=>({stopped:false,generation:'g1',engineGone:false,transitioning:false,watcherAlive}),
    native:args=>args[0]==='core-recovery'?{armed:false}:{stopped:false},
  })
  f.core.configureRecovery(async()=>{},true)
  f.advance(10000)
  await f.core.tick()
  assert.equal(f.calls.filter(c=>c.args?.[0]==='core-recovery'&&c.args?.[1]==='arm').length,1,'arms immediately when watcher is absent')
  assert.equal(f.calls.filter(c=>c.args?.[0]==='core-control').length,0,'still no core-control status spawn')
  f.advance(2000);await f.core.tick()
  assert.equal(f.calls.filter(c=>c.args?.[0]==='core-recovery'&&c.args?.[1]==='arm').length,1,'failed arm retries are throttled')
  f.advance(10000);await f.core.tick()
  assert.equal(f.calls.filter(c=>c.args?.[0]==='core-recovery'&&c.args?.[1]==='arm').length,2,'retries after throttle interval')
  watcherAlive=true
  f.advance(120000);await f.core.tick()
  assert.equal(f.calls.filter(c=>c.args?.[0]==='core-recovery'&&c.args?.[1]==='arm').length,2,'no arm once watcher is alive')
})

test('coreStatus HTTP failure falls back to native status and preserves recovery semantics',async()=>{
  const slow=fixture({coreStatusResult:new Error('timeout'),native:{generation:'g1',engineGone:false}})
  await slow.core.tick()
  assert.equal(slow.stopped(),0,'HTTP timeout alone never becomes process death')
  assert.equal(slow.calls.filter(c=>c.args?.[0]==='core-control'&&c.args?.[1]==='status').length,1)
  assert.equal(slow.calls.filter(c=>c.bridge).length,0,'does not repeat a failed HTTP heartbeat on the same tick')

  const dead=fixture({
    coreStatusResult:new Error('ECONNREFUSED'),
    native:args=>args[0]==='core-recovery'?{admitted:true}:{generation:'g1',engineGone:true},
  })
  let recovered=0
  dead.core.configureRecovery(async()=>recovered++,false)
  await dead.core.tick();assert.equal(recovered,0)
  dead.advance(5000);await dead.core.tick()
  assert.equal(recovered,1,'recovers after native engineGone + admission')
  assert.equal(dead.stopped(),0)
})

test('coreStatus generation change reattaches without spawning core-control status',async()=>{
  let generation='old'
  const f=fixture({
    native:()=>({generation,engineGone:false}),
    coreStatusResult:()=>({stopped:false,generation,engineGone:false,transitioning:false,watcherAlive:true}),
  })
  const modes=[]
  f.core.configureRecovery(async allowSpawn=>modes.push(allowSpawn),false)
  await f.core.complete()
  const nativeBefore=f.calls.filter(c=>c.binary).length
  generation='new'
  await f.core.tick();await f.core.tick()
  assert.deepEqual(modes,[false])
  assert.equal(f.calls.filter(c=>c.binary).length,nativeBefore,'zero extra native spawns during reattach ticks')
})

test('older engine coreStatus without generation falls back to native status without double HTTP call',async()=>{
  const f=fixture({coreStatusResult:{stopped:false},native:{stopped:false,generation:'g1',engineGone:false}})
  await f.core.tick()
  assert.equal(f.calls.filter(c=>c.bridgeStatus).length,1)
  assert.equal(f.calls.filter(c=>c.bridge).length,0,'did not duplicate bridge.core after coreStatus succeeded')
  assert.equal(f.calls.filter(c=>c.args?.[0]==='core-control'&&c.args?.[1]==='status').length,1,'fell back to native status')
})

test('CredentialBridge.coreStatus parses engine lifecycle fields and stays backward compatible',async()=>{
  const bridgeSrc=buildSync({entryPoints:['apps/desktop/main/credential-bridge.ts'],bundle:true,platform:'node',format:'cjs',write:false}).outputFiles[0].text
  const responses=[
    {stopped:false,generation:'a'.repeat(32),transitioning:false,watcherAlive:true},
    {stopped:true},
    {stopped:false},
  ]
  const sent=[]
  const module={exports:{}}
  vm.runInNewContext(bridgeSrc,{
    module,exports:module.exports,require:(name)=>{
      if(name==='node:net') return {createServer:()=>({once(){},on(){},removeListener(){},off(){},close(){},unref(){},listen(_p,cb){cb()}})}
      if(name==='node:crypto') return {randomBytes:()=>Buffer.alloc(16,1),timingSafeEqual:()=>true}
      if(name==='node:child_process') return {execFile(){}}
      if(name==='node:fs') return {promises:{access:async()=>{}}}
      if(name==='node:path') return {delimiter:';',join:(...p)=>p.join('/'),isAbsolute:()=>true}
      if(name==='node:os') return {homedir:()=>'C:/tmp'}
      throw new Error('unexpected require '+name)
    },
    process:{platform:'win32',pid:456,env:{}},
    Buffer,URL,AbortSignal,
    fetch:async(url,init)=>{
      sent.push({url,body:JSON.parse(init.body)})
      const payload=responses.shift()
      return {ok:true,json:async()=>payload}
    },
  })
  const b=new module.exports.CredentialBridge()
  assert.equal(typeof b.coreStatus,'function','CredentialBridge exposes coreStatus')
  const first=await b.coreStatus('http://127.0.0.1:4321','tok')
  assert.deepEqual(JSON.parse(JSON.stringify(first)),{stopped:false,generation:'a'.repeat(32),engineGone:false,transitioning:false,watcherAlive:true})
  assert.equal(sent[0].body.core,'desktop')
  assert.deepEqual(JSON.parse(JSON.stringify(await b.coreStatus('http://127.0.0.1:4321','tok'))),{stopped:true})
  assert.deepEqual(JSON.parse(JSON.stringify(await b.coreStatus('http://127.0.0.1:4321','tok'))),{stopped:false})
})

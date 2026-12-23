// Executes the product readers/routing and main's real initializer/reconcile
// closures with synthetic boundaries. No real task, registry or engine starts.
import test from 'node:test'
import assert from 'node:assert/strict'
import fs from 'node:fs'
import path from 'node:path'
import vm from 'node:vm'
import {createRequire} from 'node:module'
import {spawnSync} from 'node:child_process'
const require = createRequire(process.env.ORGTREE_TEST_DEPS || import.meta.url)
const {buildSync, transformSync} = require('esbuild')
const product = name => {
  const module = {exports:{}}
  vm.runInNewContext(buildSync({entryPoints:[`apps/desktop/main/${name}.ts`],bundle:true,platform:'node',format:'cjs',write:false}).outputFiles[0].text,
    {module,exports:module.exports,require,process,Buffer,URL,Error,console,setTimeout,clearTimeout})
  return module.exports
}
const startup = product('runonstartup'), launch = product('sessionlaunch')
const main = fs.readFileSync('apps/desktop/main/index.ts','utf8')
const reading = tasks => ({code:0,stdout:JSON.stringify(tasks),stderr:''})

test('reader distinguishes a disabled task from enabled tasks with triggers off', () => {
  const script = startup.readScript()
  for (const enabled of [false,true]) {
    const fake = `$ErrorActionPreference='Stop'
$task=[pscustomobject]@{Enabled=$${enabled};Definition=[pscustomobject]@{Triggers=@([pscustomobject]@{Enabled=$true})}}
$folder=[pscustomobject]@{}
$folder|Add-Member ScriptMethod GetTask {param($name) return $task}
$service=[pscustomobject]@{}
$service|Add-Member ScriptMethod Connect {}
$service|Add-Member ScriptMethod GetFolder {param($name) return $folder}
function New-Object {param($ComObject) if($ComObject -ne 'Schedule.Service'){throw 'Unexpected COM'};return $service}
${script}`
    const result=spawnSync('powershell.exe',['-NoProfile','-NonInteractive','-EncodedCommand',Buffer.from(fake,'utf16le').toString('base64')],{encoding:'utf8',windowsHide:true})
    assert.equal(result.status,0,result.stderr)
    const tasks=startup.parseStartupTasks(result.stdout)
    assert.equal(tasks?.bootEnabled,enabled,'task enablement must be retained independently')
    assert.equal(tasks?.bootTriggers,true,'trigger choice must survive task disablement')
    assert.equal(startup.startupOn(tasks),true,'damaged task does not turn operator choice off')
  }
})

// the box a failed start waits at, as main/index.ts has it
const retryBox=(()=>{
  const start=main.indexOf('      const quitUnderWay = async ('), end=main.indexOf("      // The tray's restart entry restarts THIS engine",start)
  assert.ok(start>=0 && end>start)
  return main.slice(start,end)
})()

test('fully disabled boot task refuses before schtasks and never becomes a managed launch', async () => {
  const calls=[]
  const runner=async(file,args)=>{calls.push([file,...args]);return reading({boot:false,helper:false,bootEnabled:false,helperEnabled:false,bootTriggers:true,helperTriggers:true})}
  await assert.rejects(launch.launchBackground({},true,runner),/disabled/i)
  assert.equal(calls.length,1,'read only: no demand launch or fallback process')
})

test('triggers off preserves demand launch through Session 0', async () => {
  const calls=[]
  const runner=async(file,args)=>{calls.push([file,...args]);return file==='schtasks'?{code:0,stdout:'',stderr:''}:reading({boot:false,helper:false,bootEnabled:true,helperEnabled:true,bootTriggers:false,helperTriggers:false})}
  assert.equal(await launch.launchBackground({},true,runner),'boot')
  assert.deepEqual(calls.filter(c=>c[0]==='schtasks'),[['schtasks','/Run','/TN','Orgtree Background Engine']])
})

test('actual startup initializer shows launch refusal and Retry settles it without an external wake', async () => {
  const start=main.indexOf('      let automaticStartupRetry = true')
  const end=main.indexOf('      const browserSession = session.fromPartition',start)
  assert.ok(start>=0 && end>start)
  const messages=[];let attempts=0
  const context={Error,AbortController,CONVERSION_FAILED:'conversion failed:',quitting:false,quitPrompting:false,setTimeout,app:{isPackaged:true},resumeEngineStartup:undefined,
    coreLifecycle:{configureRecovery(){},start(){},async complete(){}},console,engineOptions:{dataRoot:'x'},recordStartupFailure:async()=>{},
    initialEngine:async()=>{if(++attempts===1)throw new Error('The boot task is disabled')},
    dialog:{showMessageBox:async options=>{messages.push(options);return {response:0}}}}
  const code=transformSync(`(async()=>{${retryBox}${main.slice(start,end)};return 'ready'})()`,{loader:'ts'}).code
  const outcome=vm.runInNewContext(code,context)
  const settled=await Promise.race([outcome,new Promise(resolve=>setTimeout(()=>resolve('hung'),50))])
  assert.equal(messages.length,1,'failure must be visible before recovery waits')
  assert.match(messages[0].detail,/disabled/)
  assert.ok(messages[0].buttons.includes('Retry'))
  assert.equal(settled,'ready','Retry must resume the same initializer')
  assert.equal(attempts,2)
})

test('an engine that refuses the new desktop is asked again: by Retry, and when the user opens Orgtree', async () => {
  const start=main.indexOf('      let automaticStartupRetry = true')
  const end=main.indexOf('      const browserSession = session.fromPartition',start)
  const open=main.indexOf('  const showLastUsedOrHomepage = async () => {')
  const openEnd=main.indexOf('  // Taskbar navigation can arrive',open)
  assert.ok(start>=0 && end>start && open>=0 && openEnd>open)
  for (const way of ['retry','open']) {
    const recorded=[],looked=[];let started=0,asked=0,shown=0,aborted=false
    const context={Error,AbortController,CONVERSION_FAILED:'conversion failed:',quitting:false,quitPrompting:false,setTimeout,app:{isPackaged:true},resumeEngineStartup:undefined,
      coreLifecycle:{configureRecovery(){},start(){},async complete(){if(++asked===1)throw new Error('not confirmed')}},console:{error(){}},
      engineOptions:{dataRoot:'root'},recordStartupFailure:async(root,message)=>{recorded.push([root,message])},
      initialEngine:async()=>{started++},engine:{recoverUnexpected:async(options,spawn)=>{looked.push([options.dataRoot,spawn])}},launchBackground:async()=>'managed',lastUsed:()=>undefined,createMainWindow:undefined,revealWindow(){},
      dialog:{showMessageBox:options=>{shown++;options.signal.addEventListener('abort',()=>{aborted=true})
        return way==='retry'?Promise.resolve({response:0}):new Promise(()=>{})}}}
    const code=transformSync(`${main.slice(open,openEnd)};globalThis.open=showLastUsedOrHomepage;(async()=>{${retryBox}${main.slice(start,end)};return 'ready'})()`,{loader:'ts'}).code
    const outcome=vm.runInNewContext(code,context)
    await new Promise(resolve=>setTimeout(resolve,10))
    if(way==='open') await context.open()
    assert.equal(await Promise.race([outcome,new Promise(resolve=>setTimeout(()=>resolve('hung'),50))]),'ready',way)
    assert.deepEqual([started,asked,shown,aborted],[1,2,1,true],'the found engine is only asked again, and the box closes')
    assert.deepEqual(recorded,[['root','not confirmed']])
    assert.deepEqual(JSON.parse(JSON.stringify(looked)),[['root',true]],'the engine is looked up again: it may be another one by now')
  }
})

test('a failed check of the previous session waits at Retry and Quit too, and opening Orgtree asks again', async () => {
  const start=main.indexOf('        for (;;) {',main.indexOf("const automatic = process.argv.includes('--background')"))
  const end=main.indexOf('        coreLifecycle.start()',start)
  const open=main.indexOf('  const showLastUsedOrHomepage = async () => {')
  const openEnd=main.indexOf('  // Taskbar navigation can arrive',open)
  assert.ok(start>=0 && end>start && open>=0 && openEnd>open)
  for (const [way,want] of [['retry','ready'],['open','ready'],['quit','left'],['stopped','left']]) {
    let asked=0,shown=0,quits=0,stops=0
    const context={Error,AbortController,quitting:false,quitPrompting:false,setTimeout,resumeEngineStartup:undefined,automatic:way==='stopped',
      app:{quit(){quits++;context.quitting=true}},stopCoreApplication(){stops++},console:{error(){}},engineOptions:{dataRoot:'root'},recordStartupFailure:async()=>{},
      coreLifecycle:{async begin(automatic){if(++asked===1)throw new Error('not finished stopping');return automatic}},
      lastUsed:()=>undefined,createMainWindow:undefined,revealWindow(){},
      dialog:{showMessageBox:()=>{shown++;return way==='open'?new Promise(()=>{}):Promise.resolve({response:way==='quit'?1:0})}}}
    const code=transformSync(`${main.slice(open,openEnd)};globalThis.open=showLastUsedOrHomepage;(async()=>{${retryBox}${main.slice(start,end)};return 'ready'})()`,{loader:'ts'}).code
    const outcome=vm.runInNewContext(code,context)
    await new Promise(resolve=>setTimeout(resolve,10))
    if(way==='open') await context.open()
    assert.equal(await Promise.race([outcome.then(v=>v??'left'),new Promise(resolve=>setTimeout(()=>resolve('hung'),50))]),want,way)
    assert.deepEqual([shown,asked,quits,stops],[1,way==='quit'?1:2,way==='quit'?1:0,way==='stopped'?1:0],way)
  }
})

test('a Quit that fails comes back to the error box, and one under way is waited for', async () => {
  let shown=0,quits=0
  const answers=[1,1]
  const context={Error,AbortController,setTimeout,quitting:false,quitPrompting:false,resumeEngineStartup:undefined,console:{error(){}},
    engineOptions:{dataRoot:'root'},recordStartupFailure:async()=>{},
    app:{quit(){quits++;context.quitPrompting=true;const works=quits===2;setTimeout(()=>{context.quitPrompting=false;context.quitting=works},20)}},
    dialog:{showMessageBox:async()=>{shown++;return {response:answers.shift()}}}}
  const ask=()=>vm.runInNewContext(transformSync(`(async()=>{${retryBox};return startupRetry('why')})()`,{loader:'ts'}).code,context)
  assert.equal(await ask(),'quit')
  assert.deepEqual([shown,quits],[2,2],'the first Quit failed: the box is back')
  // Quit from the tray while a check still runs: no box, and no further try
  Object.assign(context,{quitting:false,quitPrompting:true}); setTimeout(()=>{context.quitting=true},20)
  assert.equal(await ask(),'quit')
  assert.equal(shown,2)
  // the same when Orgtree is opened while Quit is being recorded
  Object.assign(context,{quitting:false,quitPrompting:false})
  context.dialog.showMessageBox=()=>{shown++;return new Promise(()=>{})}
  const waiting=ask(); await new Promise(resolve=>setTimeout(resolve,5))
  context.quitPrompting=true; context.resumeEngineStartup(); setTimeout(()=>{context.quitting=true},20)
  assert.equal(await waiting,'quit')
})

test('reconciliation retains Run on boot while the task itself is damaged', async () => {
  const start=main.indexOf('  const reconcileRunOnStartup = async () => {')
  const end=main.indexOf('  const setEffectiveTheme =',start)
  const changes=[]
  const context={process:{platform:'win32'},app:{isPackaged:true},bootTask:true,console,
    preferences:{get:()=>({startAtLogin:true})},setPreferences:change=>changes.push(change),rebuildTray(){},
    readStartupTasks:async()=>({boot:false,helper:false,bootEnabled:false,helperEnabled:false,bootTriggers:true,helperTriggers:true}),startupOn:startup.startupOn}
  await vm.runInNewContext(transformSync(`${main.slice(start,end)};reconcileRunOnStartup()`,{loader:'ts'}).code,context)
  assert.equal(changes.length,0,'task damage must not persist a new operator preference')
})

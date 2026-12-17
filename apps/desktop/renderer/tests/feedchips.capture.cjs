// Feed chips (Mail hub feeds, Orgtree 4.14.0; feeds design 6.1 and 6.4, K23, K32), dark and light, over
// feedchips.visual.tsx's synthetic data: mention chips in running text and in Markdown (ready with initials, ready
// with the picture, unavailable, removed; keyboard focus; the hover text), and the real canvas (thread and feed chips
// in one row under the org mailbox tile, pointer over a feed chip lighting its subscribers, the fold past 8). No
// engine, no real clipboard, no OS input: Session 0 only, muted, offscreen; clipboard permissions denied and every
// clipboard path stubbed; input is CDP to this window alone.
//   electron feedchips.capture.cjs <out>
// <out> is below S:\orgtree\build\<ORGTREE_AGENT>\ and holds tip\ with probe.js and probe.css from the visual bundle
// (feedchips-visual.mjs makes it). A fixture that never starts leaves capture-error.json with the page's own errors.
// Native tooltips are drawn by Windows and an offscreen capture cannot hold them: a hover shot draws the hovered
// element's own title text in an overlay.
const {app,BrowserWindow,session,clipboard}=require('electron')
const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict')
const {execFileSync}=require('node:child_process')
const out=path.resolve(process.argv[2]||'')
const owner=process.env.ORGTREE_AGENT||''
if(!/^[A-Za-z0-9_-]{1,64}$/.test(owner))throw Error('ORGTREE_AGENT required')
if(!out.toLowerCase().startsWith(('s:\\orgtree\\build\\'+owner+'\\').toLowerCase()))throw Error('Output outside the owner\'s build scope')
const sessionId=Number(execFileSync('powershell.exe',['-NoProfile','-Command',`(Get-Process -Id ${process.pid}).SessionId`],{encoding:'utf8',windowsHide:true}).trim())
assert.equal(sessionId,0,'Session 0 required before any window')
app.setPath('userData',path.join(out,'profile-'+process.pid));app.setPath('sessionData',path.join(out,'session-'+process.pid))
app.disableHardwareAcceleration();app.commandLine.appendSwitch('mute-audio')
const clipboardCalls=[]
for(const key of Object.keys(clipboard))if(typeof clipboard[key]==='function')Object.defineProperty(clipboard,key,{value:()=>{clipboardCalls.push(key);return key==='availableFormats'?[]:key==='has'?false:''}})
fs.writeFileSync(path.join(out,'clipboard.preload.cjs'),`Object.defineProperty(navigator,'clipboard',{value:Object.freeze({read:()=>Promise.reject(Error('Clipboard denied')),readText:()=>Promise.reject(Error('Clipboard denied')),write:()=>Promise.reject(Error('Clipboard denied')),writeText:()=>Promise.reject(Error('Clipboard denied'))})});window.__clipboardBlocked=true;`)
const pageErrorHook="window.__pageErrors=[];addEventListener('error',e=>{const t=e.target;window.__pageErrors.push(t&&t!==window?'failed to load '+(t.src||t.href||t.tagName):String(e.error&&e.error.stack||e.message).slice(0,4000))},true);addEventListener('unhandledrejection',e=>window.__pageErrors.push('unhandled rejection: '+String(e.reason&&e.reason.stack||e.reason).slice(0,4000)))"
async function within(promise,ms,label){let timer;try{return await Promise.race([promise,new Promise((_r,reject)=>{timer=setTimeout(()=>reject(Error(label)),ms)})])}finally{clearTimeout(timer)}}
app.whenReady().then(async()=>{
  const isolated=session.fromPartition('feedchips-'+process.pid)
  isolated.setPermissionCheckHandler(()=>false);isolated.setPermissionRequestHandler((_wc,_p,done)=>done(false))
  const win=new BrowserWindow({width:1024,height:860,show:false,frame:false,webPreferences:{offscreen:true,backgroundThrottling:false,contextIsolation:false,sandbox:false,nodeIntegration:false,preload:path.join(out,'clipboard.preload.cjs'),session:isolated}})
  const wc=win.webContents;wc.setAudioMuted(true);wc.setWindowOpenHandler(()=>({action:'deny'}))
  for(const method of ['cut','copy','paste','pasteAndMatchStyle'])wc[method]=()=>{throw Error('Clipboard command forbidden')}
  const consoleLog=[];wc.on('console-message',d=>{if(d.level==='error'||d.level==='warning'){consoleLog.push({level:d.level,message:String(d.message).slice(0,2000),source:`${d.sourceId}:${d.lineNumber}`});if(consoleLog.length>40)consoleLog.shift()}})
  const evalJs=s=>wc.executeJavaScript(s),paint=()=>evalJs('new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(()=>setTimeout(r,250))))')
  const until=(expr,label)=>evalJs(`new Promise((resolve,reject)=>{const end=Date.now()+8000;(function poll(){try{if(${expr})return resolve(true)}catch(e){}if(Date.now()>end)return reject(Error(${JSON.stringify(label)}));setTimeout(poll,40)})()})`)
  const shot=async(name,rect)=>{const img=rect?await wc.capturePage(rect):await wc.capturePage();fs.writeFileSync(path.join(out,name+'.png'),img.toPNG());return name+'.png'}
  const mouse=async(x,y)=>{await wc.debugger.sendCommand('Input.dispatchMouseEvent',{type:'mouseMoved',x,y});await paint()}
  const key=async(k,code,vk)=>{for(const type of ['rawKeyDown','keyUp'])await wc.debugger.sendCommand('Input.dispatchKeyEvent',{type,key:k,code,windowsVirtualKeyCode:vk});await paint()}
  // the hovered element's own title, drawn under it (native tooltips can't be captured offscreen)
  const overlayTitle=sel=>evalJs(`(()=>{const c=document.querySelector(${JSON.stringify(sel)});const r=c.getBoundingClientRect();const tip=document.createElement('div');tip.id='hover-text';tip.textContent=c.title;
    const light=document.documentElement.classList.contains('contrast-light');Object.assign(tip.style,{position:'fixed',left:r.left+'px',top:(r.bottom+6)+'px',zIndex:99999,whiteSpace:'pre',font:'12px Segoe UI, sans-serif',padding:'5px 8px',borderRadius:'3px',border:'1px solid '+(light?'#c5ccd4':'#454545'),background:light?'#ffffff':'#252526',color:light?'#2d333b':'#cccccc',boxShadow:'0 2px 8px rgba(0,0,0,.36)'});document.body.append(tip);return c.title})()`)
  const measured=[];let bundle=null,current=null
  try{
    const dir=path.join(out,'tip')
    if(!fs.existsSync(path.join(dir,'probe.js')))throw Error(`no bundle in ${dir}: nothing to capture`)
    const made=path.join(dir,'source.json');if(fs.existsSync(made))bundle=JSON.parse(fs.readFileSync(made,'utf8'))
    fs.writeFileSync(path.join(dir,'index.html'),'<!doctype html><html lang="en"><meta charset="utf-8"><script>'+pageErrorHook+'</script><link rel="stylesheet" href="probe.css"><div id="root"></div><script src="probe.js"></script></html>')
    await within(win.loadFile(path.join(dir,'index.html')),15000,'Fixture load timeout')
    await until('window.feedFixture','fixture not loaded')
    assert.equal(await evalJs('window.__clipboardBlocked'),true)
    wc.debugger.attach('1.3')
    for(const theme of ['dark','light']){
      // ---- mention chips: running text and Markdown
      current='mentions-'+theme
      await evalJs(`window.feedFixture.show('mentions','${theme}')`)
      await until(`document.querySelectorAll('.feed-fixture-running .ref-chip.ref-feed').length===5&&document.querySelectorAll('.feed-fixture-markdown .ref-chip.ref-feed').length===5`,'mention chips not drawn')
      await until(`[...document.querySelectorAll('.ref-feed.ref-ready .feed-hex img')].length>=2&&[...document.querySelectorAll('.ref-feed.ref-ready .feed-hex img')].every(i=>i.complete&&i.naturalWidth>0)`,'picture not drawn')
      await paint()
      assert.equal(await evalJs(`document.documentElement.classList.contains('contrast-light')`),theme==='light',`mentions drawn in ${theme}`)
      const m=await evalJs(`(()=>{const chips=s=>[...document.querySelectorAll(s+' .ref-chip.ref-feed')].map(c=>({cls:[...c.classList].filter(x=>/^(ref-|feed-)/.test(x)).join(' '),tag:c.tagName,text:c.textContent,
          initials:c.querySelector('.feed-hex')?.getAttribute('data-initials')??null,img:!!c.querySelector('.feed-hex img'),dot:!!c.querySelector('.feed-dot'),title:c.title,
          border:getComputedStyle(c).borderTopColor,background:getComputedStyle(c).backgroundColor,clip:getComputedStyle(c).clipPath.slice(0,40),height:Math.round(c.getBoundingClientRect().height)}));
        return{running:chips('.feed-fixture-running'),markdown:chips('.feed-fixture-markdown'),codeKept:/@feed:96f6f426\\/shop-app/.test(document.querySelector('.feed-fixture-markdown code')?.textContent||'')}})()`)
      const rec={surface:'mentions',theme,png:await shot(`mentions-${theme}`),...m}
      // the order the sentence writes them: shop-app (initials), release-notes (picture), bare shop-app, nope, old-board
      assert.deepEqual(m.running.map(c=>c.cls.includes('ref-ready')),[true,true,true,false,false],'ready, ready, ready, unavailable, removed')
      assert.equal(m.running[0].initials,'SA');assert.equal(m.running[0].img,false)
      assert.equal(m.running[1].img,true,'the feed\'s picture in the hexagon')
      assert.equal(m.running[2].text,'Shop app','the bare form finds the one hub')
      assert(m.running[3].dot&&m.running[3].text.startsWith('#nope'),'K23: dot and #slug')
      assert(m.running[4].dot&&m.running[4].text.startsWith('Old board'),'K23: a removed feed keeps its last name')
      assert(m.running.every(c=>c.cls.includes('feed-chip')),'every one wears the pointed outline')
      assert.equal(m.codeKept,true,'code stays code')
      measured.push(rec)
      // keyboard focus on a ready chip (Tab from the page start, CDP to this window)
      current='mentions-focus-'+theme
      await evalJs(`document.activeElement&&document.activeElement.blur();window.focus()`)
      let focused=null
      for(let i=0;i<12&&!focused;i++){await key('Tab','Tab',9);focused=await evalJs(`(()=>{const a=document.activeElement;return a&&a.matches('.ref-chip.ref-feed.ref-ready')?{text:a.textContent,focusVisible:a.matches(':focus-visible'),outline:getComputedStyle(a).outlineStyle+' '+getComputedStyle(a).outlineWidth+' '+getComputedStyle(a).outlineColor,shadow:getComputedStyle(a).boxShadow}:null})()`)}
      assert(focused,'Tab reaches a ready feed chip');assert.equal(focused.focusVisible,true)
      measured.push({surface:'mentions-focus',theme,png:await shot(`mentions-${theme}-focus`),focused})
      await evalJs(`document.activeElement&&document.activeElement.blur()`)
      // the hover text of the unavailable chip
      current='mentions-hover-'+theme
      const bad=await evalJs(`(()=>{const c=document.querySelectorAll('.feed-fixture-running .ref-chip.ref-feed')[3];c.id='hover-target';const r=c.getBoundingClientRect();return{x:r.x+r.width/2,y:r.y+r.height/2}})()`)
      await mouse(bad.x,bad.y)
      const title=await overlayTitle('#hover-target');await paint()
      assert.match(title,/^@feed:96f6f426\/nope: /,'K23 hover leads with the mention as written')
      measured.push({surface:'mentions-hover',theme,png:await shot(`mentions-${theme}-hover`),title})
      await evalJs(`document.getElementById('hover-text').remove()`);await mouse(2,2)

      // ---- the canvas: thread chips and feed chips in one row under the tile
      current='canvas-'+theme
      await evalJs(`window.feedFixture.show('canvas','${theme}')`)
      await until(`document.querySelectorAll('.wd-chip.feed-tile-chip').length===3&&document.querySelectorAll('.wd-chip.thread-chip').length===2&&document.querySelector('.sq.orginbox')`,'canvas chips not drawn')
      await paint()
      const geo=await evalJs(`(()=>{const r=e=>{const b=e.getBoundingClientRect();return{x:Math.round(b.x),y:Math.round(b.y),w:Math.round(b.width),h:Math.round(b.height)}};
        const tile=r(document.querySelector('.sq.orginbox'));const threads=[...document.querySelectorAll('.wd-chip.thread-chip')].map(e=>({...r(e),name:e.querySelector('.wd-name')?.textContent}));
        const feeds=[...document.querySelectorAll('.wd-chip.feed-tile-chip')].map(e=>({...r(e),name:e.querySelector('.wd-name')?.textContent,glyph:!!e.querySelector('.wd-glyph .feed-hex')}));
        return{tile,threads,feeds,tethers:document.querySelectorAll('.edge.tether.wd').length,lines:document.querySelectorAll('.thread-line').length,cards:[...document.querySelectorAll('[data-first-use-agent]')].map(e=>({id:e.dataset.firstUseAgent,...r(e)})),
          vw:innerWidth,vh:innerHeight}})()`)
      assert.deepEqual(geo.feeds.map(f=>f.name),['Shop app','#release-notes','Design review'])
      assert(geo.feeds.every(f=>f.glyph),'the hexagon glyph')
      assert(geo.feeds.every(f=>f.h===geo.threads[0].h),'the same height as the thread chips')
      assert(geo.feeds[0].y===geo.threads[0].y,'the first feed chip shares the thread chips\' row')
      assert(geo.feeds.every(f=>f.y>=geo.tile.y+geo.tile.h),'under the tile')
      assert.equal(geo.tethers,5,'one short tether per chip');assert.equal(geo.lines,geo.threads.length,'only the thread chips\' lines to their binders: none from a feed chip')
      assert([geo.tile,...geo.threads,...geo.feeds].every(b=>b.x>=0&&b.y>=0&&b.x+b.w<=geo.vw&&b.y+b.h<=geo.vh),'tile and chips in view')
      const box=[geo.tile,...geo.threads,...geo.feeds,...geo.cards].reduce((a,b)=>({x0:Math.min(a.x0,b.x),y0:Math.min(a.y0,b.y),x1:Math.max(a.x1,b.x+b.w),y1:Math.max(a.y1,b.y+b.h)}),{x0:1e9,y0:1e9,x1:0,y1:0})
      const crop={x:Math.max(0,box.x0-24),y:Math.max(0,box.y0-24),width:Math.min(geo.vw,box.x1+24)-Math.max(0,box.x0-24),height:Math.min(geo.vh,box.y1+24)-Math.max(0,box.y0-24)}
      measured.push({surface:'canvas',theme,png:await shot(`canvas-${theme}`),crop:await shot(`canvas-${theme}-crop`,crop),geo})
      // pointer over Shop app: scout (wakeful) and quill (passive) light; nova and atlas don't
      current='canvas-hover-'+theme
      const f0=geo.feeds[0];await mouse(f0.x+f0.w/2,f0.y+f0.h/2)
      const lit=await evalJs(`(()=>{const c=[...document.querySelectorAll('.sq.feed-lit')];const s=c[0]&&getComputedStyle(c[0]);return{lit:c.map(e=>e.dataset.firstUseAgent).sort(),drop:document.querySelectorAll('.sq.drop').length,
        ring:s?{outline:s.outlineStyle+' '+s.outlineWidth+' '+s.outlineColor,shadow:s.boxShadow,border:s.borderTopColor}:null}})()`)
      assert.deepEqual(lit.lit,['quill','scout'],'both subscribers, wakeful and passive alike');assert.equal(lit.drop,0,'never the drop class')
      const title2=await overlayTitle('.wd-chip.feed-tile-chip');await paint()
      measured.push({surface:'canvas-hover',theme,png:await shot(`canvas-${theme}-hover`),crop:await shot(`canvas-${theme}-hover-crop`,crop),lit,title:title2})
      await evalJs(`document.getElementById('hover-text').remove()`);await mouse(2,2)
      assert.equal(await evalJs(`document.querySelectorAll('.sq.feed-lit').length`),0,'leaving clears it')
      // ---- past 8 feeds: one "N feeds" chip, counted apart from the threads
      current='canvas-fold-'+theme
      await evalJs(`window.feedFixture.show('canvas-fold','${theme}')`)
      await until(`document.querySelector('.wd-chip.feed-tile-chip.feed-fold')&&document.querySelectorAll('.wd-chip.thread-chip').length===2`,'fold not drawn')
      await paint()
      const fold=await evalJs(`(()=>{const f=document.querySelector('.feed-fold').getBoundingClientRect();const t=document.querySelector('.wd-chip.thread-chip').getBoundingClientRect();
        return{text:document.querySelector('.feed-fold').textContent,feedChips:document.querySelectorAll('.wd-chip.feed-tile-chip').length,foldY:Math.round(f.y),threadY:Math.round(t.y),fx:Math.round(f.x),fw:Math.round(f.width)}})()`)
      assert.equal(fold.text,'10 feeds');assert.equal(fold.feedChips,1);assert(fold.foldY>fold.threadY,'the fold on its own row')
      measured.push({surface:'canvas-fold',theme,png:await shot(`canvas-${theme}-fold`),fold})
    }
    assert.deepEqual(clipboardCalls,[])
    assert.equal(measured.length,12,`${measured.length} records`)
    const receipt={status:'PASS',pid:process.pid,sessionId,muted:wc.isAudioMuted(),offscreen:true,nativeClipboardStubbed:true,rendererClipboardBlocked:true,clipboardPermissionsDenied:true,clipboardCalls,bundle,
      asked:await evalJs('window.feedFixture.asked.slice(0,40)'),tooltipNote:'hover shots draw the hovered element\'s own title attribute in an overlay; native tooltips are not capturable offscreen',measured}
    fs.writeFileSync(path.join(out,'capture-receipt.json'),JSON.stringify(receipt,null,2));console.log(JSON.stringify({status:'PASS',sessionId,shots:measured.length}));app.exit(0)
  }catch(error){
    let pageErrors=null;try{pageErrors=await within(evalJs('window.__pageErrors||null'),3000,'page errors unreadable')}catch(e){pageErrors=String(e)}
    let shotName=null;try{shotName=await shot('failure-'+(current||'start'))}catch{}
    console.error(error);console.error(JSON.stringify({step:current,pageErrors,console:consoleLog.slice(-8)},null,1))
    fs.writeFileSync(path.join(out,'capture-error.json'),JSON.stringify({error:String(error),stack:error.stack,step:current,shot:shotName,pageErrors,console:consoleLog,bundle,measured},null,2));app.exit(1)}
}).catch(error=>{console.error(error);app.exit(1)})

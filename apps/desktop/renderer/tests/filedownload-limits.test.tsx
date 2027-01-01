import {flush,JSDOM} from './harness'
import test from 'node:test'
import assert from 'node:assert/strict'
import * as mod from '../src/canvas/filedownload'
import * as rf from '../src/remotefiles'
import type { DesktopEvent } from '../../../../packages/contracts'
import type { NativeDesktop } from '../src/desktop'

// A delivered file is saved by Electron's native download straight to disk (main/remote-downloads.ts):
// no 256 MiB cap, and no fetch + Blob of the whole file in the page.
test('no in-page download cap or Blob reader is left',()=>{
  assert.equal('FILE_DOWNLOAD_MAX' in mod,false)
  assert.equal('readDownloadBlob' in mod,false)
})

for(const length of ['1024',String(300*1024*1024),String(33*1024*1024*1024)])test(`a ${length}-byte file starts a native download, not a refusal or a buffer`,async()=>{
  const dom=new JSDOM('<html><body></body></html>',{url:'http://localhost/'}),owner=dom.window.document
  const fetchBefore=globalThis.fetch,createBefore=window.URL.createObjectURL
  const create=owner.createElement.bind(owner),clicks:{href:string;name:string}[]=[],calls:{url:string;method?:string}[]=[]
  let blobs=0
  globalThis.fetch=(async(url:RequestInfo|URL,init?:RequestInit)=>{calls.push({url:String(url),method:init?.method});return new Response(null,{headers:{'Content-Length':length,'Content-Disposition':'inline; filename="big.bin"'}})}) as typeof fetch
  window.URL.createObjectURL=(()=>{blobs++;return 'blob:x'}) as typeof window.URL.createObjectURL
  owner.createElement=((tag:string,...args:unknown[])=>{const e=create(tag,...args as []);if(tag==='a')(e as HTMLAnchorElement).click=()=>clicks.push({href:(e as HTMLAnchorElement).getAttribute('href')!,name:(e as HTMLAnchorElement).download});return e}) as typeof owner.createElement
  try{
    await mod.downloadFile(owner,'/api/orgs/o/nodes/n/file?path=big.bin','big.bin')
    assert.equal(blobs,0,'no Blob of the file is made')
    assert.ok(calls.every(c=>c.method==='HEAD'),'the file body is never fetched into the page')
    assert.deepEqual(clicks,[{href:'/api/orgs/o/nodes/n/file?path=big.bin',name:'big.bin'}],'a native download anchor on the engine route')
  }finally{owner.createElement=create;globalThis.fetch=fetchBefore;window.URL.createObjectURL=createBefore;dom.window.close()}
})

test('an engine refusal shows in the card and starts nothing',async()=>{
  const dom=new JSDOM('<html><body></body></html>',{url:'http://localhost/'}),owner=dom.window.document
  const fetchBefore=globalThis.fetch,create=owner.createElement.bind(owner);let clicks=0
  globalThis.fetch=(async()=>new Response('no',{status:403})) as typeof fetch
  owner.createElement=((tag:string,...a:unknown[])=>{const e=create(tag,...a as []);if(tag==='a')(e as HTMLAnchorElement).click=()=>{clicks++};return e}) as typeof owner.createElement
  try{
    await assert.rejects(mod.downloadFile(owner,'/api/orgs/o/nodes/n/file?path=x','x'),/403/)
    assert.equal(clicks,0)
  }finally{owner.createElement=create;globalThis.fetch=fetchBefore;dom.window.close()}
})

test('downloadFile falls back to the main document if the popout closed during HEAD',async()=>{
  const dom=new JSDOM('<html><body></body></html>',{url:'http://localhost/'}),owner=dom.window.document
  const fetchBefore=globalThis.fetch,createMain=document.createElement.bind(document)
  const clicks:{owner:Document;href:string;name:string}[]=[]
  globalThis.fetch=(async()=>{Object.defineProperty(dom.window,'closed',{configurable:true,value:true});return new Response(null,{headers:{'Content-Disposition':'attachment; filename="voice.webm"'}})}) as typeof fetch
  document.createElement=((tag:string,...a:unknown[])=>{const e=createMain(tag,...a as []);if(tag==='a')(e as HTMLAnchorElement).click=()=>clicks.push({owner:e.ownerDocument,href:(e as HTMLAnchorElement).getAttribute('href')!,name:(e as HTMLAnchorElement).download});return e}) as typeof document.createElement
  try{
    await mod.downloadFile(owner,'/api/orgs/o/nodes/n/file?path=voice.webm','voice.webm')
    assert.deepEqual(clicks,[{owner:document,href:'/api/orgs/o/nodes/n/file?path=voice.webm',name:'voice.webm'}])
  }finally{document.createElement=createMain;globalThis.fetch=fetchBefore;dom.window.close()}
})

test('a post-HEAD or native download failure emits a clear error message for the window and popout toasts',()=>{
  let listener: ((event: DesktopEvent) => void) | null = null
  const old = Object.getOwnPropertyDescriptor(window, 'orgtreeDesktop')
  Object.defineProperty(window, 'orgtreeDesktop', {
    configurable: true,
    value: { onEvent: (fn: (event: DesktopEvent) => void) => { listener = fn; return () => { listener = null } } } as unknown as NativeDesktop,
  })
  const shown: string[] = []
  try {
    const off = rf.watchDownloadFailures(msg => shown.push(msg))
    listener!({ type: 'remote-file-download', data: { id: 'dl-1', name: 'ok.txt', received: 5, total: 5, state: 'completed' } })
    listener!({ type: 'remote-file-download', data: { id: 'dl-2', name: 'x.txt', received: 0, total: 5, state: 'cancelled' } })
    listener!({ type: 'remote-file-download', data: { id: 'dl-3', name: 'voice.webm', received: 0, total: 0, state: 'interrupted', status: 403 } })
    listener!({ type: 'remote-file-download', data: { id: 'dl-4', name: 'big.bin', received: 100, total: 500, state: 'interrupted' } })
    off()
    listener?.({ type: 'remote-file-download', data: { id: 'dl-5', name: 'late.bin', received: 0, total: 0, state: 'interrupted', status: 500 } })
    assert.deepEqual(shown, [
      'Download failed (403): voice.webm. Try again.',
      'Download failed: big.bin. The download broke off.',
    ])
    rf.forgetRemoteFiles()
    rf.downloadNews({ id: 'dl-6', name: 'secret.txt', received: 0, total: 0, state: 'interrupted', status: 403 })
    assert.equal(rf.transfersNow().at(-1)?.error, 'Download failed (403). Try again.')
    rf.forgetRemoteFiles()
  } finally {
    if (old) Object.defineProperty(window, 'orgtreeDesktop', old)
    else delete (window as unknown as { orgtreeDesktop?: unknown }).orgtreeDesktop
  }
})

// App settings > Runtime > Engine > Stop engine (main/engine-stop.ts; docket
// let-the-user-stop-the-engine-or-back-up-for-a-co). The row asks main, which
// confirms in a native dialog; nothing here stops an engine.
import { flush, inAct, mountView } from './harness'
import test from 'node:test'
import assert from 'node:assert/strict'
import { EngineStopSetting } from '../src/canvas/desktopsettings'
import type { NativeDesktop } from '../src/desktop'
import type { EngineStopState } from '../../../../packages/contracts'

function native(value?: Partial<NativeDesktop>) {
  Object.defineProperty(window, 'orgtreeDesktop', { value, configurable: true })
}
const ready: EngineStopState = { state: 'ready', stoppedByUser: false, label: 'Stop engine', visible: true, enabled: true }

test('Stop engine says what it does and asks main, which confirms before stopping', async () => {
  let asked = 0
  native({ getEngineStopState: async () => ready, stopEngine: async () => { asked++ } })
  const v = await mountView(<EngineStopSetting />, el => el)
  try {
    await inAct(async () => { await flush(5) })
    const text = v.el.textContent ?? ''
    assert.match(text, /Stops every agent until you start the engine again/)
    assert.match(text, /copy your data folder/)
    const button = [...v.el.querySelectorAll('button')].find(b => /Stop engine/.test(b.textContent ?? ''))!
    assert.ok(button, 'the button is rendered')
    assert.equal(button.disabled, false)
    await inAct(async () => { button.click(); await flush(5) })
    assert.equal(asked, 1)
  } finally { await v.unmount() }
})

test('Stop engine is greyed while there is no engine to stop', async () => {
  native({ getEngineStopState: async () => ({ ...ready, state: 'starting', enabled: false }), stopEngine: async () => {} })
  const v = await mountView(<EngineStopSetting />, el => el)
  try {
    await inAct(async () => { await flush(5) })
    const button = [...v.el.querySelectorAll('button')].find(b => /Stop engine/.test(b.textContent ?? ''))!
    assert.equal(button.disabled, true)
  } finally { await v.unmount() }
})

test('a browser or a remote window without the bridge shows no Stop engine row', async () => {
  native({})
  const v = await mountView(<EngineStopSetting />, el => el)
  try {
    await inAct(async () => { await flush(5) })
    assert.equal(v.el.textContent ?? '', '')
  } finally { await v.unmount() }
})

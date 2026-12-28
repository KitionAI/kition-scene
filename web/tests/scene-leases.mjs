// The commands of a scene edited with others, without a browser: node tests/scene-leases.mjs.
// useSceneLeases puts its own `execute` before the engine's, to take leases first. What a caller
// states after the parameters goes on to the engine whole (web/src/sceneLeases.ts).
import assert from 'node:assert/strict'
import { registerHooks } from 'node:module'

// The hook runs here outside a component and against a host of its own: React's hooks and the
// SDK's leases are these stand-ins.
const stands = {
  react: `
    export const useState = (first) => [first, () => {}]
    export const useRef = (first) => ({ current: first })
    export const useEffect = () => {}
    export const useLayoutEffect = (run) => { globalThis.leave = run() }
  `,
  '@kition/base/editor': `
    export const colourOf = () => ''
    export const useKitEditor = () => ({})
    export const kitLeases = () => ({ list: () => [], reconfirm: async () => ({ granted: true }) })
    export const withObjectLease = async (host, scope, edit) => {
      host.held.add(scope)
      try { await edit() } finally { host.held.delete(scope) }
      return { granted: true }
    }
  `,
}
registerHooks({
  resolve: (name, context, next) =>
    stands[name] ? { url: `data:text/javascript,${encodeURIComponent(stands[name])}`, shortCircuit: true } : next(name, context),
})
const { useSceneLeases } = await import('../src/sceneLeases.ts')

const cube = { type: 'object', page: 'scene.objects', id: 'cube' }
const host = { held: new Set(), readOnly: false, init: { capabilities: ['lease'] }, notify: () => assert.fail('no refusal') }
const ran = []
const execute = async (...call) => {
  ran.push([call, [...host.held]])
  return '{}'
}
const doc = {
  info: { inspected: { objects: [{ id: 1 }], mode: { mode: 'object' } } },
  commands: async () => [{ id: 'object.rename', mutates: true }, { id: 'scene.inspect', mutates: false }],
  invoke: async (name) => (name === 'sceneLeaseScopes' ? JSON.stringify([cube]) : assert.fail(name)),
  execute,
  tool: async () => ({}),
  liveUpdate: async () => null,
  modelBatch: async () => ({}),
}
useSceneLeases(host, doc, (key) => key)

const system = { kind: 'system', principal: 'kdm', label: 'a program' }
const agent = { state: { state: null }, set: null }
const step = { object: 'object:1', name: 'Chair' }
const lease = JSON.stringify({ type: 'object', page: 'scene.objects', id: 'cube' })
await doc.execute('object.rename', step, system, undefined, true)
await doc.execute('object.rename', step, system, agent)
await doc.execute('scene.inspect', {}, system, undefined, true)
await doc.execute('scene.inspect')
assert.deepEqual(ran, [
  [['object.rename', step, system, undefined, true], [lease]],
  [['object.rename', step, system, agent], [lease]],
  [['scene.inspect', {}, system, undefined, true], []],
  [['scene.inspect', {}], []],
])
assert.equal(host.held.size, 0, 'each step gave its lease back')
console.log('PASS what a caller states after the parameters reaches the engine under leases')
globalThis.leave()
assert.equal((await doc.execute('object.rename', step), ran.at(-1)[1].length), 0)
console.log('PASS and without leases a command runs as it is')

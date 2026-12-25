// Replays city.steps.json in your Kition Scene editor: it opens a new scene in the editor (in your
// browser) and sends the build to it through `kition mcp`, one action at a time, so you watch the
// city go up live: the ground, the roads, the buildings floor by floor, the trees, the lamps and the
// fountain.
//
//   node replay.mjs [city.steps.json] [--workspace replay-workspace] [--delay 0] [--no-open]
//
// Needs Node 20+ and Kition with its Scene kit:
//   npm install -g @kition/cli && kition kit install scene
// (or set KITION to another kition executable). Nothing else: no build, no npm install.
import { spawn } from 'node:child_process'
import { copyFileSync, existsSync, mkdirSync, readFileSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { createInterface } from 'node:readline'
import { fileURLToPath } from 'node:url'

const here = dirname(fileURLToPath(import.meta.url))
const argv = process.argv.slice(2)
const option = (name, fallback) => {
  const i = argv.indexOf(`--${name}`)
  return i >= 0 && argv[i + 1] && !argv[i + 1].startsWith('--') ? argv[i + 1] : fallback
}
const flag = (name) => argv.includes(`--${name}`)
const plain = argv.find((arg, i) => !arg.startsWith('--') && !(argv[i - 1] ?? '').match(/^--(workspace|delay)$/))
const doc = JSON.parse(readFileSync(resolve(plain ?? join(here, 'city.steps.json')), 'utf8'))
const workspace = resolve(option('workspace', join(here, 'replay-workspace')))
const delay = Number(option('delay', 0))
const kition = process.env.KITION ?? 'kition'

// A fresh scene to build in: city.kscene, or city 2.kscene, … when one is there already.
mkdirSync(workspace, { recursive: true })
let file = 'city.kscene'
for (let n = 2; existsSync(join(workspace, file)); n++) file = `city ${n}.kscene`
copyFileSync(join(here, 'blank.kscene'), join(workspace, file))

const fail = (message) => {
  console.error(message)
  process.exit(1)
}
const run = (args, options = {}) => {
  const child = spawn(kition, args, { stdio: ['pipe', 'pipe', 'pipe'], ...options })
  child.on('error', () => fail(`Cannot run \`${kition}\`. Install Kition first: npm install -g @kition/cli && kition kit install scene`))
  return child
}

// 1. The editor: Kition's gateway serves the workspace and opens the scene in the browser.
const gateway = run(['gateway', '--workspace', workspace, '--open', file, '--stdin-lifetime'])
const address = await new Promise((done) => {
  let err = ''
  gateway.stderr.on('data', (chunk) => {
    err += chunk
    const url = err.match(/https?:\/\/127\.0\.0\.1:\d+\/_signed\/\S+/)
    if (url) done(url[0])
  })
  gateway.on('exit', (code) => fail(`kition gateway stopped (${code}):\n${err}`))
})
if (!flag('no-open')) {
  const opener = process.platform === 'darwin' ? 'open' : process.platform === 'win32' ? 'explorer' : 'xdg-open'
  spawn(opener, [address], { stdio: 'ignore', detached: true }).unref()
}
console.log(`The editor is open in your browser (or open this address):\n  ${address}\n`)
console.log('Tip: look through the scene camera (the camera button on the right of the viewport, after')
console.log('the setup) and turn on Material shading (the globe button) to see the colours.\n')
const ask = createInterface({ input: process.stdin, output: process.stdout })
await new Promise((done) => ask.question('Press Enter to start the build… ', () => done()))
ask.close()

// 2. The build: kition mcp relays every scene_run to the editor that has the scene open.
const mcp = run(['mcp', '--workspace', workspace])
let buffer = ''
let id = 0
const waiting = new Map()
mcp.stdout.on('data', (chunk) => {
  buffer += chunk
  for (let i; (i = buffer.indexOf('\n')) >= 0; ) {
    const line = buffer.slice(0, i)
    buffer = buffer.slice(i + 1)
    try {
      const message = JSON.parse(line)
      waiting.get(message.id)?.(message)
      waiting.delete(message.id)
    } catch {
      // Not a message.
    }
  }
})
const rpc = (method, params) =>
  new Promise((done) => {
    id += 1
    waiting.set(id, done)
    mcp.stdin.write(JSON.stringify({ jsonrpc: '2.0', id, method, params }) + '\n')
  })
await rpc('initialize', { protocolVersion: '2025-06-18', capabilities: {}, clientInfo: { name: 'city-replay', version: '1' } })
mcp.stdin.write(JSON.stringify({ jsonrpc: '2.0', method: 'notifications/initialized' }) + '\n')
// An older Scene has no presence.agent (the agents' names for their cursors): the build goes on
// without it, and without cursors.
let named = true
const build = async (steps, what) => {
  const sent = named ? steps : steps.filter((step) => step.command !== 'presence.agent')
  const answer = await rpc('tools/call', { name: 'scene_run', arguments: { path: file, steps: sent } })
  const refusal = JSON.stringify(answer.error ?? answer.result?.structuredContent ?? answer.result ?? '')
  if (named && (answer.error || answer.result?.isError) && refusal.includes('presence.agent')) {
    named = false
    console.log('\n(This Scene names no agents: the build goes on without their cursors. Scene 0.2.2026122601 shows them.)')
    return build(steps, what)
  }
  if (answer.error || answer.result?.isError) fail(`${what} failed: ${refusal.slice(0, 600)}`)
  return answer.result?.structuredContent
}

const setup = await build(doc.setup, 'The setup')
if (!setup?.live) console.log('(The scene is not open in an editor: building the file without showing it.)')
const started = Date.now()
let phase = null
for (const [n, action] of doc.actions.entries()) {
  if (action.phase !== phase) {
    phase = action.phase
    console.log(`\n${phase}`)
  }
  await build(action.steps, action.label)
  process.stdout.write(`\r  ${n + 1}/${doc.actions.length}  ${action.label}`.padEnd(70))
  if (delay > 0) await new Promise((done) => setTimeout(done, delay))
}
await build(doc.finish, 'The finish')
console.log(`\n\nBuilt in ${((Date.now() - started) / 1000).toFixed(0)} s: ${doc.actions.length} actions. The scene is ${join(workspace, file)}.`)
console.log('Press Ctrl+C to stop the editor.')
mcp.stdin.end()

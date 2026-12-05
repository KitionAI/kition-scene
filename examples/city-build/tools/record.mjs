// Records the video: city.steps.json played in the Kition Scene editor's development page with six
// cursors (the editor's multiplayer presence), one per district, flying to where each action
// builds; at the end the viewport turns to path-traced rendering. For making the video only: the
// development page (and its scripted cursors) comes from a source build of kition-scene/web. To
// watch the build yourself, use ../replay.mjs with an installed Kition.
//
//   node replay.mjs [city.steps.json] [--url http://localhost:5173/dev.html]
//                   [--record frames/] [--fps 30] [--locale zh-CN] [--headless] [--max-frames N]
//
// Needs the Scene editor's development server (kition-scene/web: pnpm install && pnpm engine &&
// pnpm dev) and Playwright (`npm i playwright`). Without --record it plays in a browser window you
// can watch; with --record it saves one PNG per frame (1920 x 1080) to turn into a video.
import { readFileSync, mkdirSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { chromium } from 'playwright'

const here = dirname(fileURLToPath(import.meta.url))
const args = Object.fromEntries(
  process.argv.slice(2).reduce((out, arg, i, all) => (arg.startsWith('--') ? [...out, [arg.slice(2), all[i + 1]?.startsWith('--') || all[i + 1] === undefined ? true : all[i + 1]]] : out), []),
)
const url = args.url ?? 'http://localhost:5173/dev.html'
// The command file: `--steps <file>`, or the first plain argument, else city.steps.json here.
const plain = process.argv.slice(2).find((arg, i, all) => !arg.startsWith('--') && !(all[i - 1] ?? '').startsWith('--'))
const doc = JSON.parse(readFileSync(resolve(args.steps ?? plain ?? join(here, '..', 'city.steps.json')), 'utf8'))
const record = typeof args.record === 'string' ? resolve(args.record) : null
const fps = Number(args.fps ?? 30)
const MOVE = 9 // frames a cursor takes to fly to its next spot
const DWELL = 4 // frames it stays after building
const HOLD = Math.round(fps * 4) // the path-traced finale

if (record) mkdirSync(record, { recursive: true })
const browser = await chromium.launch({ headless: Boolean(record) || args.headless === true })
const page = await browser.newPage({ viewport: { width: 1920, height: 1080 } })
page.on('console', (m) => { if (m.type() === 'error' || m.type() === 'warning') console.log(`[editor ${m.type()}] ${m.text().slice(0, 300)}`) })
page.on('pageerror', (e) => console.log(`[editor error] ${e.message}`))
await page.goto(`${url}?presence=1&locale=${args.locale ?? 'zh-CN'}`, { waitUntil: 'load' })
// Open the blank scene through the page's file picker, then give the editor the whole window.
await page.locator('#file').setInputFiles(join(here, '..', 'blank.kscene'))
const kit = async () => {
  for (;;) {
    const frame = page.frames().find((f) => f.url().includes('/index.html'))
    if (frame && (await frame.evaluate(() => typeof window.kitScene === 'object' && document.title !== '').catch(() => false))) return frame
    await page.waitForTimeout(250)
  }
}
await page.waitForFunction(() => document.getElementById('status')?.textContent?.includes('blank'), null, { timeout: 60000 })
let editor = await kit()
if (!process.env.NO_FULL) await page.addStyleTag({ content: 'body > header { display: none !important } #kit { position: fixed !important; inset: 0 !important; width: 100vw !important; height: 100vh !important; border: 0 !important; z-index: 10 }' })
await page.waitForTimeout(1500)
editor = await kit()

// The person's own view changes (camera view, shading) run as them; the agents' builds run on the
// agent channel, with an editor state of their own, so the person's selection and panels stay put.
const run = (steps) => editor.evaluate((s) => window.kitScene.run(s), steps)
const build = async (steps) => {
  const answer = await page.evaluate((s) => window.devHost.connection().ai.run(s, false), steps)
  if (answer && answer.error) throw new Error(JSON.stringify(answer.error))
}
const painted = () => editor.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))))
await build(doc.setup)
await run([{ command: 'view.camera', params: {} }, { command: 'view.shading', params: { mode: 'material' } }]).catch((e) => console.log('view setup failed:', String(e).slice(0, 300)))

// Each agent's queue, and where its cursor is.
const agents = doc.agents.map((a, i) => ({ ...a, i, queue: doc.actions.filter((x) => x.agent === i), pos: null, from: null, to: null, t: 0, wait: i * 3, busy: null }))
const phases = [...new Set(doc.actions.map((a) => a.phase))]
const phaseOf = (p) => phases.indexOf(p)
const left = new Map(phases.map((p) => [p, doc.actions.filter((a) => a.phase === p).length]))
const open = () => phases.find((p) => left.get(p) > 0) // the phase under way: later ones wait for it
const ease = (t) => (t < 0.5 ? 2 * t * t : 1 - (-2 * t + 2) ** 2 / 2)
const home = [1, -1, 3.5]

let frame = 0
const shot = async () => {
  await painted()
  if (record) await page.screenshot({ path: join(record, `f${String(frame).padStart(5, '0')}.png`) })
  else await page.waitForTimeout(1000 / fps)
  frame += 1
}
const peers = (shown) =>
  process.env.NO_PEERS ? null : page.evaluate(
    (list) => window.devHost.setPeers(list),
    shown.map((a) => ({ principal: `agent:${a.i + 1}`, name: a.name, color: a.color, selection: [], agent: { origin: 'agent' }, viewport: { pointer: a.pos } })),
  )

for (const a of agents) a.pos = [home[0] + Math.cos(a.i) * 3, home[1] + Math.sin(a.i) * 3, home[2]]
let built = 0
const maxFrames = Number(args['max-frames'] ?? Infinity)
while (agents.some((a) => a.queue.length || a.busy) && frame < maxFrames) {
  const phase = open()
  for (const a of agents) {
    if (a.wait > 0) { a.wait -= 1; continue }
    if (a.busy) {
      a.t += 1
      const k = ease(Math.min(1, a.t / MOVE))
      a.pos = a.from.map((v, j) => v + (a.to[j] - v) * k + (j === 2 ? Math.sin(Math.PI * k) * 0.6 : 0))
      if (a.t === MOVE) {
        await build(a.busy.steps)
        left.set(a.busy.phase, left.get(a.busy.phase) - 1)
        built += 1
        a.busy = null
        a.wait = DWELL
      }
    } else if (a.queue.length && phaseOf(a.queue[0].phase) <= phaseOf(phase)) {
      a.busy = a.queue.shift()
      a.from = a.pos
      a.to = a.busy.at
      a.t = 0
    }
  }
  await peers(agents)
  await shot()
  if (frame % 60 === 0) console.log(`frame ${frame}: ${built}/${doc.actions.length} actions, phase ${phase ?? 'done'}`)
}
await build(doc.finish)
// The finale: the agents fly up and away, one by one; then the view is path-traced. (Moving
// cursors while the viewport path-traces drops the traced picture in this editor build, so the
// cursors are gone before it starts.)
const LEAVE = Math.round(fps * 1.5)
for (let f = 0; f < LEAVE; f++) {
  for (const a of agents) a.pos = a.pos.map((v, j) => v + [a.pos[0] - home[0], a.pos[1] - home[1], 1.5][j] * 0.035)
  await peers(agents.slice(0, Math.max(0, 6 - Math.floor(f / (LEAVE / 7)))))
  await shot()
}
await peers([])
await run([{ command: 'view.shading', params: { mode: 'rendered' } }]).catch((e) => console.log('finale view failed:', String(e).slice(0, 300)))
// Path tracing fills in over real time: a quick preview, then the viewport at full resolution,
// denoised. The finale's frames are spread over that time, and its last ones show it finished.
const progress = () => editor.evaluate(() => {
  const e = document.querySelector('[data-testid=scene-rendered-progress]')
  return e ? { samples: Number(e.dataset.samples), done: e.dataset.done === 'true' } : null
})
// The quick preview reports done, then the full-resolution pass starts over: finished means the
// refinement was seen under way and is done now (and stays done).
let refining = false
const finished = async () => {
  const p = await progress()
  if (p && !p.done && p.samples < 32) refining = true
  if (!refining) return false
  for (let i = 0; i < 6; i++) { const q = await progress(); if (!q || !q.done) return false; await page.waitForTimeout(250) }
  return true
}
// The rendered view starts as a plain picture until its first samples: wait for them unrecorded,
// so the material view turns straight into the traced one.
for (let i = 0; i < 400; i++) { const p = await progress(); if (p && p.samples >= 4) break; await page.waitForTimeout(100) }
for (let f = 0; f < HOLD; f++) {
  if (record) await page.waitForTimeout(f < HOLD - 20 ? 450 : 0)
  await finished()
  if (f === HOLD - 20) for (let i = 0; i < 600 && !(await finished()); i++) await page.waitForTimeout(250)
  await shot()
}
console.log(`done: ${frame} frames, ${doc.actions.length} actions${record ? `, frames in ${record}` : ''}`)
if (record) await browser.close()

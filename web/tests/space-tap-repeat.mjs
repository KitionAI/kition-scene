// test:fields's Space play and pause again and again: in CI (run 46277436372, Chromium) "a second
// tap pauses" failed once, gone on rerun. The pause is the one press test:fields makes while
// playback runs. Playwright sends a key's up only once the page has handled its down, so with the
// page's thread busy drawing playback (the GPU viewport reads each frame back) its press can last
// longer than a tap, and the editor rightly takes it for a hold (tests/space-tap.mjs). Each round
// taps Space to play, waits for the frames to advance, and taps again to pause, as test:fields
// does, with presses told taps by their events' time stamps; it prints how long the presses made
// during playback lasted and how many of them were holds.
// node tests/space-tap-repeat.mjs [chromium|webkit] [rounds, default 15]
// Rounds stop early when the browser's time (BUDGET_S, default 120 s) is spent.
import assert from 'node:assert/strict'
import { chromium, webkit } from 'playwright'
import { createServer } from 'vite'
import { TAP_MS, recordSpace, tapSpace } from './space-tap.mjs'

const which = process.argv[2] ?? 'chromium'
const rounds = Number(process.argv[3] ?? 15)
const budget = Number(process.env.BUDGET_S ?? 120) * 1000
const server = await createServer({ root: new URL('..', import.meta.url).pathname, configFile: new URL('../vite.config.ts', import.meta.url).pathname, server: { port: 0, host: '127.0.0.1' }, logLevel: 'error' })
await server.listen()
const gpuArgs = process.platform === 'darwin' ? ['--use-angle=metal', '--enable-gpu', '--ignore-gpu-blocklist'] : ['--enable-unsafe-swiftshader', '--ignore-gpu-blocklist']
const browser = await (which === 'webkit' ? webkit : chromium).launch(which === 'webkit' ? {} : { args: gpuArgs })
const context = await browser.newContext({ viewport: { width: 1440, height: 900 } })
await context.addInitScript((setting) => window.localStorage.setItem('kition.scene.gl', setting), process.env.KITION_SCENE_GL === 'off' ? 'off' : 'on')
const page = await context.newPage()
const errors = []
page.on('pageerror', (error) => errors.push(error.message))
const said = []
page.on('console', (message) => said.push(`${message.type()}: ${message.text()}`))
const until = async (check, message, timeout = 15000) => {
  const end = Date.now() + timeout
  while (Date.now() < end) {
    if (await check().catch(() => false)) return
    await page.waitForTimeout(50)
  }
  assert.fail(typeof message === 'function' ? await message() : message)
}

try {
  await page.goto(`http://127.0.0.1:${server.httpServer.address().port}/dev.html`)
  await page.waitForFunction(() => document.getElementById('status')?.textContent?.includes(' open in '), null, { timeout: 60000 })
  const kit = page.frameLocator('#kit')
  const frame = page.frames().find((item) => item.url().includes('index.html'))
  const viewport = kit.getByTestId('scene-viewport')
  await kit.locator('[data-testid="scene-viewport"][data-ready="true"]').waitFor({ timeout: 60000 })
  const box = await viewport.boundingBox()
  const animation = async () => (await page.evaluate(async () => window.devHost.connection().ai.inspect({ origin: 'system' }))).details.animation
  const play = kit.getByTestId('scene-timeline-play')
  const timeline = kit.getByTestId('scene-timeline')
  await recordSpace(frame)
  const tap = (playing, message) => tapSpace({ page, frame, play, until, playing, message })
  const during = []
  const began = Date.now()
  let round = 0
  for (; round < rounds && Date.now() - began < budget; round += 1) {
    // Each round plays from the range's start, so it never reaches the end and loops.
    const { start } = await animation()
    await frame.evaluate((frame) => window.kitScene.run([{ command: 'frame.set', params: { frame } }]), start)
    await until(async () => (await animation()).frame === start, `round ${round}: at frame ${start}`)
    await page.mouse.move(box.x + box.width / 2, box.y + box.height * 0.6)
    await kit.locator('.kui-app').focus()
    await tap(true, `round ${round}: a tap of Space plays`)
    await until(async () => (await animation()).frame > start + 2, `round ${round}: the frames advance`)
    during.push(...(await tap(false, `round ${round}: a second tap pauses`)))
    await until(async () => (await timeline.getAttribute('data-seeking')) == null, `round ${round}: no frame on its way`)
  }
  const holds = during.filter((length) => length >= TAP_MS)
  console.log(`presses of Space during playback (${which}): ${during.length} in ${round} rounds, ${holds.length} lasted ${TAP_MS} ms or more (taken for holds); longest ${Math.max(...during)} ms; all: ${during.join(', ')}`)
  assert.ok(round > 0, 'at least one round ran')
  assert.deepEqual(errors, [], 'no page errors')
  console.log(`PASS Space plays and pauses, ${round} rounds (${which})`)
} catch (error) {
  console.log(said.slice(-40).join('\n'))
  throw error
} finally {
  await browser.close()
  await server.close()
}

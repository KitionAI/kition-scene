// The person's view kept with the host while they work, through the development host:
// node tests/view-state.mjs [chromium|webkit]. With autosave off (no save happens), a change of the
// view (the viewport zoomed, the current frame moved) is written to the host a moment after it
// rests, without a save and without an edit; a reload puts it back. (The page going away writes it
// at once too; the development host closes its connection before the page goes, so that write is
// not checked here.)
import { chromium, webkit } from 'playwright'
import { createServer } from 'vite'

const which = process.argv[2] ?? 'chromium'
const server = await createServer({ configFile: new URL('../vite.config.ts', import.meta.url).pathname, server: { port: 0, host: '127.0.0.1' }, logLevel: 'error' })
await server.listen()
const origin = `http://127.0.0.1:${server.httpServer.address().port}`
const browser = await (which === 'webkit' ? webkit : chromium).launch()
const context = await browser.newContext({ viewport: { width: 1280, height: 860 } })
await context.addInitScript(() => {
  window.localStorage.setItem('kition.scene.gl', 'off')
  // No save writes the view state here: only the keeping while the person works does.
  window.localStorage.setItem('kit.scene.autosave', 'off')
})
const page = await context.newPage()
const errors = []
let failures = 0
page.on('pageerror', (error) => errors.push(error.message))
const step = (name, ok, detail = '') => {
  if (!ok) failures += 1
  console.log(`${ok ? 'PASS' : 'FAIL'} ${which} ${name}${detail ? ` - ${detail}` : ''}`)
}
const until = async (check, tries = 60) => {
  for (let i = 0; i < tries; i += 1) {
    if (await check().catch(() => false)) return true
    await page.waitForTimeout(100)
  }
  return false
}
const kit = page.frameLocator('#kit')
const kitFrame = () => page.frames().find((frame) => frame !== page.mainFrame())
const run = (steps) => kitFrame().evaluate((list) => window.kitScene.run(list), steps)
const kept = () => page.evaluate(() => window.devHost.history.viewState('Sample.kscene')?.state ?? null)
const version = () => page.evaluate(() => window.devHost.files.get('Sample.kscene')?.version ?? 0)

try {
  await page.goto(`${origin}/dev.html`)
  await kit.getByTestId('scene-viewport').waitFor({ timeout: 90000 })
  await page.waitForTimeout(1500)
  const before = JSON.stringify(await kept())
  await run([{ command: 'frame.set', params: { frame: 17 } }, { command: 'view.grid', params: { on: false } }])
  step('not written while the view moves', JSON.stringify(await kept()) === before)
  step('written a moment after it rests', await until(async () => {
    const state = await kept()
    return state?.v === 1 && state.frame === 17 && state.grid === false
  }), JSON.stringify(await kept()))
  step('without a save', (await version()) === 1)
  step('and without an edit', (await kit.getByTestId('scene-save-state').getAttribute('data-state')) === 'saved')
  await page.evaluate(() => window.devHost.reload())
  await kit.getByTestId('scene-viewport').waitFor({ timeout: 90000 })
  const details = async () => (await page.evaluate(async () => window.devHost.connection().ai.inspect({ origin: 'system' }))).details
  step('a reload puts it back', await until(async () => {
    const now = await details()
    return now?.animation?.frame === 17 && now?.view?.grid === false
  }, 100))
  step('no page errors', errors.length === 0, errors.join(' | '))
} catch (error) {
  failures += 1
  console.log(`FAIL ${which} ${error instanceof Error ? error.message.split('\n')[0] : String(error)}`)
} finally {
  await browser.close()
  await server.close()
}
process.exit(failures ? 1 : 0)

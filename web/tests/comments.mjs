// Comments on a scene, through the development host: node tests/comments.mjs [chromium|webkit].
// The person selects the cube and starts a thread from the frame's comments panel: it is anchored
// to the cube's record and pinned over the viewport at the cube; a reply joins it; resolving takes
// the pin away; with nothing selected a new thread's field opens without a place and cannot be
// sent until the person chooses one: a press on empty space puts it on the whole scene, without a
// pin (plan 5.2 D5, D9); the scene saves itself with the threads; the thread deleted leaves the
// other.
// Needs the engine built into public/ (pnpm run engine). Run it with no HTTP proxy set.
import { chromium, webkit } from 'playwright'
import { createServer } from 'vite'

const which = process.argv[2] ?? 'chromium'
const server = await createServer({ configFile: new URL('../vite.config.ts', import.meta.url).pathname, server: { port: 0, host: '127.0.0.1' }, logLevel: 'error' })
await server.listen()
const origin = `http://127.0.0.1:${server.httpServer.address().port}`
const browser = await (which === 'webkit' ? webkit : chromium).launch()
const context = await browser.newContext({ viewport: { width: 1440, height: 900 } })
context.setDefaultTimeout(15000)
// Headless browsers have no GPU: the software viewport draws.
await context.addInitScript(() => window.localStorage.setItem('kition.scene.gl', 'off'))
const page = await context.newPage()
const errors = []
let failures = 0
page.on('pageerror', (error) => errors.push(error.message))
const step = (name, ok, detail = '') => {
  if (!ok) failures += 1
  console.log(`${ok ? 'PASS' : 'FAIL'} ${which} ${name}${detail ? ` - ${detail}` : ''}`)
}
const until = async (check, tries = 100) => {
  for (let i = 0; i < tries; i += 1) {
    if (await check().catch(() => false)) return true
    await page.waitForTimeout(100)
  }
  return false
}
const kit = page.frameLocator('#kit')
const kitFrame = () => page.frames().find((frame) => frame !== page.mainFrame())
const run = (steps) => kitFrame().evaluate((list) => window.kitScene.run(list), steps)
const ai = (steps) => page.evaluate(async (steps) => window.devHost.connection().ai.run(steps, false), steps)
const threads = async () => (await ai([{ command: 'comment.list', params: {} }])).completed[0].result.threads
const panel = () => kit.getByTestId('scene-comments-panel')
async function openPanel() {
  if ((await panel().count()) === 0) await kit.getByTestId('scene-comments').click()
  return until(async () => (await panel().count()) === 1)
}
async function newThread(text) {
  const start = (await kit.getByTestId('scene-comments-panel-new').count()) ? kit.getByTestId('scene-comments-panel-new') : kit.getByTestId('scene-comments-panel-empty-new')
  await start.click()
  const input = kit.getByTestId('scene-comments-panel-composer-input')
  if (!(await until(async () => (await input.count()) === 1))) return false
  await input.fill(text)
  await kit.getByTestId('scene-comments-panel-composer-send').click()
  return true
}

try {
  await page.goto(`${origin}/dev.html?locale=en-US`)
  await kit.getByTestId('scene-viewport').waitFor({ timeout: 90000 })
  await page.waitForTimeout(800)
  step('the comments button is in the top bar', (await kit.getByTestId('scene-comments').count()) === 1)

  // On the cube: selected, a new thread from the panel goes on it.
  await run([{ command: 'select.objects', params: { objects: ['Cube'] } }])
  step('the comments panel opens', await openPanel())
  step('a new thread asks for its text', await newThread('Bevel these edges'))
  step('the engine holds the thread', await until(async () => (await threads()).length === 1))
  let [thread] = await threads()
  step('anchored to the cube', thread.anchor.ids?.length === 1 && thread.anchor.label === 'On Cube', JSON.stringify(thread.anchor))
  step('with its text', thread.comments[0]?.body === 'Bevel these edges', JSON.stringify(thread.comments))
  step('the panel lists it', await until(async () => (await panel().textContent()).includes('Bevel these edges')))
  step('its pin shows over the viewport', await until(async () => (await kit.getByTestId(`scene-comment-marker-${thread.id}`).count()) === 1))

  // A reply.
  await ai([{ command: 'comment.reply', params: { id: thread.id, body: 'Done' } }])
  step('the reply is in the thread', await until(async () => (await threads())[0]?.comments.length === 2))

  // Resolved: the pin goes.
  await ai([{ command: 'comment.resolve', params: { id: thread.id } }])
  step('a resolved thread has no pin', await until(async () => (await kit.getByTestId(`scene-comment-marker-${thread.id}`).count()) === 0))

  // Nothing selected: the field opens without a place, says so and holds its Send; a press on
  // empty space chooses the whole scene, and the thread goes there, without a pin.
  await run([{ command: 'edit.deselectAll', params: {} }])
  const start = (await kit.getByTestId('scene-comments-panel-new').count()) ? kit.getByTestId('scene-comments-panel-new') : kit.getByTestId('scene-comments-panel-empty-new')
  await start.click()
  const input = kit.getByTestId('scene-comments-panel-composer-input')
  const sendButton = kit.getByTestId('scene-comments-panel-new-thread').getByTestId('scene-comments-panel-composer-send')
  const label = kit.getByTestId('scene-comments-panel-new-thread').locator('.kui-comment-anchor-label')
  const fieldLabel = async () => ((await label.count()) ? ((await label.textContent()) ?? '').trim() : null)
  step('a second thread starts', await until(async () => (await input.count()) === 1))
  await input.fill('Warmer light overall')
  step('the field asks for a place', await until(async () => (await fieldLabel()) === 'Click to place the comment'))
  step('its Send waits for a place', await until(async () => sendButton.isDisabled()))
  step('no thread yet', (await threads()).length === 1)
  step('the viewport asks for a place', await until(async () => (await kit.getByTestId('scene-comment-place').count()) === 1))
  const area = await kit.getByTestId('scene-comment-place').boundingBox()
  await page.mouse.click(area.x + 60, area.y + area.height - 90)
  step('a press on empty space chooses the whole scene', await until(async () => (await fieldLabel()) === 'The whole scene'))
  // The text stays the person's: typed again only if choosing the place emptied the field.
  if (!(await input.inputValue()).trim()) await input.fill('Warmer light overall')
  step('then Send is enabled', await until(async () => sendButton.isEnabled()))
  await sendButton.click()
  step('on the whole scene', await until(async () => (await threads()).length === 2))
  const scene = (await threads())[1]
  step('its anchor is the scene', scene.anchor.page === 'scene' && !scene.anchor.ids, JSON.stringify(scene.anchor))

  // The scene saves itself with the threads.
  const version = () => page.evaluate(() => window.devHost.files.get('Sample.kscene')?.version ?? 0)
  step('the comments are saved', await until(async () => (await version()) > 1, 100))

  // Deleted: the other stays.
  await ai([{ command: 'comment.delete', params: { id: thread.id } }])
  step('the deleted thread is gone, the other stays', await until(async () => {
    const left = await threads()
    return left.length === 1 && left[0].id === scene.id
  }))
  step('no page errors', errors.length === 0, errors.join(' | '))
} catch (error) {
  failures += 1
  console.log(`FAIL ${which} ${error instanceof Error ? error.message.split('\n')[0] : String(error)}`)
} finally {
  await browser.close()
  await server.close()
}
process.exit(failures ? 1 : 0)

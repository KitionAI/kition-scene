// The comments panel writes through the SDK's shared comment commands, for an editor and for a
// person who may only comment: node tests/comments-panel.mjs [chromium|webkit].
// The editor starts a thread on the cube from the panel, replies in it, edits the first comment
// with the panel's pencil and deletes the reply with its bin: each one changes the engine's thread,
// with no error shown (the panel names a comment by its own `comment:…` id, as the shared commands
// take it). Then a person who may only comment (`?role=commenter`) starts a thread on the cube from
// the panel and sends it: the engine holds it (the comment commands are the ones a read-only
// document still runs for them). Needs the engine built into public/ (pnpm run engine). Run it with
// no HTTP proxy set.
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
const threads = async () => (await page.evaluate(async () => window.devHost.connection().ai.run([{ command: 'comment.list', params: {} }], false))).completed[0].result.threads
const panel = () => kit.getByTestId('scene-comments-panel')
const errorShown = async () => (await kit.locator('.kui-toast[data-level="error"]').count()) > 0
async function open(role) {
  await page.goto(`${origin}/dev.html?locale=en-US${role ? `&role=${role}` : ''}`)
  await kit.locator('[data-testid="scene-viewport"][data-ready="true"]').waitFor({ timeout: 90000 })
  await page.waitForTimeout(800)
}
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
  // The editor.
  await open(null)
  await run([{ command: 'select.objects', params: { objects: ['Cube'] } }])
  step('the comments panel opens', await openPanel())
  step('a thread starts on the cube', await newThread('Bevel these edges'))
  step('the engine holds it', await until(async () => (await threads()).length === 1))
  const row = kit.getByTestId('scene-comments-panel-thread').first()
  await row.click()
  const reply = row.getByTestId('scene-comments-panel-thread-reply-input')
  await reply.fill('Which edges?')
  await row.getByTestId('scene-comments-panel-thread-reply-send').click()
  step('a reply joins it', await until(async () => (await threads())[0]?.comments.length === 2))
  // The first comment's pencil, a new text, Save.
  await row.locator('[data-testid="scene-comments-panel-thread-comment"]').first().hover()
  await row.getByTestId('scene-comments-panel-thread-edit').first().click()
  const editor = row.getByTestId('scene-comments-panel-thread-editor-input')
  step('the pencil opens the comment for editing', await until(async () => (await editor.count()) === 1))
  await editor.fill('Bevel the top edges')
  await row.getByTestId('scene-comments-panel-thread-editor-send').click()
  step('the edit from the panel changes the comment', await until(async () => (await threads())[0]?.comments[0]?.body === 'Bevel the top edges'), JSON.stringify((await threads())[0]?.comments.map((c) => c.body)))
  step('the edit shows no error', !(await errorShown()))
  // The reply's bin.
  await row.locator('[data-testid="scene-comments-panel-thread-comment"]').nth(1).hover()
  await row.getByTestId('scene-comments-panel-thread-delete').nth(1).click()
  step('the bin from the panel deletes the reply', await until(async () => (await threads())[0]?.comments.length === 1), JSON.stringify((await threads())[0]?.comments.map((c) => c.body)))
  step('the delete shows no error', !(await errorShown()))
  // The scene saves itself with the thread.
  await until(async () => page.evaluate(() => window.devHost.changes.at(-1)?.dirty !== true), 50)

  // A person who may only comment.
  await open('commenter')
  const before = (await threads()).length
  await run([{ command: 'select.objects', params: { objects: ['Cube'] } }])
  step("the commenter's comments panel opens", await openPanel())
  step('the commenter starts a thread', await newThread('A darker cube, please'))
  step('the engine holds the commenter\'s thread', await until(async () => (await threads()).length === before + 1), JSON.stringify((await threads()).map((t) => t.comments[0]?.body)))
  step("the commenter's thread shows no error", !(await errorShown()))
  step('no page errors', errors.length === 0, errors.join(' | '))
} catch (error) {
  failures += 1
  console.log(`FAIL ${which} ${error instanceof Error ? error.message.split('\n')[0] : String(error)}`)
} finally {
  await browser.close()
  await server.close()
}
process.exit(failures ? 1 : 0)

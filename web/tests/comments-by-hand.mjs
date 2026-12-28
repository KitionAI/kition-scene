// Comments by hand (comments-by-hand-1216, rules H1-H10): a person selects something in a scene
// and comments on exactly that, with the real mouse and keyboard, through the development host.
// Commands only read the state back for a check (`comment.list`, the editor's state, where the
// engine draws an object), except where the step says a person has no other way.
//
//   node tests/comments-by-hand.mjs <chromium|webkit> [--record <dir>]
//
// Without --record it is a test: every check must pass (exit status 1 otherwise). With --record it
// goes on after a failed check, takes a PNG of the 1440x900 page after each step into <dir> and
// writes <dir>/result.json. A check that needs what the installed @kition/base lacks is skipped and
// says so (found from the installed package, not from its version). Needs the engine built into
// public/ (pnpm run engine). Run it with no HTTP proxy set.
import { execFileSync } from 'node:child_process'
import { mkdirSync, writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { chromium, webkit } from 'playwright'
import { createServer } from 'vite'

const which = process.argv[2] ?? 'chromium'
const at = process.argv.indexOf('--record')
const record = at > 0 ? resolve(process.argv[at + 1] ?? 'test-results/comments-by-hand') : null
if (record) mkdirSync(record, { recursive: true })
const commit = (() => {
  if (process.env.KIT_COMMIT) return process.env.KIT_COMMIT
  try {
    return execFileSync('git', ['rev-parse', 'HEAD'], { cwd: fileURLToPath(new URL('..', import.meta.url)), encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] }).trim()
  } catch {
    return 'unknown'
  }
})()

const server = await createServer({ configFile: fileURLToPath(new URL('../vite.config.ts', import.meta.url)), server: { port: 0, host: '127.0.0.1' }, logLevel: 'error' })
await server.listen()
const origin = `http://127.0.0.1:${server.httpServer.address().port}`
const browser = await (which === 'webkit' ? webkit : chromium).launch()
const context = await browser.newContext({ viewport: { width: 1440, height: 900 } })
context.setDefaultTimeout(15000)
// Headless browsers have no GPU: the software viewport draws (as web/tests/comments.mjs).
await context.addInitScript(() => window.localStorage.setItem('kition.scene.gl', 'off'))
const page = await context.newPage()
const errors = []
page.on('pageerror', (error) => errors.push(error.message))
const kit = page.frameLocator('#kit')
const mod = (await page.evaluate(() => /Mac|iPhone|iPad/i.test(navigator.platform))) ? 'Meta' : 'Control'
const NEW_COMMENT_KEY = `${mod}+Alt+KeyM`

/** A failed check: the step ends with this note (in a test, the run fails). */
class Check extends Error {
  constructor(note, status = 'fail') {
    super(note)
    this.status = status
  }
}
const check = (ok, note, status = 'fail') => {
  if (!ok) throw new Check(note, status)
}
const steps = []
let current = null
/** A check that cannot apply here: said, and noted in the step, not failed. */
function skip(name, reason) {
  console.log(`  SKIP ${which} ${current?.id ?? '-'} ${name} - ${reason}`)
  current?.skipped.push(`${name}: ${reason}`)
}
/** A picture of this moment of the step, `<id>-<what>.png`; `main`: the step's picture (its `shot`). */
async function snap(what, main = false) {
  if (!record || !current) return
  // What the step opened has finished appearing (a popover fades in).
  await page.waitForTimeout(450)
  const name = `${current.id}-${what}.png`
  await page.screenshot({ path: join(record, name) }).catch(() => undefined)
  if (main) current.shot = name
}
async function step(id, rule, title, run) {
  let status = 'pass'
  let note
  current = { id, shot: null, skipped: [] }
  try {
    await run()
  } catch (error) {
    status = error instanceof Check ? error.status : 'fail'
    note = error instanceof Check ? error.message : `error: ${String(error?.message ?? error).split('\n')[0]}`
  }
  // No step ends with an error shown to the person ("The command failed").
  const failedToast = kit.locator('.kui-toast[data-level="error"]')
  if (status === 'pass' && (await visible(failedToast))) {
    status = 'fail'
    note = `an error shows: ${(await failedToast.first().textContent())?.trim()}`
  }
  if (status === 'pass' && current.skipped.length) note = `skipped: ${current.skipped.join('; ')}`
  let shot = current.shot
  if (record && !shot) {
    shot = `${id}.png`
    await page.waitForTimeout(450)
    await page.screenshot({ path: join(record, shot) }).catch(() => undefined)
  }
  current = null
  steps.push({ id, rule, title, status, ...(note ? { note } : {}), ...(record ? { shot } : {}) })
  console.log(`${status.toUpperCase()} ${which} ${id}${note ? ` - ${note}` : ''}`)
}

const until = async (test, tries = 60) => {
  for (let i = 0; i < tries; i += 1) {
    if (await test().catch(() => false)) return true
    await page.waitForTimeout(100)
  }
  return false
}
const visible = async (locator) => (await locator.count()) > 0 && (await locator.first().isVisible())
const boxOf = async (locator) => ((await visible(locator)) ? locator.first().boundingBox() : null)
const frame = async () => (await page.$('#kit')).contentFrame()
const scene = async (fn, arg) => (await frame()).evaluate(fn, arg)
/** The scene as the person's editor shows it. */
const state = () => scene(() => window.kitScene.state())
const selectedNames = async () => {
  const shown = await state()
  return shown.objects.filter((object) => shown.selected.includes(object.id)).map((object) => object.name).sort()
}
const threads = async () => (await page.evaluate(async () => window.devHost.connection().ai.run([{ command: 'comment.list', params: {} }], false))).completed[0]?.result?.threads ?? []
const threadOf = async (id) => (await threads()).find((t) => t.id === id) ?? null
/** The record of the object named `name` (what a thread's anchor names). */
const recordOf = (name) =>
  scene(async (name) => {
    const shown = window.kitScene.state()
    const object = shown.objects.find((item) => item.name === name)
    if (!object) return null
    const tags = JSON.parse(await window.kitScene.engine().invoke('collaborationPanelIds'))
    return Object.entries(tags).find(([, tag]) => tag === `object.${object.id}`)?.[0] ?? null
  }, name)
/** Where the engine draws an object (its record), in page pixels: the box of its picture in the view. */
async function screenBox(recordId) {
  const inner = await scene(async (recordId) => {
    const doc = window.kitScene.engine()
    const [rect] = JSON.parse(await doc.invoke('collaborationPlaces', JSON.stringify([recordId])))
    const canvas = document.querySelector('[data-testid="scene-viewport"] canvas')?.getBoundingClientRect()
    if (!rect || !canvas) return null
    const sx = canvas.width / Math.max(1, doc.info.width)
    const sy = canvas.height / Math.max(1, doc.info.height)
    return { x: canvas.x + sx * rect.x, y: canvas.y + sy * rect.y, width: sx * rect.width, height: sy * rect.height }
  }, recordId)
  if (!inner) return null
  const offset = await page.$('#kit').then((node) => node.boundingBox())
  return { x: inner.x + offset.x, y: inner.y + offset.y, width: inner.width, height: inner.height }
}
const centre = async (recordId) => {
  const b = await screenBox(recordId)
  return b && { x: b.x + b.width / 2, y: b.y + b.height / 2 }
}
const near = (a, b, by = 3) => Math.abs(a - b) <= by
/**
 * The object's centre once the view stands still: New Comment opens the panel, which narrows the
 * view, and the engine draws the picture in the new size a moment later.
 */
const settledCentre = async (recordId) => {
  let last = null
  await until(async () => {
    const at = await centre(recordId)
    const still = Boolean(at && last) && near(at.x, last.x, 1) && near(at.y, last.y, 1)
    last = at
    return still && (await scene(() => {
      const canvas = document.querySelector('[data-testid="scene-viewport"] canvas').getBoundingClientRect()
      const { width, height } = window.kitScene.engine().info
      return Math.abs(width / height - canvas.width / canvas.height) < 0.02
    }))
  }, 50)
  return last
}
const overlaps = (a, b) => a && b && a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height
const viewport = kit.getByTestId('scene-viewport')
const panel = kit.getByTestId('scene-comments-panel')
const composer = kit.getByTestId('scene-comments-panel-composer-input')
const newThread = kit.getByTestId('scene-comments-panel-new-thread')
const marker = (thread) => kit.getByTestId(`scene-comment-marker-${thread}`)
const popover = (thread) => kit.getByTestId(`scene-comment-marker-${thread}-popover`)
const panelRow = (thread) => kit.locator(`[data-testid="scene-comments-panel-thread"][data-thread="${thread}"]`)
const pending = kit.getByTestId('scene-comment-pending')
const placeMode = kit.getByTestId('scene-comment-place')
const sceneMark = kit.getByTestId('scene-comment-scene-mark')
/** Where a thread's pin points (its bottom-left corner), in page pixels; null without a pin. */
const pinAt = async (thread) => {
  const box = await boxOf(marker(thread))
  return box ? { x: box.x, y: box.y + box.height } : null
}
/**
 * Whether the thread has a pin: its own, or the one it shares with the other open threads at the
 * same place (an SDK that draws threads at one place as one pin with their number).
 */
const hasPin = async (thread) => {
  if (await visible(marker(thread))) return true
  const anchor = JSON.stringify((await threadOf(thread))?.anchor?.ids ?? null)
  for (const pin of await kit.locator('.scene-comment-pin').all()) {
    if (!(await pin.isVisible()) || !/^\d+$/.test(((await pin.textContent()) ?? '').trim())) continue
    const lead = await threadOf(await pin.getAttribute('data-thread'))
    if (lead && JSON.stringify(lead.anchor?.ids ?? null) === anchor) return true
  }
  return false
}
/** Whether the thread's pin is at the object's top-right corner in the view. */
const pinOnCorner = async (thread, recordId) => {
  const pin = await pinAt(thread)
  const b = await screenBox(recordId)
  if (!pin || !b) return false
  return near(pin.x, b.x + b.width, 4) && near(pin.y, b.y, 4)
}
/** The label the new thread's field shows for its place. */
const fieldLabel = async () => {
  const label = newThread.locator('.kui-comment-anchor-label')
  return (await visible(label)) ? (await label.textContent())?.trim() : null
}
async function showPanel(shown) {
  if ((await visible(panel)) === shown) return
  const button = kit.getByTestId('scene-comments')
  if (!(await visible(button))) return
  await button.click()
  await until(async () => (await visible(panel)) === shown, 30)
}
/** Starts a thread from the panel's New. */
async function panelNew() {
  await showPanel(true)
  const start = (await kit.getByTestId('scene-comments-panel-new').count()) ? kit.getByTestId('scene-comments-panel-new') : kit.getByTestId('scene-comments-panel-empty-new')
  if (await visible(start)) await start.click()
}
/** Types a comment in the open field and sends it with Mod+Enter. */
async function send(text) {
  const focused = await composer.evaluate((node) => node === node.ownerDocument.activeElement).catch(() => false)
  if (!focused) await composer.click()
  await page.keyboard.type(text)
  await page.keyboard.press(`${mod}+Enter`)
}
/** Cancels an open comment field (Escape in it) and a place asked for. */
async function cancelField() {
  if (await visible(composer)) {
    const focused = await composer.evaluate((node) => node === node.ownerDocument.activeElement).catch(() => false)
    if (!focused) await composer.click()
    await page.keyboard.press('Escape')
  }
  if (await visible(placeMode)) await page.keyboard.press('Escape')
  await until(async () => !(await visible(composer)) && !(await visible(placeMode)), 20)
}
/** Opens the viewport's menu at a page point; answers its New Comment row, or null. */
async function contextRow(x, y) {
  await page.mouse.click(x, y, { button: 'right' })
  await kit.getByTestId('scene-context-menu').first().waitFor({ timeout: 3000 }).catch(() => undefined)
  const row = kit.getByTestId('scene-context-comment')
  return (await visible(row)) ? row : null
}
async function closeMenu() {
  if (await visible(kit.getByTestId('scene-context-menu'))) await page.keyboard.press('Escape')
  await until(async () => !(await visible(kit.getByTestId('scene-context-menu'))), 10)
}
/** A point of the viewport where no object is drawn (its lower left). */
const emptySpot = async () => {
  const box = await viewport.boundingBox()
  return { x: box.x + 60, y: box.y + box.height - 90 }
}
/** A press on empty space: nothing selected. */
async function pressEmpty() {
  const spot = await emptySpot()
  await page.mouse.click(spot.x, spot.y)
  await until(async () => (await state()).selected.length === 0, 20)
}
/** Presses the object (its record) in the view: it alone is selected. */
async function pressObject(recordId, name) {
  let at = await centre(recordId)
  const area = await viewport.boundingBox()
  const inView = (p) => p && p.x > area.x + 20 && p.x < area.x + area.width - 20 && p.y > area.y + 20 && p.y < area.y + area.height - 20
  if (!inView(at)) {
    // Out of view (an earlier step left the view elsewhere): the outliner selects it and Numpad .
    // frames it, as a person brings it back.
    const id = (await state()).objects.find((object) => object.name === name)?.id
    await kit.locator(`[data-testid="scene-outliner-item"][data-id="${id}"]`).first().click()
    await focusEditor()
    await page.keyboard.press('NumpadDecimal')
    await until(async () => inView(await centre(recordId)), 30)
    await page.waitForTimeout(300)
    at = await centre(recordId)
  }
  check(at, `${name} is not drawn in the view`)
  await page.mouse.click(at.x, at.y)
  check(await until(async () => (await selectedNames()).join() === name, 30), `pressing ${name} does not select it (${(await selectedNames()).join()})`)
  return at
}
/** Gives the keyboard to the editor, as a click on its empty top bar would. */
const focusEditor = () => kit.locator('.kui-app').first().focus()
async function openScene(role) {
  // `kdm-state=1`: the development host keeps each document's KDM state, as a real host does; a
  // commenter's comments live there alone (a read-only document's file is never written).
  const query = new URLSearchParams({ locale: 'en-US', 'kdm-state': '1', ...(role ? { role } : {}) })
  if (page.url().startsWith(origin)) {
    await page.evaluate(async (search) => {
      history.replaceState(null, '', `${location.pathname}?${search}`)
      await window.devHost.reload()
    }, query.toString())
  } else {
    await page.goto(`${origin}/dev.html?${query}`)
  }
  await page.waitForFunction(() => document.getElementById('status')?.textContent?.includes(' open in '), null, { timeout: 90000 })
  await kit.locator('[data-testid="scene-viewport"][data-ready="true"]').waitFor({ timeout: 90000 })
  await (await frame()).waitForFunction(() => window.kitScene != null, null, { timeout: 60000 })
  await page.waitForTimeout(800)
}
/** Saves (Mod+S) and waits until the host holds it. */
async function save() {
  await focusEditor()
  await page.keyboard.press(`${mod}+s`)
  await until(async () => page.evaluate(() => window.devHost.changes.at(-1)?.dirty !== true), 50)
}

let cube = null
/** The cube as `comment.list` names it to an agent (`object:<n>`), which reads the threads here. */
let cubeTyped = null
let posted = null
/** The thread the commenter of step 7 posted. */
let commenters = null

try {
  await openScene(null)
  cube = await recordOf('Cube')
  if (!cube) throw new Error('the sample has no Cube')
  cubeTyped = `object:${(await state()).objects.find((object) => object.name === 'Cube').id}`

  await step('1-select', ['H1'], 'Press the cube in the viewport', async () => {
    await pressEmpty()
    await pressObject(cube, 'Cube')
  })

  await step('2-start', ['H3', 'H4', 'H1'], "Right-click the cube and choose New comment in its menu", async () => {
    const at = await centre(cube)
    const row = await contextRow(at.x, at.y)
    await snap('menu')
    let missing = null
    if (row) await row.click()
    else {
      missing = "the cube's menu has no New comment row (the shortcut was used to go on)"
      await closeMenu()
      await focusEditor()
      await page.keyboard.press(NEW_COMMENT_KEY)
      if (!(await until(async () => visible(composer), 20))) await panelNew()
    }
    check(await until(async () => visible(composer), 30), 'no comment field opened')
    await snap('field', true)
    const label = await fieldLabel()
    check(label === 'On Cube', `the field does not name the cube (${JSON.stringify(label)})`)
    check(await until(async () => visible(pending), 20), 'the cube is not marked while the comment is written')
    const mark = await boxOf(pending)
    const box = await screenBox(cube)
    check(mark && overlaps(mark, box), `the mark is not on the cube: ${JSON.stringify({ mark, box })}`)
    if (missing) throw new Check(missing, 'missing')
  })

  await step('3-posted', ['H1', 'H5'], 'Type a sentence and send it, then close the panel', async () => {
    const before = new Set((await threads()).map((t) => t.id))
    if (!(await visible(composer))) {
      await pressObject(cube, 'Cube')
      await panelNew()
    }
    await send('Bevel these edges a little more.')
    check(await until(async () => (await threads()).some((t) => !before.has(t.id))), 'the comment was not posted')
    posted = (await threads()).find((t) => !before.has(t.id))
    await showPanel(false)
    check(JSON.stringify(posted.anchor.ids) === JSON.stringify([cubeTyped]), `the thread is not on the cube: ${JSON.stringify(posted.anchor)}`)
    check(await until(async () => pinOnCorner(posted.id, cube), 30), "no pin at the cube's top-right corner")
    check(!(await visible(pending)), 'the place is still marked as pending after sending')
  })

  await step('4-mark-press', ['H6'], 'Press the pin', async () => {
    check(posted, 'no thread to press')
    await showPanel(false)
    check(await visible(marker(posted.id)), 'there is no pin to press', 'missing')
    await marker(posted.id).click()
    const beside = popover(posted.id)
    if (!(await until(async () => visible(beside), 20))) {
      const opened = await visible(panel)
      await snap('thread', true)
      throw new Check(opened ? 'the pin opens the panel, not the thread beside it' : 'pressing the pin shows nothing')
    }
    await snap('thread', true)
    const shown = await boxOf(beside)
    const box = await screenBox(cube)
    check(!overlaps(shown, box), `the thread covers the cube it is about: ${JSON.stringify({ thread: shown, cube: box })}`)
    check((await beside.textContent()).includes('Bevel these edges a little more.'), 'the thread beside the pin has not its comment')
    // With the panel open, the thread pressed is the one selected there too.
    await page.keyboard.press('Escape')
    await until(async () => !(await visible(beside)), 20)
    await showPanel(true)
    await marker(posted.id).click()
    check(await until(async () => visible(beside), 20), 'with the panel open, pressing the pin shows no thread beside it')
    check(await until(async () => (await panelRow(posted.id).getAttribute('data-selected')) !== null, 20), 'with the panel open, the thread pressed is not selected there')
    await snap('with-panel')
    await page.keyboard.press('Escape')
    await until(async () => !(await visible(beside)), 20)
    await showPanel(false)
  })

  await step('5-panel-to-place', ['H7', 'H5'], 'Turn the view away from the cube and deselect, then select the thread in the panel with the mouse', async () => {
    check(posted, 'no thread to select')
    await showPanel(false)
    await pressEmpty()
    // Shift and the middle button pan the view until the cube's pin is out of it.
    const area = await viewport.boundingBox()
    const from = { x: area.x + area.width * 0.3, y: area.y + area.height * 0.5 }
    for (let i = 0; i < 4 && (await visible(marker(posted.id))); i += 1) {
      await page.mouse.move(from.x, from.y)
      await page.keyboard.down('Shift')
      await page.mouse.down({ button: 'middle' })
      for (let k = 1; k <= 12; k += 1) await page.mouse.move(from.x + 40 * k, from.y + 6 * k)
      await page.mouse.up({ button: 'middle' })
      await page.keyboard.up('Shift')
      await page.waitForTimeout(250)
    }
    await page.waitForTimeout(400)
    await snap('away')
    await showPanel(true)
    const row = panelRow(posted.id)
    check(await visible(row), 'the thread is not listed in the panel')
    await row.click()
    check(await until(async () => (await selectedNames()).join() === 'Cube', 40), 'selecting the thread does not select the cube')
    check(
      await until(async () => {
        const pin = await pinAt(posted.id)
        const area = await viewport.boundingBox()
        return pin && pin.x > area.x && pin.x < area.x + area.width && pin.y > area.y && pin.y < area.y + area.height
      }, 60),
      'the pin is not in view after selecting the thread',
    )
    await snap('back', true)
    check((await marker(posted.id).first().getAttribute('data-selected')) !== null, 'the pin is not drawn stronger')
  })

  await step('6-edit-follows', ['H8'], 'Move the cube (G and the mouse), then delete it, then undo', async () => {
    check(posted, 'no thread to follow')
    await showPanel(false)
    await pressObject(cube, 'Cube')
    const before = await screenBox(cube)
    const from = await centre(cube)
    await page.mouse.move(from.x, from.y)
    await focusEditor()
    await page.keyboard.press('KeyG')
    await page.waitForTimeout(150)
    for (let i = 1; i <= 10; i += 1) await page.mouse.move(from.x + 14 * i, from.y + 3 * i)
    await page.mouse.click(from.x + 140, from.y + 30)
    check(await until(async () => (await screenBox(cube)).x > before.x + 40, 30), 'the cube was not moved')
    check(await until(async () => pinOnCorner(posted.id, cube), 30), 'the pin does not follow the cube when it is moved')
    await snap('moved')
    // Deleted: the thread stays, marked as having lost its place.
    await focusEditor()
    await page.keyboard.press('Delete')
    await page.waitForTimeout(300)
    const confirm = kit.getByTestId('scene-delete-menu')
    if (await visible(confirm)) await page.keyboard.press('Enter')
    check(await until(async () => (await threadOf(posted.id))?.orphaned === true), `with the cube deleted the thread is not orphaned: ${JSON.stringify(await threadOf(posted.id))}`)
    check(!(await visible(marker(posted.id))), 'a pin is still drawn for a deleted cube')
    await showPanel(true)
    check(await until(async () => visible(kit.locator(`[data-testid="scene-comments-panel-thread"][data-thread="${posted.id}"][data-orphaned]`)), 30), 'the panel does not show the thread as having lost its place')
    await snap('gone', true)
    await showPanel(false)
    await focusEditor()
    await page.keyboard.press(`${mod}+z`)
    check(await until(async () => (await threadOf(posted.id))?.orphaned !== true), 'undo does not put the thread back on the cube')
    check(await until(async () => pinOnCorner(posted.id, cube), 30), 'undo does not bring the pin back')
  })

  // Saved now, for the next people to open.
  await save()
  const kept = (await threads()).map(({ id, anchor, resolved, orphaned }) => ({ id, anchor, resolved, orphaned: orphaned === true }))

  await step('7-commenter', ['H9', 'H3', 'H2'], 'Reopen as a person who may only comment; press the cube, start a comment from its menu, send it', async () => {
    await openScene('commenter')
    // The view is the one the editor left (the host keeps it), close on the cube: the wheel steps
    // back until the cube takes less than half the view.
    const area = await viewport.boundingBox()
    await page.mouse.move(area.x + area.width / 2, area.y + area.height / 2)
    for (let i = 0; i < 12 && ((await screenBox(cube))?.width ?? 0) > area.width * 0.45; i += 1) {
      await page.mouse.wheel(0, 240)
      await page.waitForTimeout(150)
    }
    await page.waitForTimeout(400)
    const at = await pressObject(cube, 'Cube')
    const row = await contextRow(at.x, at.y)
    await snap('menu')
    let missing = null
    if (row) await row.click()
    else {
      missing = "the cube's menu has no New comment row for a person who may only comment (the panel's New was used to go on)"
      await closeMenu()
      await panelNew()
    }
    check(await until(async () => visible(composer), 30), 'no comment field opened')
    check(await until(async () => visible(pending), 20), 'the cube is not marked while the comment is written')
    const before = (await threads()).length
    await send('A commenter asks for a darker cube.')
    check(await until(async () => (await threads()).length === before + 1), 'the comment was not posted')
    const mine = (await threads()).find((t) => t.comments[0]?.body === 'A commenter asks for a darker cube.')
    commenters = mine ?? null
    await showPanel(false)
    check(mine && JSON.stringify(mine.anchor.ids) === JSON.stringify([cubeTyped]), `the thread is not on the cube: ${JSON.stringify(mine?.anchor)}`)
    check(await until(async () => hasPin(mine.id), 30), "the commenter's thread has no pin")
    await snap('posted', true)
    // With nothing selected, New comment asks a commenter for a place too, and Escape cancels it.
    await pressEmpty()
    await panelNew()
    check(await until(async () => visible(placeMode), 20), 'New comment with nothing selected does not ask a commenter for a place')
    await page.keyboard.press('Escape')
    check(await until(async () => !(await visible(placeMode)) && !(await visible(composer)), 20), "Escape does not cancel a commenter's place")
    await showPanel(false)
    if (missing) throw new Check(missing, 'missing')
  })

  await step('8-reopen', ['H5', 'H8'], 'Reopen the saved scene as its editor', async () => {
    await openScene(null)
    const keptIds = new Set(kept.map((t) => t.id))
    const back = (await threads()).filter((t) => keptIds.has(t.id)).map(({ id, anchor, resolved, orphaned }) => ({ id, anchor, resolved, orphaned: orphaned === true }))
    check(JSON.stringify(back) === JSON.stringify(kept), `the threads differ after reopening: ${JSON.stringify(back)} != ${JSON.stringify(kept)}`)
    if (posted) check(await until(async () => pinOnCorner(posted.id, cube), 30), "the pin is not at the cube's corner after reopening")
    if (commenters) {
      const theirs = (await threads()).find((t) => t.id === commenters.id)
      check(theirs?.comments[0]?.body === 'A commenter asks for a darker cube.', "the commenter's thread is lost after reopening")
    }
  })

  await step('9-entries', ['H3', 'H1'], 'Start New Comment from the panel, the shortcut, the menus on the cube and on empty space, and in edit mode', async () => {
    const entries = []
    const opened = async () => until(async () => visible(composer), 20)
    const selectCube = async () => {
      await showPanel(false)
      return pressObject(cube, 'Cube')
    }
    // The panel's New.
    await selectCube()
    await panelNew()
    entries.push(['the panel New', (await opened()) ? null : 'the panel has no New'])
    await cancelField()
    // The shortcut.
    await selectCube()
    await focusEditor()
    await page.keyboard.press(NEW_COMMENT_KEY)
    entries.push(['the shortcut', (await opened()) ? null : `${NEW_COMMENT_KEY} does not start a comment`])
    await cancelField()
    // The menu on the cube.
    const at = await selectCube()
    let row = await contextRow(at.x, at.y)
    await snap('menu', true)
    if (row) await row.click()
    entries.push(["the cube's menu", row && (await opened()) ? null : "the cube's menu has no New comment"])
    await closeMenu()
    await cancelField()
    // The menu on empty space: the whole scene, named so in the field.
    await showPanel(false)
    await pressEmpty()
    const blank = await emptySpot()
    row = await contextRow(blank.x, blank.y)
    await snap('menu-empty')
    if (row) await row.click()
    let blankNote = row ? null : 'the menu on empty space has no New comment'
    if (row) {
      if (!(await opened())) blankNote = 'the menu on empty space does not start a comment'
      else if (!(await until(async () => (await fieldLabel()) === 'The whole scene', 20))) blankNote = `the field does not say the comment is on the whole scene (${JSON.stringify(await fieldLabel())})`
    }
    entries.push(['the menu on empty space', blankNote])
    await closeMenu()
    await cancelField()
    // Edit mode: the thread is on the object being edited.
    await selectCube()
    await focusEditor()
    await page.keyboard.press('Tab')
    let editNote = null
    if (!(await until(async () => (await state()).mode === 'edit', 30))) editNote = 'Tab does not enter edit mode'
    else {
      await focusEditor()
      await page.keyboard.press(NEW_COMMENT_KEY)
      if (!(await opened())) editNote = 'New comment in edit mode does not start a comment'
      else if (!(await until(async () => (await fieldLabel()) === 'On Cube', 20))) editNote = `in edit mode the field does not name the cube (${JSON.stringify(await fieldLabel())})`
      await snap('edit-mode')
      await cancelField()
      await focusEditor()
      await page.keyboard.press('Tab')
      await until(async () => (await state()).mode === 'object', 30)
    }
    entries.push(['edit mode', editNote])
    // The selection's button: the scene has no running text to put a button beside.
    skip("the selection's button", 'a scene has no text selection to put a button beside')
    await showPanel(false)
    for (const [name, why] of entries) console.log(`  ${why ? 'FAIL' : 'PASS'} ${which} 9-entries ${name}${why ? ` - ${why}` : ''}`)
    const failed = entries.filter(([, why]) => why)
    check(!failed.length, failed.map(([, why]) => why).join('; '))
  })

  await step('10-at-once', ['H5'], 'With nothing selected, New Comment and a press on the cube while the engine still has the size the view had before the panel opened', async () => {
    const ask = async () => {
      await showPanel(false)
      await pressEmpty()
      await settledCentre(cube)
      await focusEditor()
      await page.keyboard.press(NEW_COMMENT_KEY)
      check(await until(async () => visible(placeMode), 20), 'New Comment does not ask for a place')
    }
    const sizes = () => scene(() => {
      const canvas = document.querySelector('[data-testid="scene-viewport"] canvas').getBoundingClientRect()
      return { left: canvas.x, view: canvas.width, engine: window.kitScene.engine().info.width }
    })
    // Where the cube is beside the open panel, and a point near its right edge.
    await ask()
    await settledCentre(cube)
    const box = await screenBox(cube)
    const spot = { x: box.x + 0.8 * box.width, y: box.y + box.height / 2 }
    const after = await sizes()
    await cancelField()
    // Again, with an engine that is slow to take the view's new size: it, and all that is asked of
    // the engine after it, waits until it is let go.
    await scene(() => {
      const send = Worker.prototype.postMessage
      const held = []
      window.slowResize = {
        waiting: false,
        letGo() {
          Worker.prototype.postMessage = send
          for (const [worker, message] of held.splice(0)) send.apply(worker, message)
        },
      }
      Worker.prototype.postMessage = function (...message) {
        const request = message[0]?.request
        // Only the narrower view's: showing and closing the panel sizes the view too.
        if (window.slowResize.armed && request?.method === 'execute' && request.command === 'view.resize') window.slowResize.waiting = true
        if (!window.slowResize.waiting) return send.apply(this, message)
        held.push([this, message])
        return undefined
      }
    })
    try {
      await showPanel(false)
      await pressEmpty()
      await settledCentre(cube)
      await scene(() => { window.slowResize.armed = true })
      await focusEditor()
      await page.keyboard.press(NEW_COMMENT_KEY)
      check(await until(async () => (await visible(placeMode)) && (await scene(() => window.slowResize.waiting)), 30), 'the panel does not narrow the view as New Comment asks for a place: this step tests nothing')
      const before = await sizes()
      const numbers = JSON.stringify({ spot, box, before, after })
      check(near(before.view, after.view, 1) && ((spot.x - after.left) / after.view) * before.engine > ((box.x + box.width - after.left) / after.view) * after.engine + 4, `the press is on the cube in the engine's old size too: this step tests nothing (${numbers})`)
      // The pointer over a thread of the panel on its way draws the pins again.
      const row = kit.getByTestId('scene-comments-panel-thread').first()
      if (await visible(row)) await row.hover()
      await page.mouse.click(spot.x, spot.y)
      await page.waitForTimeout(200)
      await scene(() => window.slowResize.letGo())
      check(await until(async () => (await fieldLabel()) === 'On Cube', 30), `the comment is not on the cube pressed (${JSON.stringify(await fieldLabel())}, ${numbers})`)
      check(!(await visible(placeMode)), 'the place is still asked for after the press')
    } finally {
      await scene(() => window.slowResize.letGo())
    }
    await cancelField()
  })

  let pointed = null
  await step('10-nothing', ['H2', 'H4', 'H5', 'H7'], 'With nothing selected, New Comment, Escape; again, then press the cube and send; again, Send held until a press on empty space chooses the whole scene; resolve', async () => {
    await showPanel(false)
    await pressEmpty()
    const before = (await threads()).length
    await panelNew()
    const armed = await until(async () => visible(placeMode), 20)
    await snap('place')
    if (!armed) {
      if (await visible(composer)) {
        await send('Nothing was selected.')
        await until(async () => (await threads()).length > before, 20)
        const made = (await threads()).at(-1)
        throw new Check(`New Comment with nothing selected does not ask for a place: the thread went to ${JSON.stringify(made?.anchor ?? null)}`)
      }
      throw new Check('New Comment with nothing selected does nothing')
    }
    await page.keyboard.press('Escape')
    check(await until(async () => !(await visible(placeMode)), 20), 'Escape does not cancel pressing a place')
    check(!(await visible(composer)), 'Escape leaves the comment field open')
    check((await threads()).length === before, 'Escape left a thread')
    // Again, and a press on the cube's surface places it there.
    await showPanel(false)
    await focusEditor()
    await page.keyboard.press(NEW_COMMENT_KEY)
    check(await until(async () => visible(placeMode), 20), 'New Comment does not ask for a place again')
    const spot = await settledCentre(cube)
    await page.mouse.click(spot.x, spot.y)
    check(await until(async () => (await fieldLabel()) === 'On Cube', 30), `pressing the cube does not put the comment on it (${JSON.stringify(await fieldLabel())})`)
    check(!(await visible(placeMode)), 'the place is still asked for after the press')
    check(await until(async () => visible(pending), 20), 'the cube is not marked while the comment is written')
    await snap('pending')
    await send('Raise the cube onto the plinth.')
    check(await until(async () => (await threads()).length === before + 1), 'the comment was not posted')
    pointed = (await threads()).at(-1)
    check(JSON.stringify(pointed.anchor.ids) === JSON.stringify([cubeTyped]), `the thread is not on the cube pressed: ${JSON.stringify(pointed.anchor)}`)
    await showPanel(false)
    await snap('posted', true)
    // Without a place the field says so and cannot be sent (plan 5.2 D5, D9); a press on empty
    // space chooses the whole scene. That thread is named so in the panel, and selecting it there
    // shows the whole scene.
    await pressEmpty()
    await panelNew()
    check(await until(async () => visible(placeMode), 20), 'New Comment does not ask for a place the third time')
    check(await until(async () => (await fieldLabel()) === 'Click to place the comment', 20), `the field does not ask for a place (${JSON.stringify(await fieldLabel())})`)
    await send('Warmer light overall.')
    const sendButton = newThread.locator('[data-testid$="-composer-send"]')
    check(await sendButton.isDisabled().catch(() => false), 'Send is enabled before a place is chosen')
    check(!(await until(async () => (await threads()).length > before + 1, 10)), 'the field was sent without a place')
    await snap('held')
    const blank = await emptySpot()
    await page.mouse.click(blank.x, blank.y)
    check(await until(async () => (await fieldLabel()) === 'The whole scene', 30), `pressing empty space does not put the comment on the whole scene (${JSON.stringify(await fieldLabel())})`)
    if (!(await composer.inputValue()).trim()) await composer.fill('Warmer light overall.')
    check(await until(async () => sendButton.isEnabled(), 20), 'Send stays disabled after the place is chosen')
    await sendButton.click()
    check(await until(async () => (await threads()).length === before + 2), 'the comment on the whole scene was not posted')
    const whole = (await threads()).at(-1)
    check(whole.anchor.page === 'scene' && !whole.anchor.ids?.length, `the thread placed on empty space is not on the whole scene: ${JSON.stringify(whole.anchor)}`)
    check(!(await visible(placeMode)), 'the place is still asked for after sending')
    const label = panelRow(whole.id).locator('.kui-comment-anchor-label')
    check(await until(async () => (await visible(label)) && (await label.textContent()).trim() === 'The whole scene', 20), 'the panel does not name the thread on the whole scene')
    await panelRow(posted?.id ?? pointed.id).click()
    await panelRow(whole.id).click()
    check(await until(async () => visible(sceneMark), 20), 'selecting the thread on the whole scene shows nothing in the viewport')
    await snap('whole-scene')
    // Resolved: no pin, unless it is the thread selected in the panel.
    await panelRow(pointed.id).click()
    await panelRow(pointed.id).getByTestId('scene-comments-panel-thread-resolve').click()
    check(await until(async () => (await threadOf(pointed.id))?.resolved === true), 'the thread was not resolved')
    await panelRow(whole.id).click()
    check(await until(async () => !(await visible(marker(pointed.id))), 20), 'a resolved thread keeps its pin')
    await panelRow(pointed.id).click()
    check(await until(async () => visible(marker(pointed.id)), 20), 'a resolved thread selected in the panel shows no pin')
    await snap('resolved-selected')
  })

  await step('11-keyboard', ['H10'], 'After sending, and after Escape in the field, the next key goes to the scene', async () => {
    await showPanel(false)
    await pressObject(cube, 'Cube')
    await focusEditor()
    await page.keyboard.press(NEW_COMMENT_KEY)
    check(await until(async () => visible(composer), 20), 'no comment field opened')
    await send('Check the keyboard.')
    await page.waitForTimeout(400)
    const where = () =>
      scene(() => {
        const now = document.activeElement
        if (!now || now === document.body) return 'none'
        return now.closest('[data-testid="scene-comments-panel"]') ? 'panel' : (now.getAttribute('data-testid') ?? now.className ?? now.tagName)
      })
    // A (Select All) reaches the scene: every object is selected.
    await page.keyboard.press('KeyA')
    if (!(await until(async () => (await state()).selected.length === 3, 15))) throw new Check(`after sending, A does not reach the scene (the keyboard is in ${await where()})`)
    await pressObject(cube, 'Cube')
    await focusEditor()
    await page.keyboard.press(NEW_COMMENT_KEY)
    check(await until(async () => visible(composer), 20), 'no comment field opened the second time')
    await page.keyboard.press('Escape')
    await page.waitForTimeout(300)
    check(!(await visible(composer)), 'Escape does not close the comment field')
    await page.keyboard.press('KeyA')
    if (!(await until(async () => (await state()).selected.length === 3, 15))) throw new Check(`after Escape, A does not reach the scene (the keyboard is in ${await where()})`)
  })

  await step('12-viewer', ['H9', 'H5', 'H6'], 'Reopen as a person who may only view: see the pins, open a thread, no New', async () => {
    await save()
    await openScene('viewer')
    const first = (await threads()).find((t) => !t.orphaned && !t.resolved && t.anchor.ids?.includes(cubeTyped))
    check(first, 'no thread to open')
    check(await until(async () => visible(marker(first.id)), 30), 'a viewer sees no pins')
    await marker(first.id).click()
    check(await until(async () => (await visible(popover(first.id))) || (await visible(panel)), 20), 'pressing a pin shows no thread')
    await snap('thread', true)
    check(await visible(popover(first.id)), 'the pin opens the panel, not the thread beside it')
    await page.keyboard.press('Escape')
    await showPanel(true)
    check(!(await visible(kit.getByTestId('scene-comments-panel-new'))) && !(await visible(kit.getByTestId('scene-comments-panel-empty-new'))), 'a viewer has New in the panel')
    await showPanel(false)
    const at = await centre(cube)
    const row = await contextRow(at.x, at.y)
    check(!row, "a viewer's menu has New comment")
    await closeMenu()
    await focusEditor()
    await page.keyboard.press(NEW_COMMENT_KEY)
    await page.waitForTimeout(500)
    check(!(await visible(composer)) && !(await visible(placeMode)), 'the shortcut starts a comment for a viewer')
  })
} catch (error) {
  console.log(`FAIL ${which} setup - ${error?.stack ?? error}`)
  steps.push({ id: 'setup', rule: [], title: 'Open the sample scene', status: 'fail', note: String(error?.message ?? error).split('\n')[0] })
} finally {
  await browser.close()
  await server.close()
}
if (record) writeFileSync(join(record, 'result.json'), `${JSON.stringify({ kit: 'scene', browser: which, commit, steps, ...(errors.length ? { errors } : {}) }, null, 2)}\n`)
if (errors.length) console.log(`FAIL ${which} page errors - ${errors.join('; ')}`)
const failed = steps.filter((s) => s.status !== 'pass')
console.log(`${which}: comments by hand ${failed.length || errors.length ? `${failed.length} steps not passing` : 'passed'}`)
process.exit(!record && (failed.length || errors.length) ? 1 : 0)

// The editor's frame, menus and tool rail as the frame redesign asks (E-UI1..n), through the
// development host in Chinese, 1280 px wide: the top bar holds only the save state, Ask Agent and
// More (no Render button, no Undo, Redo or Export); every row of every frame menu has an icon and the
// rows of one menu (and of each submenu) differ, in object mode and in the mesh's edit mode; no
// English left in the Chinese menus; the tool rail's tools and operations each have their own icon
// and say their name and key; Classic keeps every menu tab at 1280 px and draws Undo once; an edit
// saves itself.
// node tests/frame-ui.mjs [chromium|webkit]
import { chromium, webkit } from 'playwright'
import { createServer } from 'vite'

const which = process.argv[2] ?? 'chromium'
const server = await createServer({ configFile: new URL('../vite.config.ts', import.meta.url).pathname, server: { port: 0, host: '127.0.0.1' }, logLevel: 'error' })
await server.listen()
const origin = `http://127.0.0.1:${server.httpServer.address().port}`
const browser = await (which === 'webkit' ? webkit : chromium).launch()
const context = await browser.newContext({ viewport: { width: 1280, height: 860 } })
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
/** The drawn icon of a button or menu row: its first svg's markup. */
const iconOf = (locator) => locator.evaluate((element) => element.querySelector('svg')?.innerHTML ?? '')
const closeMenus = async () => {
  await page.keyboard.press('Escape')
  await page.keyboard.press('Escape')
  await page.waitForTimeout(150)
}
const open = async (modes) => {
  await page.goto(`${origin}/dev.html?locale=zh-CN&modes=${modes}`)
  await kit.getByTestId('scene-viewport').waitFor({ timeout: 90000 })
  await page.waitForTimeout(1000)
}
/** A menu's rows as drawn: name, icon, whether it opens a submenu, and its Kit UI id. */
const rowsOf = (menu) =>
  menu.evaluate((element) =>
    [...element.querySelectorAll(':scope > [role^="menuitem"], :scope > * > [role^="menuitem"]')]
      .filter((row) => row.offsetParent !== null)
      .map((row) => ({
        name: (row.innerText || '').split('\n')[0].trim(),
        icon: row.querySelector('svg')?.innerHTML ?? '',
        submenu: row.getAttribute('aria-haspopup') === 'menu',
        id: row.getAttribute('data-kit-ui-id'),
        checked: row.getAttribute('aria-checked') === 'true',
      })),
  )
/** English words left in a Chinese row (format and product names, keys and units are allowed). */
const english = (name) => /[A-Za-z]{2,}/.test(name.replace(/\(.*?\)|（.*?）|glTF|Wavefront|STL|FBX|USD|PNG|Cmd|Ctrl|Shift|Alt|Tab|Home|F\d+|\bUV\b|\bF\b|Agent/g, ''))

/** Opens every frame menu and its submenus; answers the rows without an icon, icons shared within one menu, and English names. */
async function checkMenus(label) {
  const bare = []
  const shared = []
  const words = []
  const menus = await kit.locator('.kui-menu-bar [data-testid^="scene-menu-"]').evaluateAll((items) => items.map((item) => item.dataset.testid.replace('scene-menu-', '')))
  for (const name of menus) {
    // File's Export ▸ is the SDK's shared row set (each format by its kind), not the scene's.
    await kit.getByTestId(`scene-menu-${name}`).click()
    const menu = kit.locator('[role="menu"]').last()
    await menu.locator('[role^="menuitem"]').first().waitFor()
    const lists = [[name, await rowsOf(menu)]]
    for (const row of lists[0][1].filter((item) => item.submenu && item.id !== 'menu:File/Export')) {
      await kit.locator(`[data-kit-ui-id="${row.id}"]`).first().hover({ force: true })
      await page.waitForTimeout(250)
      const count = await kit.locator('[role="menu"]').count()
      if (count > 1) lists.push([row.id.replace('menu:', ''), await rowsOf(kit.locator('[role="menu"]').nth(count - 1))])
    }
    for (const [path, rows] of lists) {
      const seen = new Map()
      for (const row of rows) {
        if (!row.icon) bare.push(`${path}: ${row.name}`)
        else if (!row.checked && seen.has(row.icon)) shared.push(`${path}: ${seen.get(row.icon)} = ${row.name}`)
        if (row.icon && !row.checked) seen.set(row.icon, row.name)
        if (english(row.name)) words.push(`${path}: ${row.name}`)
      }
    }
    await closeMenus()
  }
  step(`${label}: every menu row has an icon`, bare.length === 0, bare.join(', '))
  step(`${label}: the rows of a menu have different icons`, shared.length === 0, shared.join(', '))
  step(`${label}: no English in the Chinese menus`, words.length === 0, words.join(', '))
  return menus
}

/** The rail's buttons: each icon its own, and each says its name and its key. */
async function checkRail(label, least) {
  const buttons = await kit.locator('[data-testid="scene-rail"] button').evaluateAll((items) =>
    items.filter((item) => item.offsetParent !== null).map((item) => ({ id: item.dataset.testid, label: item.getAttribute('aria-label') ?? '', icon: item.querySelector('svg')?.innerHTML ?? '' })),
  )
  const byIcon = new Map()
  for (const button of buttons) byIcon.set(button.icon, [...(byIcon.get(button.icon) ?? []), button.id])
  const shared = [...byIcon.values()].filter((ids) => ids.length > 1)
  step(`${label}: every rail button has its own icon`, buttons.length >= least && shared.length === 0, `${buttons.length} buttons; shared: ${JSON.stringify(shared)}`)
  const unnamed = buttons.filter((button) => !/\S \(.+\)$/.test(button.label))
  step(`${label}: every rail button says its name and key`, unnamed.length === 0, JSON.stringify(unnamed.map((button) => button.label || button.id)))
}

try {
  await open('menus,classic')

  // The top bar's right side: the save state, Ask Agent and More; nothing of the scene's own.
  const top = kit.locator('.kui-frame-top')
  step('the top bar says Saved', (await kit.getByTestId('scene-save-state').getAttribute('data-state')) === 'saved')
  step('the top bar has Ask Agent and More', (await kit.getByTestId('scene-ask-agent').count()) === 1 && (await kit.getByTestId('scene-more').count()) === 1)
  step('Ask Agent keeps the shared wording', (await kit.getByTestId('scene-ask-agent').innerText()).trim() === '询问 Agent')
  const stray = await top.locator('.kui-ribbon-end button').evaluateAll((items) => items.map((item) => item.dataset.testid).filter((id) => !['scene-ask-agent', 'scene-more', 'scene-comments', 'scene-save'].includes(id)))
  step('no Render, Undo, Redo or Export in the top bar', stray.length === 0, stray.join(', '))
  step('Render Image is in the Render menu', await (async () => {
    await kit.getByTestId('scene-menu-Render').click()
    const shown = await kit.getByTestId('scene-cmd-render.image').isVisible()
    await closeMenus()
    return shown
  })())

  // Object mode: the menus and the rail.
  await run([{ command: 'select.objects', params: { objects: ['Cube'] } }])
  await page.waitForTimeout(400)
  await checkMenus('object mode')
  await checkRail('object mode', 4)

  // The mesh's edit mode: the Mesh menu and the edit tools and operations on the rail.
  await run([{ command: 'mode.set', params: { mode: 'edit' } }])
  await until(async () => (await kit.getByTestId('scene-mode').getAttribute('data-mode')) === 'edit')
  const menus = await checkMenus('edit mode')
  step('edit mode shows the Mesh menu', menus.includes('Mesh'), menus.join(', '))
  await checkRail('edit mode', 9)
  await run([{ command: 'mode.set', params: { mode: 'object' } }])

  // An edit saves itself; the top bar says Saved again and offers no Save button.
  const version = () => page.evaluate(() => window.devHost.files.get('Sample.kscene')?.version ?? 0)
  const before = await version()
  await run([{ command: 'object.addCube', params: {} }])
  step('an edit saves without Save', await until(async () => (await version()) > before, 100), `version ${before} → ${await version()}`)
  step('and the top bar says Saved', await until(async () => (await kit.getByTestId('scene-save-state').getAttribute('data-state')) === 'saved', 60))
  step('no Save button left', (await kit.getByTestId('scene-save').count()) === 0)

  // Classic keeps every menu tab's ribbon at 1280 px, and draws Undo once (the history group).
  await open('classic,menus')
  const tabs = await kit.locator('[data-testid^="ribbon-tab-"]').evaluateAll((items) => items.map((item) => item.dataset.testid.replace('ribbon-tab-', '')))
  const stepped = []
  for (const tab of tabs) {
    await kit.getByTestId(`ribbon-tab-${tab}`).click()
    await page.waitForTimeout(400)
    if ((await kit.locator('.kui-app').first().getAttribute('data-mode')) !== 'classic') {
      stepped.push(tab)
      break
    }
    if (tab === 'Edit') step('Edit\'s ribbon draws Undo once', (await kit.locator('[data-kit-ui-id="command:edit.undo"], [data-kit-ui-id="action:undo"]').count()) === 1)
  }
  step('Classic keeps every menu tab\'s ribbon at 1280 px', tabs.length >= 6 && stepped.length === 0, `${tabs.join(', ')}; stepped down on: ${stepped.join(', ')}`)
  step('no page errors', errors.length === 0, errors.join(' | '))
} catch (error) {
  failures += 1
  console.log(`FAIL ${which} ${error instanceof Error ? error.message.split('\n')[0] : String(error)}`)
} finally {
  await browser.close()
  await server.close()
}
process.exit(failures ? 1 : 0)

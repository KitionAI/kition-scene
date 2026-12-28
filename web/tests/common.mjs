// KitCommon 1.0's shared editor test on the scene's sample, through the development host:
// node tests/common.mjs [chromium|webkit]. kition-base's `checkCommonEditor`
// (`@kition/base/dev-host/common-smoke`) checks what the editor frame draws for every kit: the status
// bar, File ▸ Export and Mod+Shift+E opening the export dialog with the manifest's formats and
// Cancel before Export, the File menu's rows in their order (Import…, Export ▸, Properties…) and
// the command palette. A 3D viewport has no percentage zoom (kit.json's commonExempt, CM-S2), and
// the scene has no text to find and no comments. It runs once the scene is open and its commands
// are in: the frame draws File ▸ Export and binds its key only then. Prints PASS or FAIL per
// step. Run it with no HTTP proxy set: the dev server is on loopback.
import { readFileSync } from 'node:fs'
import { chromium, webkit } from 'playwright'
import { createServer } from 'vite'
import { checkCommonEditor } from '@kition/base/dev-host/common-smoke'

const manifest = JSON.parse(readFileSync(new URL('../../kit.json', import.meta.url), 'utf8'))
const which = process.argv[2] === 'webkit' ? 'webkit' : 'chromium'
const server = await createServer({ configFile: new URL('../vite.config.ts', import.meta.url).pathname, server: { port: 0, host: '127.0.0.1' }, logLevel: 'error' })
await server.listen()
const origin = `http://127.0.0.1:${server.httpServer.address().port}`
const browser = await (which === 'webkit' ? webkit : chromium).launch()
let failures = 0
try {
  const page = await (await browser.newContext({ viewport: { width: 1280, height: 900 } })).newPage()
  const errors = []
  page.on('pageerror', (error) => errors.push(error.message))
  await page.goto(`${origin}/dev.html?modes=menus&locale=en-US`)
  const kit = await (await page.waitForSelector('#kit')).contentFrame()
  // The scene is open, and its commands are in: the viewport is drawn and File ▸ Export ▸ exists.
  await kit.getByTestId('scene-viewport').waitFor({ state: 'visible', timeout: 60000 })
  await kit.locator('.kui-frame-top [data-kit-ui-id="menu:File"]').first().click()
  await kit.locator('.kui-popover [data-kit-ui-id="menu:File/Export"]').first().waitFor({ state: 'visible', timeout: 30000 })
  await kit.locator('.kui-app').first().press('Escape')
  const results = await checkCommonEditor(kit, { exports: manifest.exports.length })
  const percentageZoom = await kit.locator('.kui-status-bar .kui-zoom').count()
  results.push({ step: 'camera-zoom', ok: percentageZoom === 0, detail: 'the 3D viewport has no percentage zoom in the status bar' })
  for (const result of results) {
    if (!result.ok) failures += 1
    console.log(`${result.ok ? 'PASS' : 'FAIL'} ${manifest.id} ${result.step} - ${result.detail}`)
  }
  // The File menu has the shared rows the scene has, and only those.
  await kit.locator('.kui-frame-top [data-kit-ui-id="menu:File"]').first().click()
  const rows = await kit.locator('.kui-popover [role="menuitem"]').evaluateAll((items) => items.map((row) => (row.getAttribute('aria-label') ?? row.querySelector('.kui-menu-label')?.textContent ?? row.textContent ?? '').replace(/(Cmd|Ctrl|⌘|⇧|⌥).*$/, '').trim()))
  // Export is the redesigned frame's submenu of the formats (File ▸ Export ▸), not an Export… row.
  const exportSubmenu = await kit.locator('.kui-popover [data-kit-ui-id="menu:File/Export"]').count()
  const fileRows = JSON.stringify(rows) === JSON.stringify(['Import…', 'Export', 'Properties…']) && exportSubmenu === 1
  if (!fileRows) failures += 1
  console.log(`${fileRows ? 'PASS' : 'FAIL'} ${manifest.id} file-rows - File has Import…, Export ▸, Properties… (${rows.join(', ')})`)
  await kit.locator('.kui-app').first().press('Escape')
  if (errors.length) failures += 1
  console.log(`${errors.length ? 'FAIL' : 'PASS'} no page errors${errors.length ? ` - ${errors.join(' | ')}` : ''}`)
} finally {
  await browser.close()
  await server.close()
}
console.log(`${which}: ${failures ? `${failures} failed` : 'all passed'}`)
process.exit(failures ? 1 : 0)

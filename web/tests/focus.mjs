// The editor's display modes, past the mode smoke (tests/modes.mjs): node tests/focus.mjs [chromium|webkit]
// Classic opens on Add, and its ribbon offers Cube, UV Sphere, Cylinder, Plane, Light and Camera. The
// timeline and the Graph, NLA, and Node editors are the kit's own bars below the viewport and show
// when they are turned on.
import assert from 'node:assert/strict'
import { chromium, webkit } from 'playwright'
import { createServer } from 'vite'

const which = process.argv[2] ?? 'chromium'
const server = await createServer({ configFile: new URL('../vite.config.ts', import.meta.url).pathname, server: { port: 0, host: '127.0.0.1' }, logLevel: 'error' })
await server.listen()
const browser = await (which === 'webkit' ? webkit : chromium).launch()
const page = await browser.newPage({ viewport: { width: 1440, height: 900 } })
const errors = []
page.on('pageerror', (error) => errors.push(error.message))
const until = async (check, message) => {
  const end = Date.now() + 30000
  while (Date.now() < end) {
    if (await check().catch(() => false)) return
    await page.waitForTimeout(100)
  }
  assert.fail(message)
}
try {
  await page.goto(`http://127.0.0.1:${server.httpServer.address().port}/dev.html?modes=classic,menus&locale=en-US`)
  await page.waitForFunction(() => document.getElementById('status')?.textContent?.includes(' open in '), null, { timeout: 60000 })
  const kit = page.frameLocator('#kit')
  const app = kit.locator('.kui-app')
  // The frame draws its tabs once the engine's commands are listed.
  await until(async () => (await app.getAttribute('data-mode')) === 'classic', 'Classic shows')
  await until(async () => (await kit.locator('.kui-ribbon-tab[aria-selected="true"]').count()) === 1, 'a tab is chosen')
  assert.equal(await kit.locator('.kui-ribbon-tab[aria-selected="true"]').getAttribute('data-tab'), 'Add', 'Classic opens on Add')
  await kit.getByTestId('scene-cmd-object.addCylinder').waitFor({ state: 'visible' })
  await kit.getByTestId('scene-cmd-object.addPlane').waitFor({ state: 'visible' })
  for (const id of ['scene-cmd-object.addCube', 'scene-cmd-object.addUvSphere', 'scene-cmd-object.addLight', 'scene-cmd-object.addCamera']) {
    await until(async () => (await kit.getByTestId(id).count()) > 0, `Add's ribbon offers ${id}`)
  }

  await until(async () => (await kit.getByTestId('scene-timeline').count()) === 1, 'the timeline shows')
  for (const id of ['scene-graph-toggle', 'scene-nla-toggle', 'scene-nodes-toggle']) await kit.getByTestId(id).check()
  for (const id of ['scene-timeline', 'scene-graph', 'scene-nla', 'scene-nodes']) await until(async () => (await kit.getByTestId(id).count()) === 1, `${id} shows`)
  assert.ok((await kit.locator('.scene-stage canvas').count()) > 0, 'the viewport shows beside them')
  assert.deepEqual(errors, [], 'no page errors')
  console.log(`PASS scene display modes (${which})`)
} finally {
  await browser.close()
  await server.close()
}

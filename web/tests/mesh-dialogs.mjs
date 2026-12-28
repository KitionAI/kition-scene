// The frame menus ask for options on the edited mesh. Exercise both dialogs with two targets.
import assert from 'node:assert/strict'
import { chromium, webkit } from 'playwright'
import { createServer } from 'vite'

const which = process.argv[2] ?? 'chromium'
const server = await createServer({ root: new URL('..', import.meta.url).pathname, configFile: new URL('../vite.config.ts', import.meta.url).pathname, server: { host: '127.0.0.1', port: 0 }, logLevel: 'error' })
await server.listen()
const browser = await (which === 'webkit' ? webkit : chromium).launch()
const page = await browser.newPage({ viewport: { width: 1440, height: 920 } })
const errors = []
page.on('pageerror', (error) => errors.push(error.message))
try {
  await page.addInitScript(() => window.localStorage.setItem('kition.scene.gl', 'off'))
  await page.goto(`http://127.0.0.1:${server.httpServer.address().port}/dev.html?locale=${which === 'webkit' ? 'zh-CN' : 'en'}`)
  const kit = page.frameLocator('#kit')
  await kit.locator('[data-testid="scene-viewport"][data-ready="true"]').waitFor({ timeout: 60000 })
  const frame = page.frames().find((item) => item.url().includes('index.html'))
  const run = (command, params = {}) => frame.evaluate((step) => window.kitScene.run([step]), { command, params })
  const state = () => frame.evaluate(() => window.kitScene.state())
  const faces = async (id) => (await state()).objects.find((o) => o.id === id).mesh.faces
  const waitForFaces = (id, count) => frame.waitForFunction(({ id, count }) => window.kitScene.state().objects.find((o) => o.id === id)?.mesh?.faces === count, { id, count })
  const dialog = kit.getByRole('dialog')
  const confirm = dialog.getByTestId('command-dialog-run')
  const field = (label) => dialog.locator(`#param-${label}`)
  const canvas = kit.getByTestId('scene-viewport')
  async function open(command, id, via = 'frame') {
    if (via === 'header') {
      await kit.getByTestId('scene-header-menu-Mesh').click()
      await kit.getByTestId(`scene-header-mesh.${command}`).click()
    } else if (via === 'palette') {
      await canvas.focus()
      const mod = await page.evaluate(() => /Mac|iPhone|iPad/i.test(navigator.platform)) ? 'Meta' : 'Control'
      await page.keyboard.press(mod + '+Shift+p')
      await kit.getByTestId('scene-palette-field').fill('Bisect')
      await kit.locator(`[data-testid="scene-palette-item"][data-command="mesh.${command}"]`).click()
    } else if (via === 'search') {
      await canvas.focus()
      await canvas.hover()
      await page.keyboard.press('F3')
      const query = kit.getByTestId('scene-search-field')
      await query.fill(`mesh.${command}`)
      const row = kit.locator(`[data-testid="scene-search-item"][data-id="mesh.${command}"]`)
      await row.waitFor()
      if (which === 'webkit') await row.click()
      else await query.press('Enter')
      await query.waitFor({ state: 'hidden' })
    } else {
      await kit.getByTestId('scene-menu-Mesh').click()
      if (command === 'symmetrize') await kit.locator('[data-kit-ui-id="menu:Mesh/Mirror"]').hover()
      await kit.locator(`[data-kit-ui-id="command:mesh.${command}"]`).click()
    }
    await confirm.waitFor({ timeout: 5000 })
    assert.equal(await field('id').inputValue(), `object:${id}`, `${command} starts on the edited mesh`)
    assert.ok(await confirm.isEnabled())
  }
  const first = (await state()).objects.find((o) => o.name === 'Cube').id
  await run('select.objects', { objects: [first] })
  await run('mode.set', { mode: 'edit' })
  await open(which === 'chromium' ? 'bisect' : 'symmetrize', first)
  await page.keyboard.press('Escape')
  await dialog.waitFor({ state: 'hidden' })
  assert.equal(await faces(first), 6)

  // Choosing a search result must not apply a default cut or mirror before confirmation.
  await run('mesh.select', { faces: [5] })
  await frame.waitForFunction(() => window.kitScene.state().vertices.length === 4)
  const selection = (await state()).vertices
  const undo = async () => page.evaluate(async () => (await window.devHost.connection().ai.inspect({ origin: 'system' })).details.undo)
  const before = await undo()
  for (const command of ['bisect', 'symmetrize']) {
    await open(command, first, 'search')
    await page.keyboard.press('Escape')
    await dialog.waitFor({ state: 'hidden' })
    assert.equal(await faces(first), 6)
    assert.deepEqual((await state()).vertices, selection)
    assert.equal(await undo(), before)
  }

  // A normal editor cut selects its new vertices and stays adjustable. An explicit
  // elements context restores the old selection and hides Adjust Last Operation.
  for (const via of ['header', 'palette']) {
    await run('mesh.select', { vertices: [0, 1, 3] })
    await frame.waitForFunction(() => window.kitScene.state().vertices.length === 3)
    assert.deepEqual((await state()).vertices, [0, 1, 3])
    await open('bisect', first, via)
    await confirm.click()
    await waitForFaces(first, 10)
    const cut = await state()
    assert.equal(cut.vertices.length, 4, `${via} selects the cut`)
    assert.ok(cut.vertices.every((v) => v >= 8))
    assert.equal(cut.operation?.command, 'mesh.bisect')
    if (via === 'header') {
      // Changing one coordinate in the actual panel must preserve the other two.
      const panel = kit.getByTestId('scene-adjust-last')
      if (await panel.getAttribute('data-open') !== 'true') await kit.getByTestId('scene-adjust-last-title').click()
      if (which === 'webkit') {
        const labels = await panel.innerText()
        for (const label of ['切面上的点', '清除内侧', '清除外侧']) assert.ok(labels.includes(label), labels)
      }
      const coordinate = (key) => panel.getByTestId('scene-adjust-' + key).locator('input')
      assert.equal(Number(await coordinate('normal-z').inputValue()), 1)
      assert.equal(Number(await coordinate('point-x').inputValue()), -1)
      const x = coordinate('normal-x')
      await x.fill('0.25')
      await x.press('Enter')
      await frame.waitForFunction(() => window.kitScene.state().operation?.params.normal?.[0] === 0.25)
      assert.deepEqual((await state()).operation.params.normal, [0.25, 0, 1])
    }
    await run('operation.set', { params: { clearInner: true } })
    await waitForFaces(first, 5)
    await run('edit.undo')
    await waitForFaces(first, 6)
    // Undo clears the element selection when the topology changes.
    assert.deepEqual((await state()).vertices, [])
    assert.equal((await state()).editing, first)
    assert.equal(await undo(), before)
  }

  await run('mode.set', { mode: 'object' })
  await run('object.addCube', { name: 'Second' })
  await run('mode.set', { mode: 'edit' })
  await frame.waitForFunction((id) => {
    const { editing, mode } = window.kitScene.state()
    return mode === 'edit' && editing != null && editing !== id
  }, first)
  const second = (await state()).editing
  assert.ok(second != null && second !== first)
  // Explicitly naming another mesh still uses the named target.
  await open('bisect', second, 'search')
  await field('id').fill(`object:${first}`)
  await confirm.click()
  await waitForFaces(first, 10)
  assert.equal(await faces(second), 6)
  assert.equal((await state()).editing, second)
  await run('edit.undo')
  await waitForFaces(first, 6)

  await open('bisect', second)
  if (!(await field('clearInner').isVisible())) await dialog.locator('summary').click()
  await field('clearInner').check()
  await confirm.click()
  await waitForFaces(second, 5)
  await open('symmetrize', second)
  await field('axis').selectOption('z')
  await field('direction').selectOption('positive')
  await confirm.click()
  await waitForFaces(second, 10)
  if (which === 'webkit') {
    const panel = kit.getByTestId('scene-adjust-last')
    if (await panel.getAttribute('data-open') !== 'true') await kit.getByTestId('scene-adjust-last-title').click()
    const direction = panel.getByTestId('scene-adjust-direction')
    assert.equal(await direction.getAttribute('aria-label'), '方向')
    assert.equal(await direction.locator('option:checked').textContent(), '正向')
    assert.equal(await direction.locator('option[value="negative"]').textContent(), '负向')
  }
  await run('edit.undo')
  await waitForFaces(second, 5)
  await run('edit.redo')
  await waitForFaces(second, 10)
  await run('edit.undo')
  await waitForFaces(second, 5)
  await open('symmetrize', second, 'search')
  await field('axis').selectOption('z')
  await field('direction').selectOption('positive')
  await confirm.click()
  await waitForFaces(second, 10)
  assert.equal(await faces(first), 6)
  assert.deepEqual(errors, [])
  console.log(`PASS ${which}: frame, viewport, palette, F3, cut selection, cancel, switch mesh, bisect, symmetrize along Z, undo and redo`)
} finally {
  await browser.close()
  await server.close()
}

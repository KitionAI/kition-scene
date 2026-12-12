// A read-only document by hand: node tests/viewer.mjs [chromium|webkit] [segment…]
// The development host opens the sample as a viewer (`?role=viewer`: `permissions: { mode: 'view' }`).
// Nothing on the screen invites editing: no mode drop-down, no outliner eyes, no keying in the
// timeline, the frame range as text, no Add or transform hints, no add buttons in Actions and Keying
// Sets; the right button's menus hold only selecting, framing and rendering (a field's only Copy);
// the editing keys (Tab, X, Delete, I, Shift+D, G, Ctrl+Tab, Shift+S, `.`, F9, Cmd/Ctrl+X and V)
// change nothing and open no menu; the reads that change the scene (a transform's begin and
// confirm, Adjust Last Operation) are refused; and the viewing features (shading, the view's
// keys and buttons, playback, the frame) work, all without a write.
//
// Segments: read-only, chrome, menus, viewing (all when none is named).
import assert from 'node:assert/strict'
import { chromium, webkit } from 'playwright'
import { createServer } from 'vite'

const which = process.argv[2] ?? 'chromium'
const named = process.argv.slice(3)
const server = await createServer({ root: new URL('..', import.meta.url).pathname, configFile: new URL('../vite.config.ts', import.meta.url).pathname, server: { port: 0, host: '127.0.0.1' }, logLevel: 'error' })
await server.listen()
const gpuArgs = process.platform === 'darwin' ? ['--use-angle=metal', '--enable-gpu', '--ignore-gpu-blocklist'] : ['--enable-unsafe-swiftshader', '--ignore-gpu-blocklist']
const browser = await (which === 'webkit' ? webkit : chromium).launch(which === 'webkit' ? {} : { args: gpuArgs })
const errors = []
const until = async (page, check, message, timeout = 15000) => {
  const end = Date.now() + timeout
  while (Date.now() < end) {
    if (await check().catch(() => false)) return
    await page.waitForTimeout(50)
  }
  assert.fail(typeof message === 'function' ? await message() : message)
}

/** Opens the sample as a viewer: the page, the kit's frame and a few readers. */
async function start() {
  const context = await browser.newContext({ viewport: { width: 1440, height: 900 } })
  await context.addInitScript(() => window.localStorage.setItem('kition.scene.gl', 'on'))
  const page = await context.newPage()
  page.on('pageerror', (error) => errors.push(error.message))
  await page.goto(`http://127.0.0.1:${server.httpServer.address().port}/dev.html?role=viewer`)
  await page.waitForFunction(() => document.getElementById('status')?.textContent?.includes(' open in '), null, { timeout: 60000 })
  const kit = page.frameLocator('#kit')
  const frame = page.frames().find((item) => item.url().includes('index.html'))
  await kit.locator('[data-testid="scene-viewport"][data-ready="true"]').waitFor({ timeout: 60000 })
  const state = () => frame.evaluate(() => window.kitScene.state())
  const bytes = () => page.evaluate(() => Array.from(new Uint8Array(window.devHost.files.get('Sample.kscene').bytes)))
  const e = {
    page,
    kit,
    frame,
    state,
    bytes,
    run: (steps) => frame.evaluate((steps) => window.kitScene.run(steps), steps),
    until: (check, message, timeout) => until(page, check, message, timeout),
    box: await kit.getByTestId('scene-viewport').boundingBox(),
    mod: (await page.evaluate(() => /Mac|iPhone|iPad/i.test(navigator.platform))) ? 'Meta' : 'Control',
    saved: await bytes(),
    version: await page.evaluate(() => window.devHost.files.get('Sample.kscene').version),
    close: () => context.close(),
  }
  return e
}

/** Nothing was written: the file's bytes and version as opened, no change marked unsaved, no undo step. */
async function nothingWritten(e) {
  assert.deepEqual(await e.bytes(), e.saved, "the file's bytes are as opened")
  assert.equal(await e.page.evaluate(() => window.devHost.files.get('Sample.kscene').version), e.version, 'the file was not saved')
  assert.equal(await e.page.evaluate(() => window.devHost.changes.filter((change) => change.dirty).length), 0, 'no change is unsaved')
  assert.equal((await e.state()).objects.length, 3, 'the scene has its three objects')
}

/** The rows of the open menu `testId`, by their test ids. */
const rowsOf = (e, testId) => e.kit.getByTestId(testId).locator('[role="menuitem"]').evaluateAll((items) => items.map((item) => item.dataset.testid))

const segments = {
  // Read-only holds: the editing keys change nothing and open nothing, and the reads that change
  // the scene are refused.
  'read-only': async (e) => {
    await e.run([{ command: 'select.objects', params: { objects: ['Cube'] } }])
    await e.until(async () => (await e.state()).selected.length === 1, 'the viewer selects the cube')
    await e.kit.locator('.kui-app').focus()
    const menus = ['scene-mode-menu', 'scene-snap-menu', 'scene-pivot-menu', 'scene-orientation-menu', 'scene-add-menu', 'scene-parent-menu', 'scene-delete-menu', 'scene-keying-menu', 'scene-rename-dialog']
    for (const key of ['Delete', 'Backspace', 'KeyX', 'KeyI', 'Shift+KeyD', 'KeyG', 'Shift+KeyS', 'Period', 'Comma', 'Shift+KeyA', 'KeyK', 'F2', 'F9', `${e.mod}+KeyX`, `${e.mod}+KeyV`, 'Alt+KeyG', 'Shift+KeyH', 'Control+Tab', 'Tab']) {
      await e.kit.locator('.kui-app').focus()
      await e.page.keyboard.press(key)
      await e.page.waitForTimeout(150)
      const shown = await e.state()
      assert.equal(shown.mode, 'object', `${key} enters no editing mode`)
      assert.equal(shown.objects.length, 3, `${key} adds or deletes nothing`)
      for (const menu of menus) assert.equal(await e.kit.getByTestId(menu).count(), 0, `${key} opens no ${menu}`)
      assert.equal(await e.kit.getByTestId('scene-adjust-last').count(), 0, `${key} opens no Adjust Last Operation`)
      await e.page.keyboard.press('Escape')
    }
    assert.equal(await e.kit.locator('.kui-toast').filter({ hasText: 'is not allowed' }).count(), 0, 'no error card for an editing key')
    // A transform's begin (Shift+D's copies at once) and Adjust Last Operation are refused.
    for (const [command, params] of [['modal.begin', { kind: 'move', duplicate: true }], ['modal.confirm', {}], ['operation.set', { params: {} }]]) {
      const answer = await e.frame.evaluate(async ({ command, params }) => {
        try {
          await window.kitScene.engine().execute(command, params)
          return 'ran'
        } catch (error) {
          return String(error?.message ?? error)
        }
      }, { command, params })
      assert.match(answer, /read-only/, `${command} is refused (${answer})`)
    }
    await e.run([{ command: 'modal.begin', params: { kind: 'move', duplicate: true } }]).catch(() => null)
    await e.page.waitForTimeout(200)
    assert.equal((await e.state()).objects.length, 3, "the editor's Shift+D copies nothing")
    await nothingWritten(e)
  },

  // The screen holds no editing control.
  chrome: async (e) => {
    await e.run([{ command: 'select.objects', params: { objects: ['Cube'] } }])
    await e.until(async () => (await e.state()).active != null, 'the cube is active')
    await e.until(async () => (await e.kit.getByTestId('scene-header').count()) === 1, 'the viewport has its header')
    for (const id of ['scene-mode-select', 'scene-orientation', 'scene-pivot', 'scene-snap-target', 'scene-timeline-autokey', 'scene-timeline-insert', 'scene-keying-set', 'scene-timeline-delete', 'scene-timeline-start', 'scene-timeline-end', 'scene-weight-paint', 'scene-sculpt', 'scene-stash-action', 'scene-new-keying-set']) {
      assert.equal(await e.kit.getByTestId(id).count(), 0, `no ${id}`)
    }
    assert.equal(await e.kit.locator('[data-testid^="scene-outliner-eye-"]').count(), 0, 'the outliner has no eyes')
    assert.equal(await e.kit.getByTestId('scene-outliner-item').count(), 3, 'the outliner lists the objects')
    const { start, end } = (await e.page.evaluate(() => window.devHost.connection().ai.inspect({ origin: 'system' }))).details.animation
    const range = await e.kit.getByTestId('scene-timeline-range-text').textContent()
    assert.ok(range.includes(String(start)) && range.includes(String(end)), `the frame range as text (${range})`)
    assert.equal(await e.kit.locator('.scene-timeline-range input').count(), 0, 'the frame range is not a field')
    // The viewing controls stay.
    for (const id of ['scene-timeline-play', 'scene-timeline-frame', 'scene-shading-solid', 'scene-xray', 'scene-overlays']) assert.equal(await e.kit.getByTestId(id).count(), 1, `${id} stays`)
    const hints = await e.kit.getByTestId('scene-status-hints').textContent()
    assert.ok(!hints.includes('G R S') && !hints.includes('⇧A'), `no transform or Add hints (${hints})`)
    if ((await e.state()).animation.actions.length === 0) {
      assert.equal((await e.kit.getByTestId('scene-actions').locator('.scene-empty').textContent())?.trim(), 'No actions.', 'no invitation to stash keys')
    }
    // The header's View menu: no Adjust Last Operation, no camera or cursor rows.
    await e.kit.getByTestId('scene-header-menu-View').click()
    await e.kit.getByTestId('scene-header-view.frameAll').waitFor()
    for (const id of ['adjustLast', 'align', 'object.setCamera']) assert.equal(await e.kit.getByTestId(`scene-header-${id}`).count(), 0, `the View menu has no ${id}`)
    await e.page.keyboard.press('Escape')
    await nothingWritten(e)
  },

  // The right button's menus: selecting, framing and rendering; a field's only Copy.
  menus: async (e) => {
    const allowed = new Set(['scene-context-select-all', 'scene-context-edit.deselectAll', 'scene-context-view.frameSelected', 'scene-context-view.frameAll', 'scene-context-render'])
    // Nothing selected: Select All, Frame All, Render Image.
    await e.run([{ command: 'edit.deselectAll', params: {} }])
    await e.page.mouse.click(e.box.x + 60, e.box.y + e.box.height - 80, { button: 'right' })
    await e.kit.getByTestId('scene-context-menu').waitFor()
    assert.equal(await e.kit.getByTestId('scene-context-title').getAttribute('data-kind'), 'viewer', "the viewer's menu")
    let rows = await rowsOf(e, 'scene-context-menu')
    assert.ok(rows.length > 0 && rows.every((row) => allowed.has(row)), `only reading rows (${rows})`)
    assert.ok(rows.includes('scene-context-select-all') && rows.includes('scene-context-view.frameAll'), `Select All and Frame All (${rows})`)
    await e.kit.getByTestId('scene-context-select-all').click()
    await e.until(async () => (await e.state()).selected.length === 3, 'Select All selects the objects')
    // With a selection: still nothing that edits (Shade Smooth, Delete, Duplicate, Rename, Snap, Parent, Insert Keyframe).
    await e.page.mouse.click(e.box.x + e.box.width / 2, e.box.y + e.box.height / 2, { button: 'right' })
    await e.kit.getByTestId('scene-context-menu').waitFor()
    rows = await rowsOf(e, 'scene-context-menu')
    assert.ok(rows.every((row) => allowed.has(row)), `only reading rows (${rows})`)
    assert.ok(rows.includes('scene-context-view.frameSelected'), `Frame Selected (${rows})`)
    for (const id of ['object.shadeSmooth', 'edit.delete', 'duplicate', 'rename', 'snap', 'parent', 'animation.insertKey', 'add', 'object.reveal', 'cursorOrigin']) {
      assert.equal(await e.kit.getByTestId(`scene-context-${id}`).count(), 0, `the menu has no ${id}`)
    }
    await e.page.keyboard.press('Escape')
    await e.until(async () => (await e.kit.getByTestId('scene-context-menu').count()) === 0, 'Escape closes the menu')
    // A number field's right button: Copy only.
    await e.frame.evaluate(() => {
      const noop = () => undefined
      const actions = { label: 'X', copy: noop, paste: noop, reset: noop, insertKey: noop }
      window.dispatchEvent(new CustomEvent('scene-field-menu', { detail: { at: { x: 300, y: 300 }, actions } }))
    })
    await e.kit.getByTestId('scene-field-menu').waitFor()
    assert.deepEqual(await rowsOf(e, 'scene-field-menu'), ['scene-popup-copy'], "a field's menu holds only Copy")
    await e.page.keyboard.press('Escape')
    await nothingWritten(e)
  },

  // Viewing works without writing: shading, the view's buttons and keys, playback, the frame.
  viewing: async (e) => {
    await e.kit.getByTestId('scene-shading-wireframe').click()
    await e.until(async () => (await e.state()).shading === 'wireframe', 'the shading buttons change the shading')
    await e.kit.getByTestId('scene-shading-solid').click()
    await e.until(async () => (await e.state()).shading === 'solid', 'back to solid')
    const perspective = (await e.state()).perspective
    await e.kit.getByTestId('scene-nav-view.perspective').click()
    await e.until(async () => (await e.state()).perspective !== perspective, 'the navigation button toggles the projection')
    const orbit = JSON.stringify((await e.state()).orbit)
    await e.kit.locator('.kui-app').focus()
    await e.page.keyboard.press('Numpad7')
    await e.until(async () => JSON.stringify((await e.state()).orbit) !== orbit, 'the keypad turns the view')
    await e.kit.getByTestId('scene-timeline-play').click()
    await e.until(async () => (await e.kit.getByTestId('scene-timeline-play').getAttribute('data-playing')) === 'true', 'playback starts')
    await e.page.waitForTimeout(600)
    await e.kit.getByTestId('scene-timeline-play').click()
    await e.until(async () => (await e.kit.getByTestId('scene-timeline-play').getAttribute('data-playing')) == null, 'playback pauses')
    await e.until(async () => Number(await e.kit.getByTestId('scene-timeline-playhead').textContent()) > 1, 'playback moved the frame on')
    const field = e.kit.getByTestId('scene-timeline-frame').locator('input')
    await field.fill('12')
    await field.press('Enter')
    await e.until(async () => Number(await e.kit.getByTestId('scene-timeline-playhead').textContent()) === 12, 'the frame field goes to frame 12')
    await nothingWritten(e)
  },
}

try {
  for (const [name, run] of Object.entries(segments)) {
    if (named.length && !named.includes(name)) continue
    const e = await start()
    try {
      await run(e)
    } finally {
      await e.close()
    }
    assert.deepEqual(errors, [], 'no page errors')
    console.log(`PASS viewer ${name} (${which})`)
  }
} finally {
  await browser.close()
  await server.close()
}

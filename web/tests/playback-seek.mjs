// The ruler and frame field when a manual seek ends playback. Run in the editor and the viewer.
import assert from 'node:assert/strict'
import { chromium, webkit } from 'playwright'
import { createServer } from 'vite'

const which = process.argv[2] ?? 'chromium'
const server = await createServer({ root: new URL('..', import.meta.url).pathname, configFile: new URL('../vite.config.ts', import.meta.url).pathname, server: { port: 0, host: '127.0.0.1' }, logLevel: 'error' })
await server.listen()
const browser = await (which === 'webkit' ? webkit : chromium).launch()
const failed = []

async function check(viewer) {
  const context = await browser.newContext({ locale: 'en-US', viewport: { width: 1440, height: 900 } })
  const page = await context.newPage()
  page.on('pageerror', (error) => failed.push(error.message))
  const role = viewer ? 'viewer' : 'editor'
  try {
    await page.goto(`http://127.0.0.1:${server.httpServer.address().port}/dev.html${viewer ? '?role=viewer' : ''}`)
    const kit = page.frameLocator('#kit')
    await kit.locator('[data-testid="scene-viewport"][data-ready="true"]').waitFor({ timeout: 60000 })
    // Give both roles the same two keys. Loading a prepared file keeps the
    // viewer read-only and makes a dirty notification a real failure.
    await page.evaluate(async () => {
      const mod = await import('/engine/kition_scene_kit.js')
      await mod.default()
      const doc = mod.SceneDocument.create('Steps.kscene', 320, 240)
      for (const frame of [10, 30]) doc.execute('animation.insertKey', JSON.stringify({ objects: 'Cube', properties: ['location'], frame }))
      await window.devHost.open('Steps.kscene', doc.save('Steps.kscene').slice().buffer)
      doc.free()
    })
    await kit.locator('[data-testid="scene-viewport"][data-ready="true"]').waitFor({ timeout: 60000 })
    const timeline = kit.getByTestId('scene-timeline')
    const field = kit.getByTestId('scene-timeline-frame').locator('input')
    const ruler = kit.getByTestId('scene-timeline-ruler')
    const play = kit.getByTestId('scene-timeline-play')
    const head = kit.getByTestId('scene-timeline-playhead')
    const playing = async () => (await play.getAttribute('data-playing')) === 'true'
    const seek = async (frame) => {
      await field.fill(String(frame))
      await field.press('Enter')
    }
    // Deliver real animation callbacks with a fixed timestamp. The player stays between ticks:
    // no request is in flight when the click starts one. There is no second pointer move to
    // cover up a late pause restoring the old playhead.
    await timeline.evaluate(() => {
      const now = performance.now()
      const next = window.requestAnimationFrame.bind(window)
      window.requestAnimationFrame = (callback) => next(() => callback(window.testTick ?? now))
    })
    const settled = async () => {
      await timeline.evaluate(() => new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(() => resolve()))))
      await kit.locator('[data-testid="scene-timeline"][data-seeking]').waitFor({ state: 'hidden' })
    }
    const run = async (name, action, expected, from = 18) => {
      if (await playing()) await play.click()
      await settled()
      await seek(from)
      await head.filter({ hasText: new RegExp(`^${from}$`) }).waitFor()
      await play.click()
      assert.ok(await playing(), 'playback started')
      await action()
      await settled()
      // A shortcut may still be checking whether the command is enabled.
      // Wait for the destination, then check the engine independently.
      const destination = head.filter({ hasText: new RegExp(`^${expected}$`) })
      await destination.waitFor({ timeout: 5000 }).catch((error) => {
        if (error.name !== 'TimeoutError') throw error
      })
      await settled()
      const state = await page.evaluate(async () => (await window.devHost.connection().ai.inspect({ origin: 'system' })).details.animation)
      const active = await playing()
      const displayed = await head.textContent()
      if (active || state.frame !== expected || displayed !== String(expected)) {
        failed.push(`${role} ${name} expected ${expected}, got ${state.frame}, displayed=${displayed}, playing=${active}`)
        return
      }
      console.log(`PASS ${role} ${name} (${which})`)
    }
    await run('single click', () => ruler.click({ position: { x: 3, y: 5 } }), 1)
    await run('typed frame', () => seek(12), 12)
    // The Timeline accepts plain numbers. A different spelling of the displayed frame
    // reports a completed entry even though the numeric value did not change.
    await run('confirm current frame', () => seek('18.0'), 18)
    await run('reject an invalid frame without stopping', async () => {
      await seek('1+17')
      assert.ok(await playing(), 'an invalid value does not seek')
      await play.click()
    }, 18)
    await run('discard an entry without stopping', async () => {
      await field.fill('18.0')
      await field.press('Escape')
      assert.ok(await playing(), 'cancelling an entry leaves playback alone')
      await play.click()
    }, 18)
    await run('seek after pause', async () => {
      await play.click()
      await seek(12)
    }, 12)
    await run('drag', async () => {
      const box = await ruler.boundingBox()
      await page.mouse.move(box.x + box.width / 2, box.y + 5)
      await page.mouse.down()
      await page.mouse.move(box.x + 3, box.y + 5, { steps: 4 })
      await page.mouse.up()
    }, 1)
    await run('Escape', async () => {
      await kit.locator('.kui-app').focus()
      await page.keyboard.press('Escape')
    }, 18)
    const { start, end } = await page.evaluate(async () => (await window.devHost.connection().ai.inspect({ origin: 'system' })).details.animation)
    const press = async (key) => {
      await kit.locator('.kui-app').focus()
      await page.keyboard.press(key)
    }
    for (const [label, expected] of [['Jump to start', start], ['Jump to end', end], ['Previous keyframe', 10], ['Next keyframe', 30]]) {
      await run(label, () => timeline.getByRole('button', { name: label, exact: true }).click(), expected)
    }
    for (const [key, expected] of [['ArrowLeft', 17], ['ArrowRight', 19], ['Shift+ArrowLeft', start], ['Shift+ArrowRight', end], ['ArrowDown', 10], ['ArrowUp', 30]]) {
      await run(key, () => press(key), expected)
    }
    await run('wrap before the start', () => press('ArrowLeft'), end, start)
    await run('wrap after the end', () => press('ArrowRight'), start, end)
    await run('caret movement', async () => {
      await field.fill('123')
      await field.press('ArrowLeft')
      assert.ok(await playing(), 'moving the caret does not navigate the Timeline')
      await field.press('Escape')
      await play.click()
    }, 18)
    // The engine can finish drawing the next frame before the editor receives
    // its reply. Start on 18 and hold the reply for a later playback tick.
    const withPendingTick = (action) => async () => {
      await timeline.evaluate(() => {
        const doc = window.kitScene.engine()
        const execute = doc.execute
        const done = new Promise((resolve) => { window.releaseTick = resolve })
        doc.execute = async (...args) => {
          if (args[0] !== 'frame.set') return execute.apply(doc, args)
          doc.execute = execute
          const result = await execute.apply(doc, args)
          window.pendingFrame = args[1].frame
          await done
          return result
        }
        window.testTick = performance.now() + 600
      })
      await kit.locator('[data-testid="scene-timeline"][data-seeking]').waitFor()
      const frame = await (await page.locator('#kit').elementHandle()).contentFrame()
      await frame.waitForFunction(() => window.pendingFrame != null, undefined, { timeout: 5000 })
      const held = await timeline.evaluate(() => window.pendingFrame)
      assert.ok(held > 18, `the pending frame is ${held}`)
      assert.equal(await head.textContent(), '18', 'the pending tick has not been drawn')
      try {
        await action()
      } finally {
        await timeline.evaluate(() => {
          delete window.testTick
          delete window.pendingFrame
          window.releaseTick()
        })
      }
    }
    await run('step forward during a tick', withPendingTick(() => press('ArrowRight')), 19)
    await run('step back during a tick', withPendingTick(() => press('ArrowLeft')), 17)
    await run('repeated steps during a tick', withPendingTick(async () => {
      await press('ArrowRight')
      await press('ArrowRight')
    }), 20)
    await run('next key during a tick', withPendingTick(() => press('ArrowUp')), 30)
    await run('previous key during a tick', withPendingTick(() =>
      timeline.getByRole('button', { name: 'Previous keyframe', exact: true }).click()), 10)
    await run('typed frame during a tick', withPendingTick(() => seek(12)), 12)
    await run('step from a pending typed frame', withPendingTick(async () => {
      await seek(12)
      await press('ArrowRight')
    }), 13)
    await run('pause during a tick', withPendingTick(() => play.click()), 18)
    await run('step immediately after pausing', withPendingTick(async () => {
      await play.click()
      await press('ArrowRight')
    }), 19)
    await run('jump immediately after pausing', withPendingTick(async () => {
      await play.click()
      await press('Shift+ArrowLeft')
    }), start)
    assert.equal(await page.evaluate(() => window.devHost.changes.filter((change) => change.dirty).length), 0)
  } finally {
    await context.close()
  }
}

try {
  await check(false)
  await check(true)
  assert.deepEqual(failed, [])
} finally {
  await browser.close()
  await server.close()
}

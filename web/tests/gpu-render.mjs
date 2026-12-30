// The render dialog's fast render and its movie: the page's GPU draws them as the engine does (or leaves
// them to the engine), and the engine goes on answering meanwhile. A browser without WebGPU has the engine
// draw all.
import assert from 'node:assert/strict'
import { chromium, webkit } from 'playwright'
import { createServer } from 'vite'
import { editor } from './support/editor.mjs'

const which = process.argv[2] ?? 'chromium'
const root = new URL('../', import.meta.url).pathname
const server = await createServer({ root, configFile: new URL('../vite.config.ts', import.meta.url).pathname, server: { port: 0, host: '127.0.0.1' }, logLevel: 'error' })
await server.listen()
const browser = await (which === 'webkit' ? webkit : chromium).launch(which === 'webkit' ? {} : { args: ['--use-angle=metal', '--enable-gpu', '--ignore-gpu-blocklist'] })
const page = await browser.newPage({ viewport: { width: 1000, height: 700 } })
const errors = []
page.on('pageerror', (error) => errors.push(error.message))
page.on('console', (message) => message.type() === 'error' && errors.push(message.text()))
try {
  await page.goto(`http://127.0.0.1:${server.httpServer.address().port}/dev.html?locale=en-US`)
  await page.waitForFunction(() => document.getElementById('status')?.textContent?.includes(' open in '), null, { timeout: 60000 })
  const kit = page.frameLocator('#kit')
  const frame = page.frames().find((item) => item.url().includes('index.html'))
  // A command that fails shows a card, and the test would go on with another scene than it means to.
  const run = async (command, params) => {
    await editor(page).run(command, params)
    assert.deepEqual(await kit.locator('.kui-toast[data-level="error"]').allTextContents(), [], `${command} works`)
  }
  const progress = kit.getByTestId('scene-render-progress')
  // Opens the dialog, and answers who drew its picture and how that differs from the exported one.
  const rendered = async () => {
    await kit.getByTestId('scene-menu-Render').click()
    await kit.getByTestId('scene-cmd-render.image').click()
    await progress.and(kit.locator('[data-state="done"]')).waitFor({ timeout: 60000 })
    const by = await progress.getAttribute('data-by')
    const apart = await frame.evaluate(async () => {
      const pixels = async (blob) => {
        const image = await createImageBitmap(blob)
        const context = new OffscreenCanvas(image.width, image.height).getContext('2d')
        context.drawImage(image, 0, 0)
        return context.getImageData(0, 0, image.width, image.height).data
      }
      const shown = await pixels(await (await fetch(document.querySelector('[data-testid="scene-render-image"]').src)).blob())
      const answer = JSON.parse(await window.kitScene.engine().execute('file.export', { format: 'png' }))
      const exported = await pixels(await (await fetch(`data:image/png;base64,${answer.base64}`)).blob())
      let apart = 0
      const colors = new Set()
      for (let at = 0; at < exported.length; at += 4) {
        apart += [0, 1, 2, 3].some((part) => Math.abs(exported[at + part] - shown[at + part]) > 1)
        colors.add(exported[at] * 65536 + exported[at + 1] * 256 + exported[at + 2])
      }
      return { apart: shown.length === exported.length ? apart / (exported.length / 4) : 1, colors: colors.size }
    })
    await page.keyboard.press('Escape')
    await kit.getByTestId('scene-render-dialog').waitFor({ state: 'detached' })
    assert.ok(apart.colors > 100, `there is a picture: ${apart.colors} colours`)
    return { by, apart: apart.apart }
  }
  // Not one that the processor stands in for, as on a machine without a GPU.
  const gpu = await frame.evaluate(async () => (await navigator.gpu?.requestAdapter())?.info.isFallbackAdapter === false)
  if (which === 'chromium' && process.platform === 'darwin') assert.ok(gpu, 'the test browser has WebGPU')
  const drawer = gpu ? 'gpu' : 'engine'
  // A picture waits only so long for its shaders, and a machine may need longer for new ones: has them
  // compiled for the scene as it is now.
  const compiled = async () => {
    if (!gpu) return
    const drawn = await frame.evaluate(async () => {
      const doc = window.kitScene.engine()
      for (const until = performance.now() + 60000; performance.now() < until; ) {
        const render = await doc.invoke('gpuRender', 1)
        let bytes
        while (!(bytes = await doc.invoke('gpuImage', render))) await new Promise((resolve) => setTimeout(resolve, 8))
        if (bytes.length) return true
      }
      return false
    })
    assert.ok(drawn, 'the GPU draws the scene once its shaders are compiled')
  }
  await run('render.set', { width: 480, height: 270 })
  await run('object.addPlane', { name: 'Floor', size: 20, location: [0, 0, -1] })
  await run('object.addUvSphere', { name: 'Ball', location: [2, -1.5, 0.2] })

  // As a new scene is lit: by a lamp, with ambient occlusion and the light that comes back to corners.
  await compiled()
  const fresh = await rendered()
  assert.equal(fresh.by, drawer, 'who draws a new scene')
  assert.ok(fresh.apart <= 0.002, `the exported picture of a new scene is another one: ${fresh.apart}`)

  // A sun's light: opaque, clear and see-through surfaces, and shadows through them.
  await run('render.set', { ao: false })
  await run('light.set', { object: 'Light', lightKind: 'sun', power: 3, radius: 0.01 })
  await run('object.transform', { objects: 'Light', rotation: [35, 25, 0] })
  await run('material.new', { name: 'Film', assign: false })
  await run('material.set', { material: 'Film', baseColor: [0.9, 0.3, 0.2, 0.5], alphaMode: 'blend' })
  await run('material.assign', { objects: 'Ball', material: 'Film' })
  await compiled()
  const sunny = await rendered()
  assert.equal(sunny.by, drawer, 'who draws a scene in the sun')
  assert.ok(sunny.apart <= 0.002, `the exported picture is another one: ${sunny.apart}`)
  // Drawn again after a change, from what the GPU has kept.
  await run('object.transform', { objects: 'Cube', location: [-1, 0.5, 0.3], rotation: [10, 0, 30] })
  await compiled()
  const moved = await rendered()
  assert.equal(moved.by, drawer)
  assert.ok(moved.apart <= 0.002, `after a change: ${moved.apart}`)

  // A picture whose shaders take too long is the engine's, and the GPU has them for the next one.
  if (gpu) {
    const compiling = (slow) =>
      Promise.all(page.workers().map((worker) => worker.evaluate((slow) => {
        const { prototype } = GPUDevice
        self.told ??= prototype.popErrorScope
        if (slow) {
          const compiled = new Promise((resolve) => (self.compiled = resolve))
          prototype.popErrorScope = function () {
            const told = self.told.call(this)
            return compiled.then(() => told)
          }
        } else {
          prototype.popErrorScope = self.told
          self.compiled()
        }
      }, slow)))
    await compiling(true)
    assert.deepEqual(await rendered(), { by: 'engine', apart: 0 })
    await compiling(false)
    await compiled()
    assert.equal((await rendered()).by, 'gpu')
  }

  // The engine answers while its GPU draws. A newer render takes the place of an older one, whose
  // picture nobody gets then: not whoever asks for it either.
  const answers = await frame.evaluate(async () => {
    const doc = window.kitScene.engine()
    const picture = async (render) => {
      for (;;) {
        const bytes = await doc.invoke('gpuImage', render)
        if (bytes) return bytes.length
        await new Promise((resolve) => setTimeout(resolve, 4))
      }
    }
    const first = await doc.invoke('gpuRender', 4)
    const early = await doc.invoke('gpuImage', first)
    const second = await doc.invoke('gpuRender', 1)
    const older = await picture(first).then(() => 'a picture', (error) => error.message)
    const last = await picture(second)
    return { early: early === undefined, older, last, again: (await doc.invoke('gpuImage', second)) === undefined }
  })
  assert.match(answers.older, /cancelled/)
  assert.deepEqual({ ...answers, older: '', last: answers.last > 0 }, { early: gpu, older: '', last: gpu, again: true })

  // A movie, frame by frame, while the engine answers: `answers` counts what it answered in between.
  await run('render.set', { width: 160, height: 90 })
  await run('frame.range', { start: 3, end: 26 })
  const movie = () =>
    frame.evaluate(async () => {
      const doc = window.kitScene.engine()
      const params = { format: 'mp4' }
      const given = await doc.invoke('movieStart', JSON.stringify(params))
      const number = await doc.invoke('movieStart', JSON.stringify(params))
      const older = await doc.invoke('movieFile', given).then(() => 'a file', (error) => error.message)
      const seen = new Set()
      let file
      while (!(file = await doc.invoke('movieFile', number))) {
        seen.add(JSON.parse(await doc.invoke('movieProgress')).drawn)
        await new Promise((resolve) => setTimeout(resolve, 1))
      }
      const last = JSON.parse(await doc.invoke('movieProgress'))
      // Given up once it is made: its file is gone.
      const made = await doc.invoke('movieStart', JSON.stringify(params))
      while (JSON.parse(await doc.invoke('movieProgress')).drawn < 24) await new Promise((resolve) => setTimeout(resolve, 1))
      await doc.invoke('movieCancel', made)
      const gone = await doc.invoke('movieFile', made).then(() => 'a file', (error) => error.message)
      const { base64 } = JSON.parse(await doc.execute('file.export', params))
      const exported = Uint8Array.from(atob(base64), (letter) => letter.charCodeAt(0))
      const same = file.length === exported.length && file.every((byte, at) => byte === exported[at])
      return { older, gone, seen: seen.size, last, same, kind: String.fromCharCode(...file.slice(4, 8)) }
    })
  const drawn = await movie()
  assert.match(drawn.older, /cancelled/)
  assert.match(drawn.gone, /cancelled/)
  assert.ok(drawn.seen > 1, `the engine answered between frames: ${drawn.seen}`)
  assert.deepEqual(drawn.last, { drawn: 24, frames: 24 })
  assert.equal(drawn.kind, 'ftyp')
  // From the dialog: saved, and given up.
  await kit.getByTestId('scene-menu-Render').click()
  await kit.getByTestId('scene-cmd-render.image').click()
  await progress.and(kit.locator('[data-state="done"]')).waitFor({ timeout: 60000 })
  await kit.getByTestId('scene-render-movie').click()
  await kit.getByText(/\.mp4/).first().waitFor({ timeout: 60000 })
  await run('frame.range', { start: 1, end: 200 })
  await kit.getByTestId('scene-render-movie').click()
  await kit.getByTestId('scene-render-movie').getByText(/[1-9]\d* \/ 200/).waitFor({ timeout: 60000 })
  await kit.getByTestId('scene-render-cancel').click()
  await kit.getByTestId('scene-render-start').waitFor({ timeout: 60000 })
  await page.keyboard.press('Escape')
  await kit.getByTestId('scene-render-dialog').waitFor({ state: 'detached' })
  await run('frame.range', { start: 3, end: 26 })

  // What the GPU does not draw as the engine does is left to the engine.
  await run('material.set', { material: 'Film', baseColor: [0.9, 0.8, 0.6, 1], alphaMode: 'opaque', metallic: 1, roughness: 0.1 })
  assert.equal((await movie()).same, true, 'the engine makes the movie that file.export writes')
  assert.deepEqual(await rendered(), { by: 'engine', apart: 0 })
  await run('material.set', { material: 'Film', metallic: 0 })
  await run('object.hide', { objects: 'Light' })
  assert.deepEqual(await rendered(), { by: 'engine', apart: 0 })
  assert.deepEqual(errors, [])
  console.log(`PASS ${which}: fast renders by the ${gpu ? 'GPU' : 'engine'} are the exported pictures (${fresh.apart}, ${sunny.apart}, ${moved.apart} of the pixels a step apart), what the GPU leaves the engine draws, and a movie is made while the engine answers`)
} finally {
  await browser.close()
  await server.close()
}

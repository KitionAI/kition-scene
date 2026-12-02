import assert from 'node:assert/strict'
import { chromium, webkit } from 'playwright'
import { createServer } from 'vite'

const browserName = process.argv[2] ?? 'chromium'
const server = await createServer({ server: { host: '127.0.0.1', port: 0 }, logLevel: 'error' })
await server.listen()
const browser = await ({ chromium, webkit }[browserName]).launch()
try {
  const page = await browser.newPage({ viewport: { width: 1440, height: 960 } })
  await page.addInitScript(() => {
    const post = MessagePort.prototype.postMessage
    window.liveMessages = []
    MessagePort.prototype.postMessage = function (message, ...rest) {
      if (['replica/changed', 'host/notify', 'host/leaseAcquire', 'host/leaseRelease'].includes(message?.method)) window.liveMessages.push(message)
      return post.call(this, message, ...rest)
    }
  })
  await page.goto('http://127.0.0.1:' + server.httpServer.address().port + '/dev.html?live=1&presence=1&checkpoints=1')
  await page.waitForFunction(() => document.querySelector('#status').textContent.includes(' open in '))
  const kit = page.frameLocator('#kit')
  assert(await page.evaluate(() => window.devHost.connection().capabilities.includes('live-editing')))
  assert(await page.evaluate(() => window.devHost.connection().capabilities.includes('lease')), 'Scene negotiates object leases')
  await page.evaluate(async () => {
    const mod = await import('/engine/kition_scene_kit.js')
    await mod.default()
    const starter = mod.SceneDocument.create('Together.kscene', 320, 240)
    starter.execute('object.addText', JSON.stringify({ name: 'Words', body: 'Scene', location: [3, 0, 1] }))
    starter.execute('object.parent', JSON.stringify({ objects: ['Cube'], parent: 'Camera' }))
    await window.devHost.open('Together.kscene', starter.save('Together.kscene').slice().buffer)
    starter.free()
    const conn = window.devHost.connection()
    await conn.save()
    const { snapshot, blobs } = window.devHost.history.replica('Together.kscene')
    const other = mod.SceneDocument.openWithReplica('Together.kscene', new Uint8Array(), new Uint8Array(snapshot), new Uint8Array(blobs))
    other.startLive(0n)
    let seq = 0
    window.remote = async (command, params) => {
      other.execute(command, JSON.stringify(params))
      const bytes = other.exportLive()
      assertNonempty(bytes)
      await conn.live.receive(++seq, bytes.slice().buffer, other.blobs().slice().buffer)
      other.acceptLive(BigInt(seq), bytes)
    }
    function assertNonempty(bytes) { if (!bytes.length) throw new Error('empty peer submission') }
    window.ack = async () => {
      const batch = await conn.live.export()
      assertNonempty(new Uint8Array(batch.changes))
      other.addBlobs(new Uint8Array(batch.blobs))
      other.receiveLive(BigInt(++seq), new Uint8Array(batch.changes))
      await conn.live.accept(seq, batch.changes)
    }
  })
  const frame = page.frames().find(f => f.url().includes('/index.html'))
  const run = (command, params = {}) => frame.evaluate(step => window.kitScene.run([step]), { command, params })
  const info = () => frame.evaluate(() => window.kitScene.state())
  const local = () => frame.evaluate(async () => JSON.parse(await window.kitScene.engine().execute('presence.local', {})))
  async function select(name) {
    await run('select.objects', { objects: name })
    const id = (await local()).selection[0]
    assert(id, name)
    return id
  }
  const label = await select('Words')
  const cube = await select('Cube')
  await page.waitForFunction(key => window.devHost.presences.some(p => p.selection.includes(key)), cube)
  const scope = JSON.stringify({ type: 'object', page: 'scene.objects', id: cube })
  const peer = { principal: 'peer-mira', name: 'Mira', color: '#bd4776' }
  const output = () => page.evaluate(async () => {
    const ai = window.devHost.connection().ai
    return [(await ai.run([{ command: 'file.export', params: { format: 'glb' } }], false)).completed[0].result.dataBase64, (await ai.preview(96)).png]
  })
  const before = await output()
  assert(before.every(Boolean))
  for (const scheme of ['light', 'dark']) {
    for (const kind of ['selection', 'caret', 'lease']) {
      await page.evaluate(({ scheme, kind, cube, label, scope, peer }) => {
        window.devHost.setScheme(scheme)
        window.devHost.setPeers([{ ...peer, selection: kind === 'selection' ? [cube] : [], ...(kind === 'caret' && { caret: { object: label, field: 'text', offset: 1 } }) }],
          kind === 'lease' ? [{ scope, holder: { principalId: peer.principal, name: peer.name, color: peer.color, self: false } }] : [])
      }, { scheme, kind, cube, label, scope, peer })
      const mark = kit.locator('[data-mark="' + kind + '"]').first()
      await mark.waitFor({ timeout: 8000 })
      if (kind === 'caret') assert.equal(await mark.locator('.kui-collaborator-flag').textContent(), peer.name)
      const shot = await mark.screenshot()
      const pixels = await page.evaluate(async png => {
        const img = new Image()
        img.src = 'data:image/png;base64,' + png
        await img.decode()
        const canvas = document.createElement('canvas')
        canvas.width = img.width
        canvas.height = img.height
        const ctx = canvas.getContext('2d')
        ctx.drawImage(img, 0, 0)
        const data = ctx.getImageData(0, 0, img.width, img.height).data
        let matches = 0
        for (let i = 0; i < data.length; i += 4) if (data[i] === 189 && data[i + 1] === 71 && data[i + 2] === 118) matches++
        return matches
      }, shot.toString('base64'))
      assert(pixels >= 4, scheme + ' ' + kind + ' screenshot shows Mira’s colour')
    }
    assert.deepEqual(await output(), before)
    await page.emulateMedia({ media: 'print' })
    assert(await kit.locator('[data-mark="lease"]').isHidden())
    await page.emulateMedia({ media: 'screen' })
  }
  const basis = await info()
  for (const [command, params] of [
    ['object.hide', { objects: ['Words', 'Cube'] }], ['edit.delete', { objects: ['Cube'] }],
    ['object.order', { object: 'Words', index: 0 }], ['object.move', { objects: ['Camera'], delta: [2, 0, 0] }],
    ['modal.begin', { kind: 'move' }], ['mode.edit', {}],
  ]) {
    const count = await frame.evaluate(() => window.liveMessages.length)
    await run(command, params)
    const notices = await frame.evaluate(count => window.liveMessages.slice(count).filter(m => m.method === 'host/notify'), count)
    assert(notices.some(m => m.params.title.includes('Mira') && m.params.color === peer.color), command + ' reports the holder')
    const after = await info()
    assert.deepEqual(after.objects, basis.objects)
    assert.equal(after.mode, basis.mode)
    assert.deepEqual(after.undo, basis.undo)
    assert.equal(await page.evaluate(async () => (await window.devHost.connection().live.export()).changes.byteLength), 0)
  }
  await page.evaluate(() => window.devHost.setPeers([], []))
  await run('modal.begin', { kind: 'move' })
  await run('modal.key', { key: 'x' })
  await run('modal.key', { key: '3' })
  await page.evaluate(() => window.remote('text.insert', { object: 'Words', text: '!' }))
  await run('modal.confirm')
  assert.equal((await info()).objects.find(o => o.name === 'Cube').location[0], basis.objects.find(o => o.name === 'Cube').location[0] + 3)
  await page.evaluate(() => window.ack())
  await select('Words')
  await run('mode.shape')
  const sink = kit.locator('textarea.kui-text-sink')
  await sink.evaluate(el => {
    el.focus()
    el.dispatchEvent(new CompositionEvent('compositionstart', { bubbles: true }))
    el.value = 'ni'
    el.dispatchEvent(new CompositionEvent('compositionupdate', { data: 'ni', bubbles: true }))
  })
  const caret = (await local()).caret
  assert.equal(caret.object, label)
  await page.evaluate(() => window.remote('object.rename', { object: 'Cube', name: 'Box' }))
  assert.deepEqual((await local()).caret, caret)
  assert(await sink.evaluate(el => el === document.activeElement && el.value === 'ni'))
  await sink.evaluate(el => el.dispatchEvent(new CompositionEvent('compositionend', { data: '你', bubbles: true })))
  await page.waitForFunction(async () => (await window.devHost.connection().live.export()).changes.byteLength > 0)
  await page.evaluate(() => window.ack())
  await page.evaluate(() => window.remote('edit.delete', { objects: ['Words'] }))
  assert.deepEqual((await local()).selection, [])
  assert.equal((await info()).mode, 'object')
  await page.waitForFunction(() => document.querySelector('#status').textContent.includes('deleted'))
  await page.evaluate(() => window.devHost.connection().save())
  const version = () => page.evaluate(async () => Array.from(new Uint8Array(await window.devHost.connection().replica.version())))
  const saved = await version()
  await page.evaluate(() => window.devHost.reload())
  assert.deepEqual(await version(), saved)
  assert.equal(await page.evaluate(async () => (await window.devHost.connection().live.export()).changes.byteLength), 0)
  assert.equal(await kit.locator('body').evaluate(() => window.liveMessages.filter(m => m.method === 'replica/changed').length), 0)
  console.log('PASS Scene live editing (' + browserName + ')')
} finally {
  await browser.close()
  await server.close()
}

// An agent's draft and a restored version in the editor (Kit UI protocol sections 7d and 7m; merge
// rules D1 to D9 of kition-sdk's docs/platform/data-model.md section 6.6), through the development
// host with the KDM state and checkpoints kept (`?kdm-state=1&checkpoints=1`) and the sample scene
// (Cube, Light, Camera). The person's edits are made by hand in the outliner (a double click renames,
// Delete deletes); the agent's on its draft (`ai/run` with `draft: true`); the host compares, merges
// and discards the draft and records and restores the checkpoint, as Kition's own panels would.
// a. The agent drafts a sphere; the draft holds it and the scene does not; the comparison lists it
//    and changes nothing; the person renames the camera meanwhile; the draft merges: the outliner
//    shows the sphere and the camera's new name, and the next Undo is the merge's.
// b. One Undo (the top bar's) gives back the exact scene before the merge, the person's rename kept;
//    Redo the exact merged scene.
// c. The draft and the person both rename the camera, differently: the merge is refused (rule D3,
//    naming the field), changes nothing, and the draft is discarded.
// d. The agent's draft only parents the cube to the light while the person deletes the light: the
//    scene's repair clears the dangling parent, so the comparison (which runs the repair) is empty
//    and the merge changes nothing: the version stays, no undo step is recorded, and the person's
//    next Undo takes back their deletion.
// e. A labelled checkpoint of the saved scene; a rename after it; the checkpoint restored: one Undo
//    step of the person's, whose Undo brings the rename back.
// node tests/drafts.mjs [chromium|webkit]
import assert from 'node:assert/strict'
import { chromium, webkit } from 'playwright'
import { createServer } from 'vite'

const which = process.argv[2] ?? 'chromium'
const server = await createServer({ root: new URL('..', import.meta.url).pathname, configFile: new URL('../vite.config.ts', import.meta.url).pathname, server: { port: 0, host: '127.0.0.1' }, logLevel: 'error' })
await server.listen()
const browser = await (which === 'webkit' ? webkit : chromium).launch()
const context = await browser.newContext({ viewport: { width: 1440, height: 900 } })
// Drafts do not need the GPU viewport: the software one draws the same scene (flow.mjs's fallback).
await context.addInitScript(() => window.localStorage.setItem('kition.scene.gl', 'off'))
const page = await context.newPage()
const kit = page.frameLocator('#kit')
const errors = []
page.on('pageerror', (error) => errors.push(error.message))
const until = async (check, message, timeout = 30000) => {
  const end = Date.now() + timeout
  while (Date.now() < end) {
    if (await check().catch(() => false)) return
    await page.waitForTimeout(100)
  }
  assert.fail(typeof message === 'function' ? await message() : message)
}
const passed = (name) => console.log(`PASS ${which}: ${name}`)
/** The scene as the editor answers it (`ai/inspect`), or (`draft`) the agent's draft of it. */
const details = async (draft = false) => (await page.evaluate(async (draft) => window.devHost.connection().ai.inspect(draft ? { draft: true } : { origin: 'system' }), draft)).details
const names = async (draft = false) => (await details(draft)).objects.map((item) => item.name).sort()
const named = async (name, draft = false) => (await details(draft)).objects.find((item) => item.name === name)
/** The objects with every field the editor answers: equal objects are the same scene. */
const objects = async () => JSON.stringify((await details()).objects)
/** The label of the person's next Undo (null when there is none). */
const nextUndo = async () => (await details()).undo ?? null
/** The KDM state's version, base64. */
const version = () =>
  page.evaluate(async () => {
    const bytes = new Uint8Array(await window.devHost.connection().kdmState.version())
    return btoa(String.fromCharCode(...bytes))
  })
/** Runs one command on the agent's draft; answers its result. */
const drafted = async (command, params) => {
  const answer = await page.evaluate(async ({ command, params }) => window.devHost.connection().ai.run([{ command, params }], false, { draft: true }), { command, params })
  assert.ok(answer.completed?.length === 1, `the draft runs ${command}: ${JSON.stringify(answer).slice(0, 400)}`)
  return answer.completed[0].result
}
const merge = () => page.evaluate(() => window.devHost.connection().draft.merge({ kind: 'agent', principal: 'agent:test' }))
const compare = () => page.evaluate(() => window.devHost.connection().draft.compare({ maxSize: 128 }))
/** The outliner's rows as the person sees them. */
const rows = async () => (await kit.locator('[data-testid="scene-outliner-item"]').evaluateAll((items) => items.map((item) => item.dataset.name))).sort()
const row = (name) => kit.locator(`[data-testid="scene-outliner-item"][data-name="${name}"] .scene-outliner-name`)
/** The person renames an object by a double click on its outliner row. */
const renameByHand = async (from, to) => {
  await row(from).dblclick()
  const field = kit.getByTestId('scene-rename')
  await field.waitFor()
  await field.fill(to)
  await field.press('Enter')
  await until(async () => (await named(to)) != null && (await rows()).includes(to), async () => `the person renames ${from} to ${to}: ${JSON.stringify(await rows())}`)
}
/** The person deletes an object: a click on its outliner row, then Delete. */
const deleteByHand = async (name) => {
  await row(name).click()
  await until(async () => {
    const state = await details()
    return state.selection.objects.length === 1 && state.selection.objects[0] === (await named(name))?.id
  }, `a click on the ${name} row selects it`)
  await page.keyboard.press('Delete')
  await until(async () => (await named(name)) == null && !(await rows()).includes(name), `Delete removes ${name}`)
}
// Undo and Redo are rows of the Edit menu in the redesigned frame (the top bar has no buttons).
const press = async (name) => {
  const row = kit.getByTestId(`scene-cmd-edit.${name}`)
  await until(async () => {
    await kit.getByTestId('scene-menu-Edit').click()
    if (await row.isEnabled()) return true
    await kit.locator('.kui-app').first().press('Escape')
    return false
  }, `${name} is enabled`)
  await row.click()
}
const isEmpty = (summary) => Object.values(summary ?? {}).every((value) => !Array.isArray(value) || value.length === 0)
let failures = 0

try {
  await page.goto(`http://127.0.0.1:${server.httpServer.address().port}/dev.html?locale=en-US&kdm-state=1&checkpoints=1`)
  await page.waitForFunction(() => document.getElementById('status')?.textContent?.includes(' open in '), null, { timeout: 90000 })
  await kit.locator('[data-testid="scene-viewport"][data-ready="true"]').waitFor({ timeout: 60000 })
  await until(async () => JSON.stringify(await rows()) === JSON.stringify(['Camera', 'Cube', 'Light']), async () => `the outliner lists the sample scene: ${JSON.stringify(await rows())}`)
  const file = await page.evaluate(() => [...window.devHost.files.keys()].find((name) => /\.kscene$/i.test(name)))
  assert.ok(file, 'the sample is open as a .kscene')

  // a. The agent drafts a sphere; the scene does not show it.
  await drafted('mesh.add', { shape: 'uvSphere', name: 'Drafted', location: [0, 0, 3] })
  assert.ok((await names(true)).includes('Drafted'), 'the draft holds the agent\'s sphere')
  assert.ok(!(await names()).includes('Drafted'), 'the scene does not, yet')
  // The comparison lists the sphere and changes nothing in the scene.
  const atCompare = await version()
  const compared = await compare()
  assert.ok(compared.summary.created.some((change) => change.type === 'Object'), `the comparison lists the draft's object: ${JSON.stringify(compared.summary).slice(0, 400)}`)
  assert.equal(await version(), atCompare, 'comparing changes nothing')
  assert.ok(!(await rows()).includes('Drafted'), 'the outliner does not show the draft\'s sphere')
  // The person renames the camera meanwhile, then accepts the draft (the host passes the agent's origin).
  await renameByHand('Camera', 'Shot')
  const beforeMerge = await objects()
  const merged = await merge()
  assert.equal(merged.merged, true, 'the draft merged')
  await until(async () => (await rows()).includes('Drafted'), async () => `the outliner shows the merged sphere: ${JSON.stringify(await rows())}`)
  assert.deepEqual(await names(), ['Cube', 'Drafted', 'Light', 'Shot'], 'the person\'s rename stays')
  assert.equal(await nextUndo(), 'Merge Draft', 'the next Undo is the merge')
  const afterMerge = await objects()
  passed('a draft compared and merged keeps the person\'s edit made meanwhile')

  // b. One Undo gives back the exact scene before the merge; Redo the merged one.
  await press('undo')
  await until(async () => !(await rows()).includes('Drafted'), 'Undo takes the draft back')
  assert.equal(await objects(), beforeMerge, 'one Undo gives back the exact scene before the merge')
  assert.notEqual(await nextUndo(), 'Merge Draft', 'the merge was one step')
  await press('redo')
  await until(async () => (await rows()).includes('Drafted'), 'Redo brings the draft back')
  assert.equal(await objects(), afterMerge, 'Redo gives back the exact merged scene')
  passed('one Undo takes the merged draft back whole, Redo brings it again')

  // c. The draft and the person both rename the camera: the merge is refused and says why.
  await drafted('object.set', { ids: [`object:${(await named('Shot')).id}`], name: 'Agent shot' })
  assert.ok((await names(true)).includes('Agent shot'), 'the draft renames the camera')
  await renameByHand('Shot', 'Hand shot')
  const [atRefusal, shownAtRefusal, undoAtRefusal] = [await version(), await objects(), await nextUndo()]
  const refusal = await page.evaluate(async () => {
    try {
      await window.devHost.connection().draft.merge({ kind: 'agent', principal: 'agent:test' })
      return null
    } catch (error) {
      return String(error?.message ?? error)
    }
  })
  assert.ok(refusal, 'the conflicting draft is refused')
  assert.match(refusal, /stale/, `the refusal says the draft is stale: ${refusal}`)
  assert.match(refusal, /\.name\b/, `the refusal names the field both sides changed: ${refusal}`)
  assert.match(refusal, /rule D3/, `the refusal names the rule: ${refusal}`)
  assert.equal(await version(), atRefusal, 'a refused merge changes nothing')
  assert.equal(await objects(), shownAtRefusal, 'the scene is as the person left it')
  assert.equal(await nextUndo(), undoAtRefusal, 'a refused merge records no step')
  assert.ok((await rows()).includes('Hand shot') && !(await rows()).includes('Agent shot'))
  const discarded = await page.evaluate(() => window.devHost.connection().draft.discard())
  assert.equal(discarded.state, 'none', 'the refused draft is discarded')
  passed('a draft that renames what the person renamed is refused, naming it')

  // d. The agent parents the cube to the light on its draft; the person deletes the light meanwhile.
  await drafted('object.parent', { ids: [`object:${(await named('Cube')).id}`], parent: `object:${(await named('Light')).id}` })
  assert.equal((await named('Cube', true))?.parent, (await named('Light', true))?.id, 'the draft parents the cube to the light')
  await deleteByHand('Light')
  const deletion = await nextUndo()
  assert.ok(typeof deletion === 'string' && deletion !== 'Merge Draft', `the deletion is the person's next Undo: ${deletion}`)
  const [atNoChange, shownAtNoChange] = [await version(), await objects()]
  // The comparison runs the scene's repair (the dangling parent cleared), as the merge does: nothing.
  const preview = await compare()
  assert.ok(isEmpty(preview.summary), `the comparison of a draft the repair takes back is empty: ${JSON.stringify(preview.summary).slice(0, 400)}`)
  const unchanged = await merge()
  assert.equal(unchanged.merged, true, 'the draft is accepted')
  assert.ok(isEmpty(unchanged.summary), `the merge answers an empty summary: ${JSON.stringify(unchanged.summary).slice(0, 400)}`)
  assert.equal(await version(), atNoChange, 'a merge that changes nothing keeps the version')
  assert.equal(await objects(), shownAtNoChange, 'the scene is unchanged')
  assert.equal((await named('Cube'))?.parent, undefined, 'the cube has no parent')
  assert.equal(await nextUndo(), deletion, 'no undo step is recorded: the next Undo is still the deletion')
  await press('undo')
  await until(async () => (await rows()).includes('Light'), 'the person\'s Undo takes back their deletion')
  assert.equal((await named('Cube'))?.parent, undefined, 'the cube still has no parent')
  passed('a merge the repair takes back changes nothing and leaves no undo step')

  // e. A labelled checkpoint of the saved scene; a rename after it; the checkpoint restored; Undo.
  const fileVersion = () => page.evaluate((name) => window.devHost.files.get(name)?.version ?? 0, file)
  const saved = await fileVersion()
  await page.evaluate(() => window.devHost.connection().save())
  await until(async () => (await fileVersion()) > saved, 'saved through the host')
  await until(() => page.evaluate((name) => window.devHost.history.kdmState(name) !== null, file), 'the KDM state is stored with the save')
  const checkpoint = await page.evaluate(() => window.devHost.recordCheckpoint({ origin: 'save', label: 'Before the lamp' }))
  assert.ok(checkpoint?.id, 'a checkpoint is recorded')
  const listed = await page.evaluate((name) => window.devHost.history.checkpoints(name), file)
  assert.ok(listed.some((entry) => entry.id === checkpoint.id && entry.label === 'Before the lamp'), `the checkpoint is listed with its label: ${JSON.stringify(listed)}`)
  const atCheckpoint = await objects()
  await renameByHand('Light', 'Lamp')
  const later = await objects()
  await page.evaluate((id) => window.devHost.restoreCheckpoint(id), checkpoint.id)
  await until(async () => (await rows()).includes('Light') && !(await rows()).includes('Lamp'), async () => `the restore gives back the checkpoint's names: ${JSON.stringify(await rows())}`)
  assert.equal(await objects(), atCheckpoint, 'the scene is the checkpoint\'s')
  assert.equal(await nextUndo(), 'Restore Version', 'the restore is the next Undo')
  await press('undo')
  await until(async () => (await rows()).includes('Lamp'), 'Undo takes the restore back')
  assert.equal(await objects(), later, 'one Undo gives back the scene before the restore')
  passed('a restored checkpoint is one step of the person\'s Undo')
  assert.deepEqual(errors, [], 'no page errors')
} catch (error) {
  failures += 1
  console.log(`FAIL ${which}: ${error instanceof Error ? error.message.split('\n')[0] : String(error)}`)
  await page.screenshot({ path: `test-results/drafts-${which}.png` }).catch(() => undefined)
} finally {
  if (errors.length) console.log(`page errors:\n${errors.slice(0, 8).join('\n')}`)
  await browser.close()
  await server.close()
}
process.exit(failures ? 1 : 0)

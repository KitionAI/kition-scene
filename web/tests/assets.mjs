// The scene's attachments and the host's asset store, without a browser: node tests/assets.mjs.
// A saved scene names its meshes and images, so the file is taken only once the host keeps every
// one of them, and the save fails with the person's sentence while one is not; what the host did
// not take, or did not have yet (a collaborator's bytes), is tried again by a timer, and once the
// tries have ended the editor is told that something is missing (web/src/assets.ts).
import { createHash } from 'node:crypto'
import { readFileSync } from 'node:fs'
import { mock } from 'node:test'
import { AssetsNotKept, SceneAssets, keepImage } from '../src/assets.ts'

let failures = 0
const step = (name, ok, detail = '') => {
  if (!ok) failures += 1
  console.log(`${ok ? 'PASS' : 'FAIL'} ${name}${detail ? ` - ${detail}` : ''}`)
}

mock.timers.enable({ apis: ['setTimeout'] })
/** Lets every promise that can go on do so. */
const settle = async () => {
  for (let i = 0; i < 200; i += 1) await Promise.resolve()
}
const after = async (ms) => {
  mock.timers.tick(ms)
  await settle()
}

const part = (text) => {
  const bytes = new TextEncoder().encode(text)
  return { ref: `kition-asset:${createHash('sha256').update(bytes).digest('hex')}`, bytes }
}

/** A host's store: `fails()` puts fail, `keeps: false` offers no assets. */
function host({ keeps = true, fails = () => false } = {}) {
  const kept = new Map()
  const calls = { put: 0, get: 0 }
  return {
    kept,
    calls,
    store: {
      keeps: () => keeps,
      put: async (bytes) => {
        calls.put += 1
        if (fails()) throw new Error('the disk is full')
        const ref = `kition-asset:${createHash('sha256').update(bytes).digest('hex')}`
        kept.set(ref, bytes.slice())
        return ref
      },
      get: async (ref) => {
        calls.get += 1
        const bytes = kept.get(ref)
        return bytes ? { bytes: bytes.slice().buffer, mime: 'application/octet-stream' } : null
      },
    },
  }
}

/** An engine that names `named` and holds the bytes of `held`; `carries`: its saves are packages. */
function engine(named, held, carries = false) {
  const bytes = new Map(held.map((item) => [item.ref, item.bytes]))
  return {
    bytes,
    engine: {
      assets: async () => named.map(({ ref }) => ({ asset: ref, mime: 'application/octet-stream' })),
      carries: async () => carries,
      bytes: async (ref) => bytes.get(ref) ?? new Uint8Array(),
      wanted: async () => named.map(({ ref }) => ref).filter((ref) => !bytes.has(ref)),
      give: async () => {
        for (const { ref, bytes: data } of named) if (!bytes.has(ref)) bytes.set(ref, data)
        return true
      },
    },
  }
}

const cube = part('a cube')
const wood = part('a wood picture')
const notKept = (count) => `${count} not kept`

// A save waits for the puts it needs.
{
  const { store, kept } = host()
  const slow = { ...store, put: async (...args) => {
    await new Promise((resolve) => setTimeout(resolve, 1000))
    return store.put(...args)
  } }
  const assets = new SceneAssets(slow, engine([cube, wood], [cube, wood]).engine)
  let saved = null
  void assets.saved(async () => 'the file', notKept).then((file) => (saved = file))
  await settle()
  step('a save waits while the host is still taking a mesh', saved === null)
  await after(1000)
  step('the file is given once the host keeps all it names', saved === 'the file' && kept.size === 2, `${saved}, ${kept.size} kept`)
}

// A put that fails fails the save, and is tried again without a further edit.
{
  let full = true
  const { store, kept, calls } = host({ fails: () => full })
  const assets = new SceneAssets(store, engine([cube, wood], [cube, wood]).engine)
  const error = await assets.saved(async () => 'the file', notKept).then(() => null, (thrown) => thrown)
  step('a save whose mesh the host did not take fails', error instanceof AssetsNotKept && error.message === '2 not kept', String(error))
  await assets.sync()
  const tried = calls.put
  full = false
  await after(60_000)
  step('what the host did not take is put again by a timer', kept.size === 2 && calls.put === tried + 2, `${kept.size} kept, ${calls.put - tried} puts`)
  step('the next save goes through', (await assets.saved(async () => 'the file', notKept)) === 'the file')
  const done = calls.put
  await after(600_000)
  step('nothing is put twice', calls.put === done)
  assets.close()
}

// A host that has stopped answering: the save fails instead of waiting for ever, after one wait
// however much there is to put, and goes through once the host answers again.
{
  const { store, kept } = host()
  let answers = false
  const asked = []
  const silent = { ...store, put: (...args) => {
    asked.push(answers)
    return answers ? store.put(...args) : new Promise(() => undefined)
  } }
  const parts = Array.from({ length: 40 }, (_, i) => part(`part ${i}`))
  const assets = new SceneAssets(silent, engine(parts, parts).engine)
  let error = null
  void assets.saved(async () => 'the file', notKept).catch((thrown) => (error = thrown))
  await settle()
  await after(29_000)
  step('a save gives the host time to answer', error === null)
  await after(2_000)
  step('a save the host never answers for fails', error instanceof AssetsNotKept && error.message === '40 not kept' && asked.length === 8, `${error}, ${asked.length} puts`)
  // It may still answer for those: they are not sent beside themselves, until they count as lost.
  answers = true
  let again = null
  void assets.saved(async () => 'the file', notKept).catch((thrown) => (again = thrown))
  await settle()
  await after(31_000)
  step('the next save waits for the same puts and sends none of them twice', again instanceof AssetsNotKept && asked.length === 8, `${again}, ${asked.length} puts`)
  for (let i = 0; i < 40; i += 1) await after(10_000)
  step('what the host never answers for is sent again after a long while', kept.size === 40 && asked.length === 48, `${kept.size} kept, ${asked.length} puts`)
  step('and the save goes through', (await assets.saved(async () => 'the file', notKept)) === 'the file')
  assets.close()
}

// A slow host: a save run again while the first put is open waits for that one.
{
  const { store, kept } = host()
  let sent = 0
  const slow = { ...store, put: async (...args) => {
    sent += 1
    await new Promise((resolve) => setTimeout(resolve, 45_000))
    return store.put(...args)
  } }
  const assets = new SceneAssets(slow, engine([cube], [cube]).engine)
  let error = null
  void assets.saved(async () => 'the file', notKept).catch((thrown) => (error = thrown))
  await settle()
  await after(31_000)
  let saved = null
  void assets.saved(async () => 'the file', notKept).then((file) => (saved = file))
  await settle()
  step('a save run again does not send a mesh beside itself', error instanceof AssetsNotKept && saved === null && sent === 1, `${error}, ${sent} puts`)
  await after(14_001)
  step('and goes through when the first put is answered', saved === 'the file' && kept.size === 1 && sent === 1, `${saved}, ${sent} puts`)
  assets.close()
}

// The first put that is late ends the save, whatever a larger one beside it may still take.
{
  const { store, kept } = host()
  const large = part('y'.repeat(8_000_000))
  let sent = 0
  const slow = { ...store, put: async (bytes, ...args) => {
    sent += 1
    await new Promise((resolve) => setTimeout(resolve, bytes.byteLength > 1000 ? 60_000 : 40_000))
    return store.put(bytes, ...args)
  } }
  const assets = new SceneAssets(slow, engine([large, cube], [large, cube]).engine)
  let error = null
  void assets.saved(async () => 'the file', notKept).catch((thrown) => (error = thrown))
  await settle()
  await after(31_000)
  step('a small mesh that is late ends the save beside a large picture', error instanceof AssetsNotKept && error.message === '2 not kept', String(error))
  await after(10_000)
  await after(20_000)
  step('both answers count when they come', kept.size === 2 && (await assets.saved(async () => 'the file', notKept)) === 'the file' && sent === 2, `${kept.size} kept, ${sent} puts`)
  assets.close()
}

// A large picture may take longer, and one that comes after its time counts all the same.
{
  const { store, kept, calls } = host()
  const large = part('x'.repeat(4_000_000))
  let wait = 45_000
  const slow = { ...store, put: async (...args) => {
    await new Promise((resolve) => setTimeout(resolve, wait))
    return store.put(...args)
  } }
  const assets = new SceneAssets(slow, engine([large], [large]).engine)
  let saved = null
  void assets.saved(async () => 'the file', notKept).then((file) => (saved = file))
  await settle()
  await after(45_000)
  step('a large picture may take longer than half a minute', saved === 'the file' && kept.size === 1, `${saved}`)

  wait = 60_000
  const other = new SceneAssets(slow, engine([large], [large]).engine)
  let error = null
  void other.saved(async () => 'the file', notKept).catch((thrown) => (error = thrown))
  await settle()
  await after(50_001)
  step('but not without end', error instanceof AssetsNotKept, String(error))
  other.close()
  await after(10_000)
  const puts = calls.put
  step('one that arrives late is kept', (await other.saved(async () => 'the file', notKept)) === 'the file' && calls.put === puts, `${calls.put - puts} puts`)
}

// The timer goes on while the host takes nothing, and stops with the document.
{
  const { store, calls } = host({ fails: () => true })
  const assets = new SceneAssets(store, engine([cube], [cube]).engine)
  await assets.sync()
  for (let i = 0; i < 10; i += 1) await after(60_000)
  step('a refused mesh is tried for as long as it is not kept', calls.put === 11, `${calls.put} puts`)
  assets.close()
  await after(600_000)
  step('a closed document tries no more', calls.put === 11, `${calls.put} puts`)
}

// Bytes that are nowhere here do not hold a save up: the file named them before.
{
  const { store } = host()
  const assets = new SceneAssets(store, engine([cube, wood], [cube]).engine)
  step('a scene opened without a picture still saves', (await assets.saved(async () => 'the file', notKept)) === 'the file')
}

// A scene opened from a package: the file carries the bytes, whatever the host does not take.
{
  const { store, calls } = host({ fails: () => true })
  const assets = new SceneAssets(store, engine([cube, wood], [cube, wood], true).engine)
  step('a file that carries what the host did not take is written', (await assets.saved(async () => 'the package', notKept)) === 'the package')
  await assets.sync()
  step('and the host is still asked to keep it, for the others who open the scene', calls.put === 2, `${calls.put} puts`)
  assets.close()
}

// An image a panel kept before it set it is in the store: no save puts it again.
{
  const { store, calls } = host()
  const assets = new SceneAssets(store, engine([cube, wood], [cube, wood]).engine)
  assets.keptAlready(await keepImage(store, wood.bytes, 'no store here', 'wood.png'))
  const puts = calls.put
  step('an image a panel kept is not put again', (await assets.saved(async () => 'the file', notKept)) === 'the file' && calls.put === puts + 1, `${calls.put - puts} puts`)
}

// A host that keeps no assets: the file carries them, nothing waits.
{
  const { store, calls } = host({ keeps: false })
  const assets = new SceneAssets(store, engine([cube], [cube]).engine)
  step('a host without assets is handed the file', (await assets.saved(async () => 'the package', notKept)) === 'the package' && calls.put === 0)
}

// A collaborator's mesh that reaches the host after the change that names it.
{
  const { store, kept } = host()
  const heard = []
  const assets = new SceneAssets(store, engine([cube], []).engine, (news) => heard.push(news))
  await assets.sync()
  step('nothing is said while the tries go on', heard.length === 1 && !heard[0].missing && !heard[0].took, JSON.stringify(heard))
  kept.set(cube.ref, cube.bytes)
  await after(2_000)
  step('a mesh that came to the host later is read by a timer', heard.length === 2 && heard[1].took && !heard[1].missing, JSON.stringify(heard))
  await after(600_000)
  step('and asked for no more', heard.length === 2)
}

// Bytes that never come.
{
  const { store, calls } = host()
  const heard = []
  const assets = new SceneAssets(store, engine([cube, wood], [cube]).engine, (news) => heard.push(news))
  await assets.sync()
  for (let i = 0; i < 5; i += 1) await after(20_000)
  step('the tries to read end, and then the editor is told', heard.at(-1).missing && heard.slice(0, -1).every((news) => !news.missing), JSON.stringify(heard))
  const tries = calls.get
  step('a few tries, not more', tries === 4, `${tries} gets`)
  await after(600_000)
  step('the host is not asked over and over', calls.get === tries)
  await assets.sync()
  step('an edit asks once more and still says so', calls.get === tries + 1 && heard.at(-1).missing)
}

// A host that stops answering reads: a round ends all the same, what it is waiting for is not asked
// for a second time beside itself, and an answer that comes late is taken.
{
  const { store, kept, calls } = host()
  const parts = Array.from({ length: 40 }, (_, i) => part(`read ${i}`))
  for (const { ref, bytes } of parts) kept.set(ref, bytes)
  let wait = 100_000
  const slow = { ...store, get: async (ref) => {
    const answer = await store.get(ref)
    await new Promise((resolve) => setTimeout(resolve, wait))
    return answer
  } }
  const heard = []
  const scene = engine(parts, [])
  // One bundle holds what was read: the engine takes those and no other.
  scene.engine.give = async (bundle) => {
    let took = false
    for (let at = 0; at < bundle.byteLength; ) {
      const ref = `kition-asset:${new TextDecoder().decode(bundle.slice(at, at + 64))}`
      const size = Number(new DataView(bundle.buffer, bundle.byteOffset).getBigUint64(at + 64, true))
      scene.bytes.set(ref, bundle.slice(at + 72, at + 72 + size))
      at += 72 + size
      took = true
    }
    return took
  }
  const assets = new SceneAssets(slow, scene.engine, (news) => heard.push(news))
  let ended = null
  void assets.sync().then((took) => (ended = took))
  await settle()
  await after(59_000)
  step('a round gives the host time to answer', ended === null && calls.get === 8, `${calls.get} gets`)
  await after(1_000)
  step('a round ends without the answer', ended === false && heard.length === 1 && !heard[0].took && calls.get === 8, `${ended}, ${calls.get} gets`)
  await after(2_000)
  step('the next one does not ask for the same twice', calls.get === 8, `${calls.get} gets`)
  wait = 0
  await after(38_000)
  await after(0)
  await after(0)
  for (let i = 0; i < 20; i += 1) await after(1)
  step('a late answer is taken, and the rest is asked for', scene.bytes.size === 40 && calls.get === 40, `${scene.bytes.size} taken, ${calls.get} gets`)
  step('and the editor is told', heard.at(-1).took && !heard.at(-1).missing, JSON.stringify(heard.at(-1)))
  assets.close()
}

// A read that is never answered counts as lost in the end; a closed document takes nothing more.
{
  const { store, kept } = host()
  kept.set(cube.ref, cube.bytes)
  let gets = 0
  let answer = null
  const silent = { ...store, get: (ref) => {
    gets += 1
    return new Promise((resolve) => (answer = () => resolve({ bytes: kept.get(ref).slice().buffer, mime: '' })))
  } }
  const heard = []
  const scene = engine([cube], [])
  const assets = new SceneAssets(silent, scene.engine, (news) => heard.push(news))
  void assets.sync()
  await settle()
  for (let i = 0; i < 30; i += 1) await after(10_000)
  step('the tries end without an answer, and the editor is told', gets === 1 && heard.at(-1).missing, `${gets} gets, ${JSON.stringify(heard.at(-1))}`)
  for (let i = 0; i < 31; i += 1) await after(10_000)
  void assets.sync()
  await settle()
  step('a read lost long ago is asked for again', gets === 2, `${gets} gets`)
  assets.close()
  await after(60_000)
  answer()
  await settle()
  step('a closed document takes no late answer', scene.bytes.size === 0)
}

// A host with no assets at all: a scene that names bytes is told of too.
{
  const heard = []
  const assets = new SceneAssets(host({ keeps: false }).store, engine([cube], []).engine, (news) => heard.push(news))
  await assets.sync()
  for (let i = 0; i < 5; i += 1) await after(20_000)
  step('a scene opened where no assets are kept says what is missing', heard.at(-1).missing)
}

const strings = readFileSync(new URL('../src/strings.ts', import.meta.url), 'utf8')
for (const key of ['assetsMissingTitle', 'assetsMissing', 'assetsNotKept'])
  step(`${key} is said in both of the editor's languages`, strings.match(new RegExp(`^  ${key}: '.+',$`, 'gm'))?.length === 2)

if (failures) process.exit(1)

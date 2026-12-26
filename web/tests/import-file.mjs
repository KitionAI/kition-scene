// A picked model file and the files it names, without a browser: node tests/import-file.mjs.
// The engine reads an import as a file of a folder: the picked file and what a glTF file needs
// beside it (its buffers, and the images its materials show) are read through the host and lent for
// the run, then taken back; a part that cannot be read is not lent, so the engine's refusal names
// it, and a file that names too many or too large ones is refused before the engine runs
// (web/src/importFile.ts; what the engine does with them is bindings/wasm/tests/formats.rs).
import { readFileSync } from 'node:fs'
import { MOST_BYTES, MOST_PARTS, gltfParts, importModel } from '../src/importFile.ts'

let failures = 0
const step = (name, ok, detail = '') => {
  if (!ok) failures += 1
  console.log(`${ok ? 'PASS' : 'FAIL'} ${name}${detail ? ` - ${detail}` : ''}`)
}
const same = (a, b) => JSON.stringify(a) === JSON.stringify(b)
const buffer = (text) => new TextEncoder().encode(text).buffer

const IMAGES = [
  { uri: 'textures/red%20brick.png' },
  { uri: 'textures/red%20brick.png' },
  { bufferView: 0 },
  { uri: './a/b.jpg' },
  { uri: '../outside.png' },
  { uri: 'https://example.com/x.png' },
]
const gltf = buffer(
  JSON.stringify({
    asset: { version: '2.0' },
    buffers: [{ uri: 'house.bin', byteLength: 4 }, { uri: 'data:application/octet-stream;base64,AAAA', byteLength: 3 }],
    materials: [
      { pbrMetallicRoughness: { baseColorTexture: { index: 0 }, metallicRoughnessTexture: { index: 1 } }, normalTexture: { index: 2 } },
      { emissiveTexture: { index: 3 }, occlusionTexture: { index: 4 }, normalTexture: { index: 5 }, name: 'Brick' },
      { normalTexture: { index: 40 }, emissiveTexture: null },
    ],
    textures: IMAGES.map((_, source) => ({ source })),
    images: [...IMAGES, { uri: 'textures/shown-nowhere.png' }],
  }),
)
step('the parts are the files it needs beside it, once each', same(gltfParts(gltf).sort(), ['a/b.jpg', 'house.bin', 'textures/red brick.png']), JSON.stringify(gltfParts(gltf)))
step('a file that is no glTF names none', same(gltfParts(buffer('not json')), []) && same(gltfParts(buffer('null')), []))

// A .glb: its first chunk is the JSON.
const json = new TextEncoder().encode('{"materials":[{"emissiveTexture":{"index":0}}],"textures":[{"source":0}],"images":[{"uri":"sky.png"}]} ')
const glb = new Uint8Array(20 + json.length)
const view = new DataView(glb.buffer)
for (const [at, value] of [[0, 0x46546c67], [4, 2], [8, glb.length], [12, json.length], [16, 0x4e4f534a]]) view.setUint32(at, value, true)
glb.set(json, 20)
step('a .glb names its parts too', same(gltfParts(glb.buffer), ['sky.png']))

// A texture may show a WebP picture, alone or with another for programs that do not read it.
const webp = buffer(
  JSON.stringify({
    materials: [{ pbrMetallicRoughness: { baseColorTexture: { index: 0 } }, normalTexture: { index: 1 }, emissiveTexture: { index: 2 } }],
    textures: [
      { extensions: { EXT_texture_webp: { source: 0 } } },
      { source: 1, extensions: { EXT_texture_webp: { source: 2 } } },
      { source: 1, extensions: null },
    ],
    images: [{ uri: 'wood.webp' }, { uri: 'dents.png' }, { uri: 'dents.webp' }, { uri: 'unused.webp' }],
  }),
)
step('WebP pictures are among the parts, once each', same(gltfParts(webp).sort(), ['dents.png', 'dents.webp', 'wood.webp']), JSON.stringify(gltfParts(webp)))

/** A workspace of `files`, and the engine's lent files as `run` finds them. */
function workspace(files) {
  const lent = new Map()
  const read = []
  const seen = {}
  return {
    lent,
    read,
    seen,
    steps: {
      read: async (path) => {
        read.push(path)
        if (!(path in files)) throw new Error(`${path} is not in the workspace`)
        return files[path].slice(0)
      },
      lend: async (name, bytes) => {
        if (!name.startsWith('fh_')) throw new Error(`${name} is not a file handle`)
        if (bytes) lent.set(name, bytes)
        else lent.delete(name)
      },
      run: async (path) => {
        const folder = path.slice(0, path.lastIndexOf('/') + 1)
        seen.path = path.slice(folder.length)
        seen.files = [...lent.keys()].map((name) => name.slice(folder.length)).sort()
        return 'imported'
      },
      tooLarge: (count, megabytes) => `more than ${count} files or ${megabytes} MB`,
    },
  }
}

{
  const { steps, lent, read, seen } = workspace({ 'models/house.gltf': gltf, 'models/house.bin': buffer('data'), 'models/textures/red brick.png': buffer('png'), 'models/a/b.jpg': buffer('jpg') })
  const answer = await importModel('models/house.gltf', steps)
  step('the engine gets the file with its buffer and pictures', answer === 'imported' && seen.path === 'house.gltf' && same(seen.files, ['a/b.jpg', 'house.bin', 'house.gltf', 'textures/red brick.png']), JSON.stringify(seen))
  step('they are read from the picked file’s folder', read.every((path) => path.startsWith('models/')), read.join(', '))
  step('nothing stays lent', lent.size === 0)
}
{
  const { steps, lent, seen } = workspace({ 'house.gltf': gltf, 'house.bin': buffer('data'), 'a/b.jpg': buffer('jpg') })
  await importModel('house.gltf', steps)
  step('a part that cannot be read is left for the engine to name', same(seen.files, ['a/b.jpg', 'house.bin', 'house.gltf']), JSON.stringify(seen))
  const refused = await importModel('house.gltf', { ...steps, run: () => Promise.reject(new Error('the image textures/red%20brick.png cannot be read')) }).then(() => null, (error) => error.message)
  step('a refused import says so and takes the files back', refused?.includes('red%20brick') && lent.size === 0, refused)
}
{
  const { steps, read, seen } = workspace({ 'car.fbx': buffer('{"images":[{"uri":"x.png"}]}') })
  await importModel('car.fbx', steps)
  step('another format is lent alone', same(seen.files, ['car.fbx']) && same(read, ['car.fbx']))
}

// What of the file the engine left out is told to the person, once the file is in.
for (const answer of ['{"objects":[4],"warning":"Pictures left out: Bark."}', { objects: [4], warning: 'Pictures left out: Bark.' }, '{"objects":[4]}']) {
  const { steps, lent } = workspace({ 'house.fbx': buffer('data') })
  const told = []
  const answered = await importModel('house.fbx', { ...steps, run: async () => answer, leftOut: (what) => told.push(what) })
  const said = JSON.stringify(answer).includes('warning') ? ['Pictures left out: Bark.'] : []
  step('the person hears what was left out, or nothing', same(told, said) && answered === answer && lent.size === 0, told.join(' '))
}

/** A glTF file that names `count` buffers beside it, and the workspace that holds them. */
const many = (count, bytes = buffer('data')) => {
  const names = Array.from({ length: count }, (_, i) => `part${i}.bin`)
  const file = buffer(JSON.stringify({ asset: { version: '2.0' }, buffers: names.map((uri) => ({ uri, byteLength: 4 })) }))
  return { names, files: { 'house.gltf': file, ...Object.fromEntries(names.map((name) => [name, bytes])) } }
}
const failure = (promise) => promise.then(() => null, (error) => error.message)
{
  const { steps, lent, read } = workspace(many(MOST_PARTS + 1).files)
  const refused = await failure(importModel('house.gltf', steps))
  step('a file that names too many others is refused before any is read', refused === 'more than 256 files or 512 MB' && same(read, ['house.gltf']) && lent.size === 0, refused)
  const { steps: fits } = workspace(many(MOST_PARTS).files)
  step('as many as fit are lent', (await importModel('house.gltf', fits)) === 'imported')
}
{
  // Bytes that say how many they are, without holding them.
  const { steps, lent, seen } = workspace(many(3, { byteLength: MOST_BYTES / 2, slice: () => ({ byteLength: MOST_BYTES / 2 }) }).files)
  const refused = await failure(importModel('house.gltf', steps))
  step('files too large together are refused, and none stays lent', refused === 'more than 256 files or 512 MB' && !seen.path && lent.size === 0, refused)
}
{
  // The engine takes no more after the second file, while the other reads are still going on.
  const { names, files } = many(20)
  const { steps, lent, read, seen } = workspace(files)
  let given = 0
  const refused = await failure(
    importModel('house.gltf', {
      ...steps,
      read: async (path) => {
        const bytes = await steps.read(path)
        for (let turn = 0; turn < names.indexOf(path) * 10; turn += 1) await Promise.resolve()
        return bytes
      },
      lend: async (name, bytes) => {
        if (bytes && (given += 1) > 2) throw new Error('out of memory')
        await steps.lend(name, bytes)
      },
    }),
  )
  const before = read.length
  await new Promise((resolve) => setTimeout(resolve, 20))
  step('a file the engine does not take ends the import with its error', refused === 'out of memory' && !seen.path, refused)
  step('no other read starts after it, and nothing stays lent', before < names.length + 1 && read.length === before && lent.size === 0, `${read.length} read, ${lent.size} lent`)
}

const strings = readFileSync(new URL('../src/strings.ts', import.meta.url), 'utf8')
step("the refusal is said in both of the editor's languages", strings.match(/^ {2}importTooLarge: '.+',$/gm)?.length === 2)

if (failures) process.exit(1)

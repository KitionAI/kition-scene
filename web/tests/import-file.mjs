// A picked model file and the files it names, without a browser: node tests/import-file.mjs.
// The engine reads an import as a file of a folder: the picked file and what a glTF file names
// beside it (its buffers and images) are read through the host and lent for the run, then taken
// back; a part that cannot be read is not lent, so the engine's refusal names it
// (web/src/importFile.ts; what the engine does with them is bindings/wasm/tests/formats.rs).
import { gltfParts, importModel } from '../src/importFile.ts'

let failures = 0
const step = (name, ok, detail = '') => {
  if (!ok) failures += 1
  console.log(`${ok ? 'PASS' : 'FAIL'} ${name}${detail ? ` - ${detail}` : ''}`)
}
const same = (a, b) => JSON.stringify(a) === JSON.stringify(b)
const buffer = (text) => new TextEncoder().encode(text).buffer

const gltf = buffer(
  JSON.stringify({
    asset: { version: '2.0' },
    buffers: [{ uri: 'house.bin', byteLength: 4 }, { uri: 'data:application/octet-stream;base64,AAAA', byteLength: 3 }],
    images: [{ uri: 'textures/red%20brick.png' }, { uri: 'textures/red%20brick.png' }, { bufferView: 0 }, { uri: './a/b.jpg' }, { uri: '../outside.png' }, { uri: 'https://example.com/x.png' }],
  }),
)
step('the parts are the files beside it, once each', same(gltfParts(gltf), ['house.bin', 'textures/red brick.png', 'a/b.jpg']), JSON.stringify(gltfParts(gltf)))
step('a file that is no glTF names none', same(gltfParts(buffer('not json')), []) && same(gltfParts(buffer('null')), []))

// A .glb: its first chunk is the JSON.
const json = new TextEncoder().encode('{"images":[{"uri":"sky.png"}]} ')
const glb = new Uint8Array(20 + json.length)
const view = new DataView(glb.buffer)
for (const [at, value] of [[0, 0x46546c67], [4, 2], [8, glb.length], [12, json.length], [16, 0x4e4f534a]]) view.setUint32(at, value, true)
glb.set(json, 20)
step('a .glb names its parts too', same(gltfParts(glb.buffer), ['sky.png']))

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

if (failures) process.exit(1)

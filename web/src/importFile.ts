/**
 * Importing a model file the person picked: the engine reads it, and the files a glTF file names
 * beside it (its buffers, and the images its materials show), by a path as a file of a folder. They
 * are read through the host from the picked file's folder and lent to the engine under names of
 * their own for the run; a part that cannot be read is not lent, and the engine's refusal names it.
 * They are all in memory at once, so there is a most of them ([`MOST_PARTS`], [`MOST_BYTES`]).
 *
 * The host and the engine come in as plain functions, so this module runs without a browser.
 */

import type { LeftOutPart } from './leftOut.ts'

/** What the import asks of the host and the engine. */
export type ImportSteps = {
  /** A workspace file's bytes. */
  read(path: string): Promise<ArrayBuffer>
  /** Lends the engine a file's bytes under a name that starts with `fh_`; `null` takes them back. */
  lend(name: string, bytes: ArrayBuffer | null): Promise<void>
  /** Runs `file.import` on the lent file. */
  run(path: string): Promise<unknown>
  /** The person's sentence for a file that names more beside it than is lent. */
  tooLarge(files: number, megabytes: number): string
  /** Tells the person what of the file did not come in: its parts, or the engine's own words. */
  leftOut(what: LeftOutPart[] | string): void
}

/** The most files lent beside the picked one, and the most bytes in them together. */
export const MOST_PARTS = 256
export const MOST_BYTES = 512 * 1024 * 1024

/** Each import lends its files in a folder of its own, named as a file handle is (`fh_`). */
let imports = 0
/** How many parts are read at once. */
const AT_ONCE = 8

/** A relative URI as a path inside the file's folder, as the engine reads it; null for any other. */
function partPath(uri: string): string | null {
  if (uri.includes(':') || uri.startsWith('/') || uri.startsWith('\\')) return null
  let path: string
  try {
    path = decodeURIComponent(uri)
  } catch {
    return null
  }
  const steps = path.replaceAll('\\', '/').split('/').filter((step) => step && step !== '.')
  return steps.length && !steps.includes('..') ? steps.join('/') : null
}

/** The JSON of a glTF file: the whole `.gltf`, or the first chunk of a `.glb`. */
function gltfJson(bytes: ArrayBuffer): string {
  const view = new DataView(bytes)
  const binary = bytes.byteLength >= 20 && view.getUint32(0, true) === 0x46546c67
  return new TextDecoder().decode(binary ? bytes.slice(20, 20 + view.getUint32(12, true)) : bytes)
}

type Gltf = { buffers?: unknown; images?: unknown; textures?: unknown; materials?: unknown }

/** A glTF texture: the picture it shows, and one in WebP of its own or beside the other. */
type Texture = { source?: unknown; extensions?: { EXT_texture_webp?: { source?: unknown } | null } | null }

const listed = (value: unknown): unknown[] => (Array.isArray(value) ? (value as unknown[]) : [])

/** The images a glTF file's materials show, by their textures; the engine reads no other. */
function shownImages(json: Gltf): unknown[] {
  const [images, textures] = [listed(json.images), listed(json.textures)]
  const shown: unknown[] = []
  const within = [...listed(json.materials)]
  // What it holds is appended as it goes.
  for (const value of within) {
    if (typeof value !== 'object' || value === null) continue
    for (const [key, held] of Object.entries(value)) {
      within.push(held)
      if (!/texture$/i.test(key)) continue
      const texture = textures[Number((held as { index?: unknown } | null)?.index)] as Texture | null | undefined
      // The engine shows the WebP picture when it can, and else the other.
      for (const { source } of [texture?.extensions?.EXT_texture_webp ?? {}, texture ?? {}]) shown.push(images[Number(source)])
    }
  }
  return shown
}

/** The paths, from its folder, of the files a glTF file needs (its buffers, the images it shows). */
export function gltfParts(bytes: ArrayBuffer): string[] {
  let json: Gltf
  try {
    json = (JSON.parse(gltfJson(bytes)) as Gltf | null) ?? {}
  } catch {
    // Not a glTF file: the engine says so.
    return []
  }
  const paths = [...listed(json.buffers), ...shownImages(json)].flatMap((item) => {
    const uri = (item as { uri?: unknown } | null | undefined)?.uri
    const path = typeof uri === 'string' ? partPath(uri) : null
    return path ? [path] : []
  })
  return [...new Set(paths)]
}

/** What of the file the engine left out, as `file.import` answers it: the parts (`leftOut`), else its `warning`. */
function leftOutOf(answer: unknown): LeftOutPart[] | string | null {
  const read = (typeof answer === 'string' && answer.startsWith('{') ? JSON.parse(answer) : answer) as { leftOut?: unknown; warning?: unknown } | null
  if (Array.isArray(read?.leftOut)) return read.leftOut as LeftOutPart[]
  return typeof read?.warning === 'string' ? read.warning : null
}

/** Imports the workspace file at `path`; answers what the command does. */
export async function importModel(path: string, { read, lend, run, tooLarge, leftOut }: ImportSteps): Promise<unknown> {
  const cut = path.lastIndexOf('/') + 1
  const [folder, name] = [path.slice(0, cut), path.slice(cut)]
  const bytes = await read(path)
  const parts = /\.(gltf|glb)$/i.test(name) ? gltfParts(bytes) : []
  const refusal = () => new Error(tooLarge(MOST_PARTS, MOST_BYTES / 1024 / 1024))
  if (parts.length > MOST_PARTS) throw refusal()
  imports += 1
  const place = `fh_import${imports}/`
  const lent: string[] = []
  const give = async (file: string, data: ArrayBuffer) => {
    lent.push(file)
    await lend(file, data)
  }
  try {
    await give(place + name, bytes)
    const failed: unknown[] = []
    let room = MOST_BYTES
    const lane = async () => {
      for (let part = parts.pop(); part !== undefined && !failed.length; part = parts.pop()) {
        const data = await read(folder + part).catch(() => null)
        if (!data || failed.length) continue
        room -= data.byteLength
        if (room < 0) throw refusal()
        await give(place + part, data)
      }
    }
    // Every lane has ended, also when one failed, before the files are taken back.
    const lanes = Array.from({ length: Math.min(AT_ONCE, parts.length) }, () => lane().catch((error: unknown) => failed.push(error)))
    await Promise.all(lanes)
    if (failed.length) throw failed[0]
    const answer = await run(place + name)
    const what = leftOutOf(answer)
    if (what) leftOut(what)
    return answer
  } finally {
    await Promise.all(lent.map((file) => lend(file, null).catch(() => undefined)))
  }
}

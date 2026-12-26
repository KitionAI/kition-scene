/**
 * Importing a model file the person picked: the engine reads it, and the files a glTF file names
 * beside it (its buffers and images), by a path as a file of a folder. They are read through the
 * host from the picked file's folder and lent to the engine under names of their own for the run;
 * a part that cannot be read is not lent, and the engine's refusal names it.
 *
 * The host and the engine come in as plain functions, so this module runs without a browser.
 */

/** What the import asks of the host and the engine. */
export type ImportSteps = {
  /** A workspace file's bytes. */
  read(path: string): Promise<ArrayBuffer>
  /** Lends the engine a file's bytes under a name that starts with `fh_`; `null` takes them back. */
  lend(name: string, bytes: ArrayBuffer | null): Promise<void>
  /** Runs `file.import` on the lent file. */
  run(path: string): Promise<unknown>
}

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

/** The paths, from its folder, of the files a glTF file names (its buffers and images). */
export function gltfParts(bytes: ArrayBuffer): string[] {
  let json: { buffers?: unknown; images?: unknown }
  try {
    json = JSON.parse(gltfJson(bytes)) as typeof json
  } catch {
    // Not a glTF file: the engine says so.
    return []
  }
  const named = [json?.buffers, json?.images].flatMap((list) => (Array.isArray(list) ? (list as unknown[]) : []))
  const paths = named.flatMap((item) => {
    const uri = (item as { uri?: unknown } | null)?.uri
    const path = typeof uri === 'string' ? partPath(uri) : null
    return path ? [path] : []
  })
  return [...new Set(paths)]
}

/** Imports the workspace file at `path`; answers what the command does. */
export async function importModel(path: string, { read, lend, run }: ImportSteps): Promise<unknown> {
  const cut = path.lastIndexOf('/') + 1
  const [folder, name] = [path.slice(0, cut), path.slice(cut)]
  const bytes = await read(path)
  const parts = /\.(gltf|glb)$/i.test(name) ? gltfParts(bytes) : []
  imports += 1
  const place = `fh_import${imports}/`
  const lent: string[] = []
  const give = async (file: string, data: ArrayBuffer) => {
    lent.push(file)
    await lend(file, data)
  }
  try {
    await give(place + name, bytes)
    const lane = async () => {
      for (let part = parts.pop(); part !== undefined; part = parts.pop()) {
        const data = await read(folder + part).catch(() => null)
        if (data) await give(place + part, data)
      }
    }
    await Promise.all(Array.from({ length: Math.min(AT_ONCE, parts.length) }, lane))
    return await run(place + name)
  } finally {
    await Promise.all(lent.map((file) => lend(file, null).catch(() => undefined)))
  }
}

/**
 * The scene's attachments in the host's asset store (Kit UI protocol section 7k, `asset.put` and
 * `asset.get`; the kit asset standard): its images, and the parts of its meshes and groomed hair
 * (owner decision E3; kition-scene-kdm `geometry.rs`, a mesh's bytes cut where their content says,
 * so a sculpt stroke makes a few new parts). The KDM state names each by its asset reference
 * (`KitModel` M30: `{ asset: "kition-asset:<sha256>", mime, name?, size? }`), and a change carries
 * only that reference, never the bytes: the host keeps the bytes
 * (on the person's machine in the workspace's `.kition/objects/`, on Kition One in its object store).
 *
 * - Every attachment the scene names is kept in the host's store once ([`SceneAssets.sync`]), a few
 *   at a time: a mesh's new parts after an edit, a texture, a world or compositor image, a
 *   displacement image, and what an import brought. An image chosen in a panel is kept first
 *   ([`keepImage`]), and refused with the person's notice where the host keeps no assets
 *   ([`ImagesUnavailable`]): the bytes never go into the scene instead.
 * - The engine draws them itself, so it is handed the bytes of those it names and lacks (a
 *   collaborator's mesh parts and images), read from the host a few at a time and handed over in
 *   batches (`wantedAssets`, then `addAssets`; not an edit, so a viewer takes them too). A mesh of
 *   several parts is named by its parts list, an asset whose bytes name the parts: the list
 *   comes first, then the parts it names.
 *
 * The host and the engine come in as plain functions, so this module runs without a browser.
 */
import { assetHashOf } from '@kition/sdk/protocol'

/** A reference to bytes the host keeps (`KitModel` M30), as the engine lists them. */
export type AssetRef = { asset: string; mime: string; name?: string; size?: number }

/** The host's asset services, as the SDK offers them (`hostKeepsAssets`, `putAsset`, `getAsset`). */
export type AssetStore = {
  keeps(): boolean
  put(bytes: Uint8Array, mime: string, name?: string): Promise<string | null>
  get(ref: string): Promise<{ bytes: ArrayBuffer; mime: string } | null>
}

/** The engine's asset members. */
export type AssetEngine = {
  /** Every attachment the scene names (images, the parts of meshes and hair), as asset references. */
  assets(): Promise<AssetRef[]>
  /** The bytes of one, when the session holds them (else empty). */
  bytes(ref: string): Promise<Uint8Array>
  /** The references of the attachments it names and lacks. */
  wanted(): Promise<string[]>
  /** Hands it attachments' bytes (a bundle, [`assetBundle`]); answers whether what it shows changed. */
  give(bundle: Uint8Array): Promise<boolean>
}

/** How many puts and gets run at once. */
const AT_ONCE = 8
/** How many attachments one hand-over to the engine carries at most. */
const PER_BATCH = 128

/**
 * Attachments' bytes as the engine takes them: `(64-character hex SHA-256, u64 LE length, bytes)`
 * for each (the kits' blob encoding).
 */
export function assetBundle(items: Array<{ ref: string; bytes: Uint8Array }>): Uint8Array {
  const kept = items.flatMap((item) => {
    const hash = assetHashOf(item.ref)
    return hash ? [{ hash, bytes: item.bytes }] : []
  })
  const out = new Uint8Array(kept.reduce((size, item) => size + 72 + item.bytes.byteLength, 0))
  const view = new DataView(out.buffer)
  let at = 0
  for (const { hash, bytes } of kept) {
    for (let i = 0; i < 64; i += 1) out[at + i] = hash.charCodeAt(i)
    view.setBigUint64(at + 64, BigInt(bytes.byteLength), true)
    out.set(bytes, at + 72)
    at += 72 + bytes.byteLength
  }
  return out
}

/** Runs `work` on every item, at most `limit` at once; answers the results in order. */
async function inTurns<T, R>(items: T[], limit: number, work: (item: T) => Promise<R>): Promise<R[]> {
  const out: R[] = new Array(items.length)
  let next = 0
  const lane = async () => {
    while (next < items.length) {
      const index = next
      next += 1
      out[index] = await work(items[index] as T)
    }
  }
  await Promise.all(Array.from({ length: Math.min(limit, items.length) }, lane))
  return out
}

/** An image refused because the host keeps no assets; its message is the person's notice. */
export class ImagesUnavailable extends Error {
  constructor(message: string) {
    super(message)
    this.name = 'ImagesUnavailable'
  }
}

/** The image types the editor names by their first bytes. */
export function imageMime(bytes: Uint8Array): string {
  const starts = (...head: number[]) => head.every((byte, i) => bytes[i] === byte)
  if (starts(0x89, 0x50, 0x4e, 0x47)) return 'image/png'
  if (starts(0xff, 0xd8)) return 'image/jpeg'
  if (starts(0x76, 0x2f, 0x31, 0x01)) return 'image/x-exr'
  if (starts(0x23, 0x3f, 0x52, 0x41, 0x44, 0x49, 0x41, 0x4e, 0x43, 0x45)) return 'image/vnd.radiance'
  return 'application/octet-stream'
}

/**
 * Keeps an image's bytes in the host's store before a panel sets it: answers its reference.
 * Refused with `unavailable` (the person's notice) where the host keeps no assets.
 */
export async function keepImage(store: AssetStore, bytes: Uint8Array, unavailable: string, name?: string): Promise<string> {
  if (!store.keeps()) throw new ImagesUnavailable(unavailable)
  if (bytes.byteLength === 0) throw new Error('the image is empty')
  const ref = await store.put(bytes, imageMime(bytes), name)
  if (!ref) throw new ImagesUnavailable(unavailable)
  return ref
}

/**
 * Keeps the scene's images in the host's store and hands the engine the ones it lacks. One `sync`
 * runs at a time; a call made meanwhile runs once more after it.
 */
export class SceneAssets {
  private readonly kept = new Set<string>()
  private running: Promise<boolean> | null = null
  private again = false
  private readonly store: AssetStore
  private readonly engine: AssetEngine

  constructor(store: AssetStore, engine: AssetEngine) {
    this.store = store
    this.engine = engine
  }

  /** Answers whether the engine took bytes (what it shows changed). */
  sync(): Promise<boolean> {
    if (this.running) {
      this.again = true
      return this.running
    }
    const run = async () => {
      let took = false
      do {
        this.again = false
        took = (await this.once()) || took
      } while (this.again)
      return took
    }
    this.running = run().finally(() => {
      this.running = null
    })
    return this.running
  }

  /** Marks `ref` as kept in the host's store already (an image kept before a panel set it). */
  keptAlready(ref: string): void {
    this.kept.add(ref)
  }

  private async once(): Promise<boolean> {
    if (!this.store.keeps()) return false
    const fresh = (await this.engine.assets().catch(() => [])).filter(({ asset }) => !this.kept.has(asset))
    await inTurns(fresh, AT_ONCE, async ({ asset: ref, mime, name }) => {
      const bytes = await this.engine.bytes(ref).catch(() => new Uint8Array())
      if (bytes.byteLength && (await this.store.put(bytes, mime, name).catch(() => null)) === ref) this.kept.add(ref)
    })
    let took = false
    // A mesh's parts list comes first and names its parts: ask again while new bytes came.
    const asked = new Set<string>()
    for (;;) {
      const wanted = (await this.engine.wanted().catch(() => [] as string[])).filter((ref) => !asked.has(ref))
      if (!wanted.length) break
      for (const ref of wanted) asked.add(ref)
      let came = false
      for (let start = 0; start < wanted.length; start += PER_BATCH) {
        const read = await inTurns(wanted.slice(start, start + PER_BATCH), AT_ONCE, async (ref): Promise<Array<{ ref: string; bytes: Uint8Array }>> => {
          const asset = await this.store.get(ref).catch(() => null)
          return asset ? [{ ref, bytes: new Uint8Array(asset.bytes) }] : []
        })
        const found = read.flat()
        for (const { ref } of found) this.kept.add(ref)
        if (found.length) came = true
        if (found.length && (await this.engine.give(assetBundle(found)).catch(() => false))) took = true
      }
      if (!came) break
    }
    return took
  }
}

/**
 * The scene's images in the host's asset store (Kit UI protocol section 7k, `asset.put` and
 * `asset.get`; the kit asset standard). The replica names an image `kition-asset:<sha256>` with its
 * MIME type, and a change carries only that reference, never the bytes: the host keeps the bytes (on
 * the person's machine in the workspace's `.kition/objects/`, on Kition One in its object store).
 *
 * - Every image the scene names is kept in the host's store once ([`SceneAssets.sync`]): a texture,
 *   a world or compositor image, a displacement image, and the images an import brought. An image
 *   chosen in a panel is kept first ([`keepImage`]), and refused with the person's notice where the
 *   host keeps no assets ([`ImagesUnavailable`]): the bytes never go into the scene instead.
 * - The engine renders images itself, so it is handed the bytes of those it names and lacks (a
 *   collaborator's image), read from the host (`wantedAssets`, then `addAsset`; not an edit).
 *
 * The host and the engine come in as plain functions, so this module runs without a browser.
 */

/** The host's asset services, as the SDK offers them (`hostKeepsAssets`, `putAsset`, `getAsset`). */
export type AssetStore = {
  keeps(): boolean
  put(bytes: Uint8Array, mime: string, name?: string): Promise<string | null>
  get(ref: string): Promise<{ bytes: ArrayBuffer; mime: string } | null>
}

/** The engine's asset members. */
export type AssetEngine = {
  /** `[{ref, mime}]`: every image the scene names. */
  assets(): Promise<Array<{ ref: string; mime: string; name?: string }>>
  /** The bytes of one, when the session holds them (else empty). */
  bytes(ref: string): Promise<Uint8Array>
  /** The references of the images it names and lacks. */
  wanted(): Promise<string[]>
  /** Hands it an image's bytes; answers whether what it shows changed. */
  give(ref: string, bytes: Uint8Array): Promise<boolean>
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
    for (const { ref, mime, name } of await this.engine.assets().catch(() => [])) {
      if (this.kept.has(ref)) continue
      const bytes = await this.engine.bytes(ref).catch(() => new Uint8Array())
      if (!bytes.byteLength) continue
      if ((await this.store.put(bytes, mime, name).catch(() => null)) === ref) this.kept.add(ref)
    }
    let took = false
    for (const ref of await this.engine.wanted().catch(() => [] as string[])) {
      const asset = await this.store.get(ref).catch(() => null)
      if (!asset) continue
      this.kept.add(ref)
      if (await this.engine.give(ref, new Uint8Array(asset.bytes)).catch(() => false)) took = true
    }
    return took
  }
}

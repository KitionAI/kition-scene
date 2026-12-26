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
 *   comes first, then the parts it names. What a try leaves out is tried again a few times (a
 *   collaborator's bytes reach the host after the change that names them); then the editor says
 *   what is not there.
 * - A saved file names its attachments, so it is written only once the host keeps them
 *   ([`SceneAssets.saved`]); what the host did not take is tried again until it does, and so is what
 *   it has not answered for in time ([`putLimit`]). A file that carries them itself (a scene opened
 *   from a package) waits for nothing.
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
  /** Whether the file a save makes carries the attachments' bytes itself (a package). */
  carries(): Promise<boolean>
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

/** A save refused because the host does not keep what the file names; its message is the person's. */
export class AssetsNotKept extends Error {
  constructor(message: string) {
    super(message)
    this.name = 'AssetsNotKept'
  }
}

/** What became of putting an attachment in the host's store; `late`: it had not answered in time. */
type Put = 'kept' | 'refused' | 'late'

/** What the scene's editor hears after a round of puts and gets. */
export type AssetNews = {
  /** The engine took bytes: what it shows changed. */
  took: boolean
  /** The scene names bytes that are not here, and the tries to read them have ended. */
  missing: boolean
}

/** The waits before the host is asked again for what it did not give, in milliseconds; then the tries have ended. */
const READ_AGAIN = [2_000, 5_000, 15_000]
/** The waits before what the host did not take is put again; the last one repeats until it does. */
const PUT_AGAIN = [2_000, 5_000, 15_000, 60_000]
/**
 * How long the host may take to keep `size` bytes, in milliseconds, before they count as not taken:
 * half a minute, and more for a large picture at 200 KB a second. A host that stopped answering
 * would otherwise hold a save up for ever.
 */
const putLimit = (size: number) => 30_000 + size / 200

/**
 * Keeps the scene's attachments in the host's store and hands the engine the ones it lacks. One
 * `sync` runs at a time; a call made meanwhile runs once more after it. `news` hears of every round,
 * the ones a timer runs too, until `close`.
 */
export class SceneAssets {
  private readonly kept = new Set<string>()
  /** The puts under way, so a save and a round put an attachment once. */
  private readonly putting = new Map<string, Promise<Put>>()
  /** How often each attachment the host did not give was asked for (a change's own round counts once). */
  private readonly asked = new Map<string, number>()
  /** How many rounds in a row left something the host did not take. */
  private refused = 0
  private running: Promise<boolean> | null = null
  private again = false
  private timer: ReturnType<typeof setTimeout> | null = null
  private closed = false
  private readonly store: AssetStore
  private readonly engine: AssetEngine
  private readonly news: (news: AssetNews) => void

  constructor(store: AssetStore, engine: AssetEngine, news: (news: AssetNews) => void = () => undefined) {
    this.store = store
    this.engine = engine
    this.news = news
  }

  /** Answers whether the engine took bytes (what it shows changed). */
  sync(): Promise<boolean> {
    return this.round(false)
  }

  /** Marks `ref` as kept in the host's store already (an image kept before a panel set it). */
  keptAlready(ref: string): void {
    this.kept.add(ref)
  }

  /**
   * What `save` answers (the file), once the host keeps every attachment the file names; throws
   * [`AssetsNotKept`] with the message `notKept` gives for how many it did not take, or not in time. Bytes this
   * session does not hold itself hold nothing up: the file named them before. Nor does what the
   * host did not take when the file carries it (a package, which is all a host that keeps no assets
   * is handed: `savesPackages`).
   */
  async saved<T>(save: () => Promise<T>, notKept: (count: number) => string): Promise<T> {
    if (!this.store.keeps()) return save()
    // Asked together: the engine answers in order, so the list is that of the file.
    const [carried, named, file] = await Promise.all([this.engine.carries(), this.engine.assets(), save()])
    if (carried) return file
    const lost = await this.keep(named)
    if (lost) {
      this.later(PUT_AGAIN[0] as number)
      throw new AssetsNotKept(notKept(lost))
    }
    return file
  }

  /** No round runs from a timer any more, and none is told of. */
  close(): void {
    this.closed = true
    if (this.timer !== null) clearTimeout(this.timer)
    this.timer = null
  }

  private round(timed: boolean): Promise<boolean> {
    if (this.running) {
      this.again = true
      return this.running
    }
    const run = async () => {
      let took = false
      let counts = timed
      do {
        this.again = false
        took = (await this.once(counts)) || took
        counts = false
      } while (this.again)
      return took
    }
    this.running = run().finally(() => {
      this.running = null
    })
    return this.running
  }

  /** Runs a round again after `wait`, one timer at a time. */
  private later(wait: number): void {
    if (this.closed || this.timer !== null) return
    this.timer = setTimeout(() => {
      this.timer = null
      void this.round(true)
    }, wait)
  }

  /**
   * Puts what this session holds of `named` in the host's store; answers how many it did not take.
   * Once one was not answered for in time, no other is put: each would wait as long.
   */
  private async keep(named: AssetRef[]): Promise<number> {
    const fresh = named.filter(({ asset }) => !this.kept.has(asset))
    let late = false
    const taken = await inTurns(fresh, AT_ONCE, async (ref) => {
      if (late) return false
      const running = this.putting.get(ref.asset) ?? this.put(ref).finally(() => this.putting.delete(ref.asset))
      this.putting.set(ref.asset, running)
      const put = await running
      if (put === 'late') late = true
      return put === 'kept'
    })
    return taken.filter((took) => !took).length
  }

  /** Whether the host keeps an attachment now, or this session has no bytes of it to give. */
  private async put({ asset: ref, mime, name }: AssetRef): Promise<Put> {
    const bytes = await this.engine.bytes(ref).catch(() => null)
    if (!bytes) return 'refused'
    if (!bytes.byteLength) return 'kept'
    // An answer that comes late still counts: the attachment is not put again.
    const answer = this.store.put(bytes, mime, name).then(
      (at): Put => {
        if (at === ref) this.kept.add(ref)
        return at === ref ? 'kept' : 'refused'
      },
      (): Put => 'refused',
    )
    let timer: ReturnType<typeof setTimeout> | undefined
    const late = new Promise<Put>((resolve) => {
      timer = setTimeout(() => resolve('late'), putLimit(bytes.byteLength))
    })
    return Promise.race([answer, late]).finally(() => clearTimeout(timer))
  }

  private async once(timed: boolean): Promise<boolean> {
    const lost = this.store.keeps() ? await this.keep(await this.engine.assets().catch(() => [])) : 0
    let took = false
    // A mesh's parts list comes first and names its parts: ask again while new bytes came.
    const asked = new Set<string>()
    let wanted: string[] = []
    for (;;) {
      wanted = await this.engine.wanted().catch(() => [])
      const next = wanted.filter((ref) => !asked.has(ref))
      if (!next.length) break
      for (const ref of next) asked.add(ref)
      let came = false
      for (let start = 0; start < next.length; start += PER_BATCH) {
        const read = await inTurns(next.slice(start, start + PER_BATCH), AT_ONCE, async (ref): Promise<Array<{ ref: string; bytes: Uint8Array }>> => {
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
    this.tryAgain(lost, wanted, timed)
    const missing = wanted.some((ref) => (this.asked.get(ref) ?? 0) > READ_AGAIN.length)
    if (!this.closed) this.news({ took, missing })
    return took
  }

  /** Sets the timer for what the host did not take (`lost`) and did not give (`wanted`) in a round. */
  private tryAgain(lost: number, wanted: string[], timed: boolean): void {
    const here = new Set(wanted)
    for (const ref of [...this.asked.keys()]) if (!here.has(ref)) this.asked.delete(ref)
    for (const ref of wanted) if (timed || !this.asked.has(ref)) this.asked.set(ref, (this.asked.get(ref) ?? 0) + 1)
    const waits = wanted.flatMap((ref) => READ_AGAIN[(this.asked.get(ref) ?? 1) - 1] ?? [])
    if (lost) waits.push(PUT_AGAIN[Math.min(this.refused, PUT_AGAIN.length - 1)] as number)
    if (!lost) this.refused = 0
    else if (timed || !this.refused) this.refused += 1
    if (waits.length) this.later(waits.reduce((a, b) => Math.min(a, b)))
  }
}

import type { KitEngine } from '@kition/base/editor'

/** How often the page asks whether a picture, or a movie, is there. */
const PICTURE_MS = 8
const MOVIE_MS = 100

/** Asks the engine for a file it makes meanwhile, until it is there or no longer `wanted`. */
async function answered(doc: KitEngine, every: number, wanted: () => boolean, method: string, ...args: unknown[]): Promise<Uint8Array | null> {
  while (wanted()) {
    const file = await doc.invoke<Uint8Array | undefined>(method, ...args)
    if (file) return wanted() ? file : null
    await new Promise((resolve) => setTimeout(resolve, every))
  }
  return null
}

/**
 * A fast render by the page's GPU, `samples` per side of a pixel, as a PNG. `null` when the GPU leaves
 * the picture to the engine's own renderer (there is no WebGPU here, the scene has something the GPU does
 * not draw the same way, or its shaders are not compiled within some seconds, which goes on for the next
 * picture), or when it is no longer `wanted`. The engine answers other requests while the GPU draws.
 */
export async function gpuRender(doc: KitEngine, samples: number, wanted: () => boolean): Promise<Uint8Array | null> {
  const render = await doc.invoke<number>('gpuRender', samples)
  const picture = await answered(doc, PICTURE_MS, wanted, 'gpuImage', render)
  return picture?.length ? picture : null
}

/** How many of a movie's frames are drawn. */
export type MovieProgress = { drawn: number; frames: number }

/**
 * The movie `file.export` writes with these parameters, made frame by frame while the engine answers
 * other requests, by the page's GPU where it can. `null` when it is no longer `wanted`.
 */
export async function movieFile(doc: KitEngine, params: object, progress: (now: MovieProgress) => void, wanted: () => boolean): Promise<Uint8Array | null> {
  const movie = await doc.invoke<number>('movieStart', JSON.stringify(params))
  const asked = () => {
    void doc.invoke<string>('movieProgress').then((now) => progress(JSON.parse(now) as MovieProgress), () => {})
    return wanted()
  }
  const file = await answered(doc, MOVIE_MS, asked, 'movieFile', movie)
  if (!file) await doc.invoke('movieCancel', movie)
  return file
}

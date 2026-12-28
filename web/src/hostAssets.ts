/**
 * The host's asset store as the scene's editor uses it (assets.ts): the SDK's `hostKeepsAssets`,
 * `putAsset` and `getAsset` for one host connection, and the step a panel takes before it sets an
 * image it read from the workspace.
 */
import { getAsset, hostKeepsAssets, putAsset, type HostConnection } from '@kition/base/editor'
import { ImagesUnavailable, keepImage, type AssetStore, type SceneAssets } from './assets'

/** The assets of the document each host connection shows, so a panel's image counts as kept. */
const shown = new WeakMap<HostConnection, SceneAssets>()

/** Names `assets` as those of `host`'s document until the answered function runs. */
export function showAssets(host: HostConnection, assets: SceneAssets): () => void {
  shown.set(host, assets)
  return () => {
    if (shown.get(host) === assets) shown.delete(host)
  }
}

export function hostAssetStore(host: HostConnection): AssetStore {
  return { keeps: () => hostKeepsAssets(host), put: (bytes, mime, name) => putAsset(host, bytes, mime, name), get: (ref) => getAsset(host, ref) }
}

/**
 * Keeps an image a panel read in the host's store before the panel sets it. Answers false, with the
 * person's notice, where the host keeps no assets: the image is not added (its bytes never go into
 * the scene instead). The document's assets hear of it, so it is not put a second time.
 */
export async function keepPickedImage(host: HostConnection, bytes: Uint8Array, name: string, unavailable: string): Promise<boolean> {
  try {
    const ref = await keepImage(hostAssetStore(host), bytes, unavailable, name)
    shown.get(host)?.keptAlready(ref)
    return true
  } catch (error) {
    if (!(error instanceof ImagesUnavailable)) throw error
    host.notify({ level: 'warning', title: error.message })
    return false
  }
}

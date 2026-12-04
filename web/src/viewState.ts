import { useCallback, useEffect, useRef, type MutableRefObject } from 'react'
import { readViewState, writeViewState, type HostConnection, type useKitSession } from '@kition/sdk/editor'

type Session = ReturnType<typeof useKitSession>
/**
 * The person's view of the scene, as the host keeps it (`{ v: 1, ... }`): the engine's `view.state`
 * answer (the viewport's camera and shading, grid and overlays, the selection and the active
 * object, the current frame, the 3D cursor, the transform settings, the UV options). A scene has no
 * pages, so there is no `page`.
 */
export type SceneViewState = Record<string, unknown>

/** How long the view rests before it is written, ms. */
export const VIEW_STATE_PAUSE_MS = 1000

const parse = (answer: unknown) => (typeof answer === 'string' ? (JSON.parse(answer) as unknown) : answer)

/**
 * The person's view of the scene kept with the host (Kit UI protocol 7n, capability `view-state`),
 * never in the file. When a document opens, the view state the host kept for it is put back
 * (`view.restore`; a document reopened in this page keeps the view it had). After every change `kept` follows the engine's
 * `view.state`; it is written a second after the view stops changing, when the page goes away
 * (closed, reloaded, hidden), and after each save (`useKitSession`'s `viewState` option). A
 * read-only person's view is kept too; a write the host refuses changes nothing else. Without the
 * capability nothing is read or kept between sessions.
 */
export function useSceneViewState(host: HostConnection, session: Session, kept: MutableRefObject<SceneViewState | null>) {
  const { doc } = session
  const revision = doc?.info.revision ?? null
  const latest = useRef(session)
  latest.current = session
  const restored = useRef<unknown>(null)
  const path = host.init.document.path
  const keeps = host.files.viewState !== undefined

  useEffect(() => {
    if (!doc || restored.current === doc) return
    let current = true
    void (async () => {
      const carried = kept.current
      const state = carried ?? (await readViewState(host.files, path))?.state ?? null
      try {
        if (current && state) await latest.current.run('view.restore', { state }, null, { refresh: 'repaint' })
      } catch (error) {
        console.warn('[scene] could not restore the view', error)
      } finally {
        if (current) restored.current = doc
      }
    })()
    return () => {
      current = false
    }
  }, [doc, host, kept, path])

  const written = useRef<string | null>(null)
  const write = useCallback(() => {
    if (!keeps || !kept.current) return
    const text = JSON.stringify(kept.current)
    if (text === written.current) return
    written.current = text
    void writeViewState(host.files, path, { state: kept.current }).catch(() => undefined)
  }, [host, keeps, kept, path])

  const timer = useRef<number | null>(null)
  useEffect(() => {
    if (!doc) return
    let current = true
    void (async () => {
      try {
        const answer = parse(await latest.current.run('view.state', {}, null, { refresh: 'none' })) as { state?: SceneViewState } | null
        // Not before the open's view state is back: the default view would replace it.
        if (!current || restored.current !== doc || !answer?.state) return
        kept.current = answer.state
        // Written once the view rests.
        if (timer.current !== null) window.clearTimeout(timer.current)
        timer.current = window.setTimeout(() => {
          timer.current = null
          write()
        }, VIEW_STATE_PAUSE_MS)
      } catch {
        // The next change asks again.
      }
    })()
    return () => {
      current = false
    }
  }, [doc, revision, kept, write])

  // The document going away (another one opened in its place, the editor closed): written at once.
  useEffect(
    () => () => {
      if (timer.current === null) return
      window.clearTimeout(timer.current)
      timer.current = null
      write()
    },
    [doc, write],
  )

  // The page going away (closed, reloaded, hidden): written at once.
  useEffect(() => {
    const away = () => {
      if (timer.current !== null) window.clearTimeout(timer.current)
      timer.current = null
      write()
    }
    const hidden = () => {
      if (document.visibilityState === 'hidden') away()
    }
    window.addEventListener('pagehide', away)
    document.addEventListener('visibilitychange', hidden)
    return () => {
      window.removeEventListener('pagehide', away)
      document.removeEventListener('visibilitychange', hidden)
      away()
    }
  }, [write])
}

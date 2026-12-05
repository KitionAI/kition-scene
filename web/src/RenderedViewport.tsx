import { useEffect, useRef, useState } from 'react'
import { useKitEditor } from '@kition/sdk/editor'

type Progress = { samples: number; target: number; done: boolean; generation: number }

/** The longest side the refinement traces at: the whole viewport (the engine caps it at its
 * size), after the quick preview at the engine's own bound has finished. */
const REFINED_SIDE = 4096

/** One worker request in flight. Cleanup cancels scheduling, never publishes a stale reply,
 * and lets queued edits/navigation run before the next cooperative tracing step.
 *
 * Two passes, as Blender's viewport: a quick preview at the engine's bound (512 px on the longest
 * side, so a change shows at once), then, once it is done and nothing has changed, the viewport
 * again at its full resolution, denoised. Any change starts over from the quick preview. */
export function RenderedViewport({ active }: { active: boolean }) {
  const editor = useKitEditor()
  const { doc, change } = editor.session
  const [progress, setProgress] = useState<Progress | null>(null)
  const latest = useRef(editor)
  latest.current = editor
  const flight = useRef<Promise<unknown> | null>(null)
  useEffect(() => {
    if (!active || !doc) {
      setProgress(null)
      return
    }
    setProgress(null)
    let cancelled = false
    let timer = 0
    let refining = false
    // Engine commands update this snapshot before React commits the new shading prop.
    // Treat that interval as cancellation too, so an obsolete step cannot publish or toast.
    const current = () => !cancelled && latest.current.session.doc === doc && (doc.info.inspected.view as { shading?: unknown } | undefined)?.shading === 'rendered'
    const step = async () => {
      await flight.current?.catch(() => undefined)
      if (!current()) return
      try {
        const params = refining ? { budgetMs: 8, maxSide: REFINED_SIDE, denoise: true } : { budgetMs: 8 }
        const request = latest.current.session.run('view.renderedStep', params, null, { refresh: 'repaint' })
        flight.current = request
        const answer = await request
        if (flight.current === request) flight.current = null
        if (!current() || answer == null) return
        const next = JSON.parse(answer) as Progress
        setProgress(next)
        if (!next.done) timer = window.setTimeout(() => void step(), 24)
        else if (!refining) {
          refining = true
          timer = window.setTimeout(() => void step(), 24)
        }
      } catch (error) {
        flight.current = null
        if (current()) latest.current.report(latest.current.t('rendered'), error)
      }
    }
    timer = window.setTimeout(() => void step(), 100)
    return () => {
      cancelled = true
      window.clearTimeout(timer)
    }
  }, [active, doc, change])
  if (!active) return null
  return (
    <div className="scene-rendered-progress" role="status" data-testid="scene-rendered-progress" data-samples={progress?.samples ?? 0} data-done={progress?.done ?? false} data-generation={progress?.generation ?? 0}>
      {progress ? editor.t('viewportSamples', { samples: progress.samples, target: progress.target }) : editor.t('viewportPreparing')}
    </div>
  )
}

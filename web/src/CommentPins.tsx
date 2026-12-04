/**
 * Comments on a scene (KitCommon CM-C; the engine's `comment.*`): the frame's comments button and
 * panel come from `commentOptions` (App.tsx); this draws the pins over the viewport. A thread on
 * objects sits at the first object's place in the view (the engine projects it, as it does a
 * collaborator's marks), so it follows the object and the camera; a thread on the whole scene has
 * no pin.
 */
import { useEffect, useState, type RefObject } from 'react'
import { CommentMarker, useFrameComments, useKitEditor, type CommentAnchor } from '@kition/sdk/editor'

/** A pin's size (Tessera's `CommentMarker`); pins on one spot step aside by this. */
const PIN = 24

type Rect = { x: number; y: number; width: number; height: number }

export function CommentPins({ region }: { region: RefObject<HTMLDivElement | null> }) {
  const comments = useFrameComments()
  const { session } = useKitEditor()
  const doc = session.doc
  const open = (comments?.threads ?? []).filter((thread) => !thread.resolved && (thread.anchor as CommentAnchor).ids?.length)
  const targets = open.map((thread) => (thread.anchor as CommentAnchor).ids![0]!)
  const key = JSON.stringify(targets)
  const [rects, setRects] = useState<Array<Rect | null>>([])
  useEffect(() => {
    if (!doc || key === '[]') return
    let current = true
    void doc
      .invoke<string>('collaborationPlaces', key)
      .then((answer) => {
        if (current) setRects(JSON.parse(answer) as Array<Rect | null>)
      })
      .catch(() => {
        if (current) setRects([])
      })
    return () => {
      current = false
    }
  }, [doc, key, session.state, session.change])
  const outer = region.current?.getBoundingClientRect()
  const canvas = region.current?.querySelector('canvas')?.getBoundingClientRect()
  if (!comments || !doc || !outer || !canvas || !open.length) return null
  const sx = canvas.width / Math.max(1, doc.info.width)
  const sy = canvas.height / Math.max(1, doc.info.height)
  const taken = new Map<string, number>()
  const pins = open.flatMap((thread, index) => {
    const rect = rects[index]
    if (!rect) return []
    // The object's top-right corner in the view, in the viewport's CSS pixels.
    const x = canvas.x - outer.x + sx * (rect.x + rect.width)
    const y = canvas.y - outer.y + sy * rect.y
    if (x < -PIN || y < 0 || x > outer.width || y > outer.height + PIN) return []
    const spot = `${Math.round(x)},${Math.round(y)}`
    const stack = taken.get(spot) ?? 0
    taken.set(spot, stack + 1)
    return [{ thread: thread.id, x: x + stack * (PIN + 2), y }]
  })
  if (!pins.length) return null
  return (
    <div className="scene-comment-pins" data-testid="scene-comment-pins">
      {pins.map(({ thread, x, y }) => {
        const props = comments.markerProps(thread)
        return props ? (
          <span key={thread} className="scene-comment-pin" data-thread={thread} style={{ left: x, top: y }} onPointerDown={(event) => event.stopPropagation()} onDoubleClick={(event) => event.stopPropagation()}>
            <CommentMarker {...props} />
          </span>
        ) : null
      })}
    </div>
  )
}

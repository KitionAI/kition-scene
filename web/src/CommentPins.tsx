/**
 * Comments on a scene (KitCommon CM-C; the engine's `comment.*`; comments-by-hand-1216, H2-H7):
 * the frame's comments button and panel come from `commentOptions` (App.tsx); this draws over the
 * viewport:
 *
 * - a pin (Tessera's `CommentMarker`) for each open thread on objects, at the first object's
 *   top-right corner in the view (the engine projects it, as it does a collaborator's marks), so it
 *   follows the object and the camera. A resolved thread has none, unless the person selected it
 *   in the panel after it was resolved; the selected thread's pin is drawn stronger.
 * - A press on a pin shows its thread beside the pin (`markers: 'kit'`, Tessera's popover, on the
 *   pin's right: not over the object it is about) and selects it in the panel; closing it lets go
 *   of the selection, so selecting it in the panel later goes to its place again.
 * - A thread on the whole scene has no pin: selected (in the panel), the viewport is outlined and
 *   says so.
 * - While a new comment is written its place stays marked: its objects outlined.
 * - New Comment with nothing selected opens the field without a place (it says so, and its Send is
 *   held) and asks for one (`commentPlace`): a press on an object's surface selects it and puts the
 *   comment on it; a press on empty space puts it on the whole scene, chosen; Escape cancels it,
 *   and the new comment with it. The pointer is a crosshair and a hint says so. A comment is never
 *   put where the person did not point (plan 5.2 D5, D9).
 */
import { useEffect, useRef, useState, useSyncExternalStore, type PointerEvent as ReactPointerEvent, type RefObject } from 'react'
import { CommentMarker, useFrameComments, useKitEditor, type CommentAnchor } from '@kition/base/editor'
import { focusEditor } from './NumberBox'

/** A pin's size (Tessera's `CommentMarker`); pins on one spot step aside by this. */
const PIN = 24
/** How far the mark of a place being commented keeps out from its object (CSS pixels). */
const PENDING_GAP = 4

type Rect = { x: number; y: number; width: number; height: number }

/** New Comment asking for a place on the scene: its hint, while it asks. */
export type PlaceRequest = { hint: string }

/** The place New Comment asks for, shared by the editor's comment options and the viewport. */
export const commentPlace = (() => {
  let request: PlaceRequest | null = null
  let picked: number[] | null = null
  let starter: (() => void) | null = null
  const listeners = new Set<() => void>()
  return {
    get: () => request,
    /** The frame's New Comment (its comments' `startNew`), for the editor's menus outside the frame. */
    setStarter(start: (() => void) | null) {
      starter = start
    },
    /** Starts a new comment as the frame's New Comment does; false when no frame takes it. */
    start() {
      if (!starter) return false
      starter()
      return true
    },
    /** The objects a press chose, for the next anchor (once). */
    pick(objects: number[]) {
      picked = objects
    },
    takePicked() {
      const objects = picked
      picked = null
      return objects
    },
    set(next: PlaceRequest | null) {
      if (request === next) return
      request = next
      for (const listener of listeners) listener()
    },
    subscribe(listener: () => void) {
      listeners.add(listener)
      return () => void listeners.delete(listener)
    },
  }
})()

/** The new thread's field in the comments panel and its Send button. */
const NEW_THREAD = '[data-testid="scene-comments-panel-new-thread"]'
const NEW_SEND = `${NEW_THREAD} [data-testid$="-composer-send"]`

/**
 * While the new thread's field has no place, its Send is held: disabled (again whenever the panel
 * draws it enabled, as typing does), and Cmd/Ctrl+Enter in the field sends nothing. Once a place is
 * chosen, Send is as the field's text says. The panel has no prop for this, so the kit holds the
 * button itself.
 */
function useHoldSend(hold: boolean) {
  useEffect(() => {
    if (!hold) return undefined
    const disable = () => {
      const send = document.querySelector<HTMLButtonElement>(NEW_SEND)
      if (send && !send.disabled) send.disabled = true
    }
    disable()
    const watch = new MutationObserver(disable)
    watch.observe(document.body, { subtree: true, childList: true, attributes: true, attributeFilter: ['disabled'] })
    const keys = (event: KeyboardEvent) => {
      if (event.key === 'Enter' && (event.metaKey || event.ctrlKey) && event.target instanceof Element && event.target.closest(NEW_THREAD)) {
        event.preventDefault()
        event.stopPropagation()
      }
    }
    window.addEventListener('keydown', keys, true)
    return () => {
      watch.disconnect()
      window.removeEventListener('keydown', keys, true)
      const send = document.querySelector<HTMLButtonElement>(NEW_SEND)
      const field = document.querySelector<HTMLTextAreaElement>(`${NEW_THREAD} textarea`)
      if (send) send.disabled = !field?.value.trim()
    }
  }, [hold])
}

/** The field of the panel's new thread, which takes the keyboard once its place is chosen. */
const focusComposer = () =>
  window.setTimeout(() => document.querySelector<HTMLTextAreaElement>('[data-testid$="-comments-panel-composer-input"]')?.focus({ preventScroll: true }), 0)

/**
 * Waits until the engine draws at the canvas's size, 5 s at the most: the comments panel New Comment
 * opens narrows the view, and the engine follows once it has answered `view.resize`. A place in the
 * picture means one thing to the engine only from then on.
 */
async function sized(doc: { info: { width: number; height: number } }, canvas: HTMLCanvasElement) {
  const until = performance.now() + 5000
  const follows = () => {
    const dpr = window.devicePixelRatio || 1
    return Math.abs(doc.info.width - canvas.clientWidth * dpr) <= 1 && Math.abs(doc.info.height - canvas.clientHeight * dpr) <= 1
  }
  while (!follows() && performance.now() < until) await new Promise((next) => requestAnimationFrame(next))
}

export function CommentPins({ region, sceneLabel }: { region: RefObject<HTMLDivElement | null>; sceneLabel: string }) {
  const comments = useFrameComments()
  const { session } = useKitEditor()
  const doc = session.doc
  const place = useSyncExternalStore(commentPlace.subscribe, commentPlace.get)
  const startNew = comments?.canComment ? comments.startNew : null
  useEffect(() => {
    commentPlace.setStarter(startNew)
    return () => commentPlace.setStarter(null)
  }, [startNew])
  const pending = (comments?.panelProps.newThread ?? null) as CommentAnchor | null
  const cancelNew = comments?.panelProps.onCancelNew
  // The new comment's field closed (sent or cancelled): a place still asked for is not any more.
  const writing = pending !== null
  // A field without a place (no objects, not the scene): Send is held until a press gives one.
  useHoldSend(writing && !pending.ids?.length && pending.page === undefined)
  const wasWriting = useRef(writing)
  useEffect(() => {
    if (wasWriting.current && !writing) {
      commentPlace.set(null)
      // The keyboard goes back to the scene, unless the person put it somewhere else (H10).
      window.requestAnimationFrame(() => {
        const now = document.activeElement
        if (!now || now === document.body || now.matches('[data-testid$="-comments-panel"]')) focusEditor()
      })
    }
    wasWriting.current = writing
  }, [writing])
  // Escape while a place is asked for cancels it, and the new comment with it.
  useEffect(() => {
    if (!place) return undefined
    const key = (event: KeyboardEvent) => {
      if (event.key !== 'Escape') return
      event.preventDefault()
      event.stopPropagation()
      commentPlace.set(null)
      cancelNew?.()
    }
    window.addEventListener('keydown', key, true)
    return () => window.removeEventListener('keydown', key, true)
  }, [place, cancelNew])
  // The resolved thread the person selected (in the panel or by a pin), whose pin shows while it
  // stays selected and resolved.
  const selected = comments?.selected ?? null
  const selectedThread = selected !== null ? (comments?.threads.find((thread) => thread.id === selected) ?? null) : null
  const selectedResolved = selectedThread?.resolved === true
  const [revealed, setRevealed] = useState<string | null>(null)
  const lastSelected = useRef(selected)
  useEffect(() => {
    if (lastSelected.current !== selected) {
      lastSelected.current = selected
      setRevealed(selected !== null && selectedResolved ? selected : null)
    } else if (!selectedResolved) setRevealed(null)
  }, [selected, selectedResolved])
  const shown = (comments?.threads ?? []).filter((thread) => (!thread.resolved || thread.id === revealed) && (thread.anchor as CommentAnchor).ids?.length)
  const pendingIds = pending?.ids ?? []
  // One question to the engine: the first object of each pinned thread, then the pending ones.
  const targets = [...shown.map((thread) => (thread.anchor as CommentAnchor).ids![0]!), ...pendingIds]
  const key = JSON.stringify(targets)
  const [rects, setRects] = useState<{ key: string; rects: Array<Rect | null> }>({ key: '[]', rects: [] })
  useEffect(() => {
    if (!doc || key === '[]') return
    let current = true
    void doc
      .invoke<string>('collaborationPlaces', key)
      .then((answer) => {
        if (current) setRects({ key, rects: JSON.parse(answer) as Array<Rect | null> })
      })
      .catch(() => {
        if (current) setRects({ key, rects: [] })
      })
    return () => {
      current = false
    }
  }, [doc, key, session.state, session.change])
  const sceneSelected = selectedThread !== null && !(selectedThread.anchor as CommentAnchor).ids?.length && (selectedThread.anchor as CommentAnchor).page !== undefined
  const outer = region.current?.getBoundingClientRect()
  const canvas = region.current?.querySelector('canvas')?.getBoundingClientRect()
  if (!comments || !doc || !outer || !canvas) return null
  const sx = canvas.width / Math.max(1, doc.info.width)
  const sy = canvas.height / Math.max(1, doc.info.height)
  const known = rects.key === key ? rects.rects : []
  const toView = (rect: Rect) => ({ x: canvas.x - outer.x + sx * rect.x, y: canvas.y - outer.y + sy * rect.y, width: sx * rect.width, height: sy * rect.height })
  const taken = new Map<string, number>()
  const pins = shown.flatMap((thread, index) => {
    const rect = known[index]
    if (!rect) return []
    // The object's top-right corner in the view, in the viewport's CSS pixels.
    const box = toView(rect)
    const x = box.x + box.width
    const y = box.y
    if (x < -PIN || y < 0 || x > outer.width || y > outer.height + PIN) return []
    const spot = `${Math.round(x)},${Math.round(y)}`
    const stack = taken.get(spot) ?? 0
    taken.set(spot, stack + 1)
    return [{ thread: thread.id, x: x + stack * (PIN + 2), y }]
  })
  const outlines = pendingIds.flatMap((id, index) => {
    const rect = known[shown.length + index]
    if (!rect) return []
    const box = toView(rect)
    return [{ id, x: box.x - PENDING_GAP, y: box.y - PENDING_GAP, width: box.width + 2 * PENDING_GAP, height: box.height + 2 * PENDING_GAP }]
  })
  // The thread beside its pin closed: it is not the selected one any more.
  const closed = (thread: string) => (open: boolean) => {
    if (!open && comments.selected === thread) comments.select(null)
  }
  // A press while a place is asked for: the object under it (a small circle select at that pixel
  // of the engine's picture) becomes the selection and the new comment goes on it; on empty space
  // the comment goes on the whole scene.
  const press = (event: ReactPointerEvent<HTMLDivElement>) => {
    if (!commentPlace.get()) return
    event.preventDefault()
    event.stopPropagation()
    const surface = region.current?.querySelector('canvas')
    const picture = surface?.getBoundingClientRect() ?? canvas
    const [across, down] = [(event.clientX - picture.x) / Math.max(1, picture.width), (event.clientY - picture.y) / Math.max(1, picture.height)]
    commentPlace.set(null)
    void (surface ? sized(doc, surface) : Promise.resolve())
      .then(() => session.run('select.circle', { position: [across * doc.info.width, down * doc.info.height], radius: 2, mode: 'set' }))
      .then((answer) => {
        const objects = typeof answer === 'string' ? ((JSON.parse(answer) as { objects?: number[] }).objects ?? []) : []
        commentPlace.pick(objects)
        comments.startNew()
      })
      .catch(() => undefined)
      .finally(focusComposer)
  }
  return (
    <>
      {pins.length || outlines.length ? (
        <div className="scene-comment-pins" data-testid="scene-comment-pins">
          {pins.map(({ thread, x, y }) => {
            const props = comments.markerProps(thread, { onThreadOpenChange: closed(thread) })
            return props ? (
              <span key={thread} className="scene-comment-pin" data-thread={thread} style={{ left: x, top: y }} onPointerDown={(event) => event.stopPropagation()} onDoubleClick={(event) => event.stopPropagation()}>
                <CommentMarker {...props} />
              </span>
            ) : null
          })}
          {outlines.map((outline) => (
            <span key={outline.id} className="scene-comment-pending" data-testid="scene-comment-pending" data-object={outline.id} style={{ left: outline.x, top: outline.y, width: outline.width, height: outline.height }} />
          ))}
        </div>
      ) : null}
      {sceneSelected ? (
        <div className="scene-comment-scene-mark" data-testid="scene-comment-scene-mark">
          <span className="scene-comment-scene-label">{sceneLabel}</span>
        </div>
      ) : null}
      {place ? (
        <div className="scene-comment-place" data-testid="scene-comment-place" onPointerDown={press} onContextMenu={(event) => event.preventDefault()}>
          <span className="scene-comment-place-hint">{place.hint}</span>
        </div>
      ) : null}
    </>
  )
}

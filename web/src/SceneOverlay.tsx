import { useEffect, useRef, useState, type RefObject } from 'react'
import { CollaborationMarks, CollaborationOverlay, type CollaborationLocate, useHistoryAuthors, useKitEditor, useLeases, usePresence, type PresenceRect } from '@kition/base/editor'

/** Project exactly the targets currently displayed. The engine returns viewport pixels,
 * which follow the local camera. Scroll and CSS sizing are resolved when the SDK paints. */
export function SceneOverlay({ region }: { region: RefObject<HTMLDivElement | null> }) {
  const { host, session } = useKitEditor()
  const { peers } = usePresence(host)
  const { leases } = useLeases()
  const authors = useHistoryAuthors(host.historyAuthors)
  // A 3D pointer is a scene point. Feed its local projection to the same SDK
  // painter as a named caret. The ordinary overlay still handles real text ranges.
  const pointers = peers.flatMap(peer => Array.isArray(peer.viewport?.pointer) && !peer.caret && !peer.textRange ? [{
    ...peer, selection: [], caret: { object: peer.principal, field: 'viewport.pointer', offset: 0 },
  }] : [])
  const world = new Map(pointers.map(peer => [JSON.stringify(peer.caret), {pointer:peer.viewport?.pointer}]))
  const targets = new Set<string>()
  for (const key of world.keys()) targets.add(key)
  for (const p of peers) {
    for (const id of p.selection) targets.add(JSON.stringify(id))
    for (const t of [p.textRange, p.caret ?? p.textRange?.focus]) if (t) targets.add(JSON.stringify(t))
  }
  for (const l of leases) if (!l.holder.self) targets.add(JSON.stringify(l.scope))
  for (const a of authors) for (const id of a.objects) targets.add(JSON.stringify(id))
  const keys = JSON.stringify([...targets])
  const locations = JSON.stringify([...targets].map(s => world.get(s) ?? JSON.parse(s)))
  const [places, setPlaces] = useState(new Map<string, PresenceRect>())
  const doc = session.doc
  useEffect(() => {
    if (!doc || keys === '[]') return
    let current = true
    const ids = JSON.parse(keys) as string[]
    void doc.invoke<string>('collaborationPlaces', locations).then(result => {
      if (!current) return
      const rects: Array<PresenceRect | null> = JSON.parse(result)
      setPlaces(new Map(ids.flatMap((key, i) => rects[i] ? [[key, rects[i]!] as const] : [])))
    }).catch(() => { if (current) setPlaces(new Map()) })
    return () => { current = false }
  }, [doc, session.state, session.change, keys, locations])
  const locate: CollaborationLocate = target => {
    const r = places.get(JSON.stringify(target))
    const outer = region.current?.getBoundingClientRect()
    const canvas = region.current?.querySelector('canvas')
    if (!r || !outer || !canvas || !doc) return null
    const bounds = canvas.getBoundingClientRect()
    const sx = bounds.width / doc.info.width, sy = bounds.height / doc.info.height
    return { x: bounds.x - outer.x + sx * r.x, y: bounds.y - outer.y + sy * r.y, width: Math.max(2, sx * r.width), height: Math.max(3, sy * r.height) }
  }
  return <><CollaborationOverlay locate={locate} /><CollaborationMarks peers={pointers} leases={[]} locate={locate} /></>
}

/** A graph or the properties panel uses the bounds of the actual control, including its
 * current pan, zoom and scroll. Record ids also cover held records attributed to it. */
export function ScenePanelOverlay() {
  const { host, session } = useKitEditor()
  const { peers } = usePresence(host)
  const { leases } = useLeases()
  const authors = useHistoryAuthors(host.historyAuthors)
  const layer = useRef<HTMLDivElement>(null)
  const [tags, setTags] = useState<Record<string, string>>({})
  const show = (host.init.capabilities.includes('live-editing') || !!host.historyAuthors) &&
    (peers.some(p => p.selection.length > 0) || leases.some(l => !l.holder.self) || authors.some(a => a.objects.length > 0))
  useEffect(() => {
    if (!show || !session.doc) return
    let current = true
    void session.doc.invoke<string>('collaborationPanelIds').then(json => {
      if (current) setTags(JSON.parse(json))
    }).catch(() => { if (current) setTags({}) })
    return () => { current = false }
  }, [show, session.doc, session.change])
  if (!show) return null
  return <div className="scene-panel-marks" ref={layer}><CollaborationOverlay locate={target => {
    const root = layer.current?.parentElement
    if (!root || typeof target !== 'string') return null
    let id = target
    if (target.startsWith('{')) {
      try {
        const scope = JSON.parse(target)
        id = scope.id ?? scope.page?.replace(/^nodes\./, '') ?? ''
      } catch { return null }
    }
    const tag = tags[id]
    if (!tag) return null
    const origin = layer.current!.getBoundingClientRect()
    const selector = '[data-scene-record="' + CSS.escape(tag) + '"]'
    const elements = root.matches(selector) ? [root] : root.querySelectorAll<HTMLElement>(selector)
    return Array.from(elements, el => {
      const box = el.getBoundingClientRect()
      return {x:box.left-origin.left, y:box.top-origin.top, width:box.width, height:box.height}
    }).filter(r => r.width && r.height)
  }} /></div>
}

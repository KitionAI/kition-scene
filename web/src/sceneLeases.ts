import { useEffect, useLayoutEffect, useRef } from 'react'
import { KitRpcError } from '@kition/sdk/protocol'
import { useKitEditor, kitLeases, withObjectLease, type HostConnection, type KitEngine } from '@kition/sdk/editor'

type Scope = { type: 'object'; page: string; id: string } | { type: 'page'; page: string }
type Close = () => Promise<void>
type Lifetime = 'mode' | 'modal' | 'field' | 'pointer'
const keyOf = (s: Scope) => JSON.stringify(s.type === 'page' ? { type: 'page', page: s.page } : { type: 'object', page: s.page, id: s.id })

function overlaps(s: Scope, other: string) {
  if (other === '*') return true
  try {
    const b = JSON.parse(other) as Scope
    if (s.type === 'object' && b.type === 'object') return s.id === b.id
    return b.page === s.page
  } catch { return false }
}

function latch() {
  let open!: () => void
  const promise = new Promise<void>(r => { open = r })
  return { open, promise }
}

// A tool may submit a command on the same object while its pointer or mode holds a lease.
// Keep the host grant until the last local use ends. Release earlier grants on refusal.
function reservations(host: HostConnection) {
  const active = new Map<string, { users: number; entered: Promise<void>; finish: () => void; ended: Promise<void> }>()
  async function take(scope: Scope): Promise<Close> {
    const key = keyOf(scope)
    let grant = active.get(key)
    if (!grant) {
      const entered = latch(), done = latch()
      const other = kitLeases(host).list().find(l => !l.holder.self && overlaps(scope, l.scope))
      const ended = withObjectLease(host, other?.scope ?? key, async () => {
        entered.open()
        await done.promise
      }).then(outcome => {
        if (!outcome.granted) throw new KitRpcError(-32000, outcome.holder?.name ?? 'Edit refused', { reason: outcome.reason, holder: outcome.holder, scope: key })
      })
      grant = { users: 0, entered: Promise.race([entered.promise, ended]), finish: done.open, ended }
      active.set(key, grant)
    }
    const mine = grant
    mine.users++
    try { await mine.entered } catch (e) {
      if (active.get(key) === mine) active.delete(key)
      throw e
    }
    return async () => {
      if (--mine.users === 0) {
        active.delete(key)
        mine.finish()
        await mine.ended
      }
    }
  }
  return async (scopes: Scope[]) => {
    const grants: Close[] = []
    const drop = async () => { for (const close of grants.splice(0).reverse()) await close() }
    try { for (const scope of scopes) grants.push(await take(scope)) } catch (e) { await drop(); throw e }
    return drop
  }
}

function inspected(doc: KitEngine) {
  return doc.info.inspected as { objects?: {id:number}[]; mode?: { mode?: string; object?: number }; tool?: { id?: string; modal?: string | null } } | null
}

type Acquire = (command: string, params: Record<string, unknown>) => Promise<Close>
const gestures = new WeakMap<KitEngine, Acquire>()

/** Bind controls with local drafts to the same reservations as their eventual commands. */
export function useGestureLease() {
  const { session, report } = useKitEditor()
  const active = useRef<Promise<Close> | null>(null)
  function end() {
    const last = active.current
    active.current = null
    void last?.then(close => close(), () => {})
  }
  useEffect(() => end, [session.doc])
  return {
    async begin(command: string, params: Record<string, unknown>) {
      end()
      const acquire = session.doc && gestures.get(session.doc)
      if (!acquire) return true
      const next = acquire(command, params)
      active.current = next
      try { await next; return active.current === next }
      catch (error) {
        if (!(error instanceof KitRpcError)) report('Could not start the edit', error)
        return false
      }
    },
    end,
  }
}

export function useSceneLeases(host: HostConnection, doc: KitEngine | null, t: (key: string) => string) {
  const removed = useRef(false)
  useEffect(() => {
    if (removed.current) {
      removed.current = false
      host.notify({ level: 'info', title: t('editedObjectDeleted') })
    }
  })
  useLayoutEffect(() => {
    if (!doc || !host.init.capabilities.includes('lease') || host.readOnly) return
    const execute = doc.execute.bind(doc), tool = doc.tool.bind(doc), live = doc.liveUpdate.bind(doc)
    const edits = doc.commands().then(rows => new Set(rows.filter(c => c.mutates).map(c => c.id)))
    const reserve = reservations(host)
    const held = new Map<Lifetime, Close>()
    let disposed = false
    async function release(kind: Lifetime) {
      const close = held.get(kind)
      held.delete(kind)
      await close?.()
    }
    type Agent = Parameters<KitEngine['execute']>[3]
    async function acquire(command: string, params: Record<string, unknown>, agent?: Agent) {
      const context = agent ? JSON.stringify({ state: agent.state.state, set: agent.set }) : ''
      const scopes: Scope[] = JSON.parse(await doc!.invoke<string>('sceneLeaseScopes', command, JSON.stringify(params), context))
      return reserve(scopes)
    }
    gestures.set(doc, acquire)
    doc.execute = async (command, params = {}, origin, agent) => {
      const send = () => execute(command, params, origin, agent)
      const isMode = command.startsWith('mode.')
      const starts = command === 'modal.begin' ? 'modal' : command === 'object.previewTransform' && !params.end ? 'field' : isMode ? 'mode' : undefined
      const ends = command === 'modal.confirm' || command === 'modal.cancel' ? 'modal'
        : (command === 'object.previewTransform' && params.end) || command === 'object.transform' ? 'field' : undefined
      const exitsMode = isMode && held.has('mode') && (command !== 'mode.set' || params.mode === 'object')
      const needs = !exitsMode && (starts || (await edits).has(command)) && !(command === 'object.previewTransform' && params.end)
      let close: Close | undefined
      try {
        if (needs) close = await acquire(command, params, agent)
        if (disposed) throw new Error('Scene was closed')
        const answer = await send()
        if (starts && !agent && !exitsMode) {
          await release(starts)
          const mode = inspected(doc)?.mode?.mode
          if (close && (starts !== 'mode' || (mode && mode !== 'object' && mode !== 'textEdit'))) {
            held.set(starts, close)
            close = undefined
          }
        }
        if (exitsMode || (held.has('mode') && inspected(doc)?.mode?.mode === 'object')) await release('mode')
        if (held.has('modal') && command !== 'modal.begin' && !inspected(doc)?.tool?.modal) await release('modal')
        return answer
      } catch (error) {
        if (!agent && error instanceof KitRpcError && (error.data as { reason?: string })?.reason === 'held') return '{"active":false,"changed":false}'
        throw error
      } finally {
        await close?.()
        if (ends) await release(ends)
      }
    }
    const modelBatch = doc.modelBatch.bind(doc)
    doc.modelBatch = async request => {
      const close = await acquire('modelBatch', request)
      try { return await modelBatch(request) } finally { await close() }
    }
    let refusedPointer = false
    const guardedTool = async <T,>(name: Parameters<KitEngine['tool']>[0], args: unknown[] = [], settled = false, quiet = false) => {
      const event = name === 'pointer' ? JSON.parse(String(args[0])) : null
      const end = event?.action === 'up' || event?.action === 'cancel' || (name === 'toolKey' && ['Escape','Enter'].includes(String(args[0])))
      if (event?.action === 'down') {
        await release('pointer')
        refusedPointer = false
        const current = inspected(doc)
        const moving = ['move','rotate','scale','slide','knife','loopCut'].includes(current?.tool?.id ?? '')
        if (moving && event.button !== 'secondary') {
          try {
            const close = await acquire('pointer', {x:event.x, y:event.y})
            if (disposed) { await close(); throw new Error('Scene was closed') }
            held.set('pointer', close)
          }
          catch (e) { if (!(e instanceof KitRpcError)) throw e; refusedPointer = true }
        }
      }
      try {
        if (refusedPointer && (event || name === 'toolKey')) return { value: { busy: false } as T, changed: false }
        return await tool<T>(name, args, settled, quiet)
      } finally { if (end) { refusedPointer = false; await release('pointer') } }
    }
    // Pointer-up can arrive while pointer-down is waiting for the host. Preserve
    // their input order through both grant and refusal.
    let toolTail: Promise<unknown> = Promise.resolve()
    doc.tool = <T,>(name: Parameters<KitEngine['tool']>[0], args: unknown[] = [], settled = false, quiet = false) => {
      const next = toolTail.then(() => guardedTool<T>(name, args, settled, quiet))
      toolTail = next.catch(() => {})
      return next
    }
    doc.liveUpdate = async request => {
      const focused = document.activeElement?.closest<HTMLElement>('[data-edit-object]')
      const editingObject = focused?.dataset.editObject
      const wasModal = inspected(doc)?.tool?.modal
      const before = inspected(doc)?.mode
      const damage = await live(request)
      if (request.method === 'liveReceive' && editingObject && inspected(doc)?.objects?.every(o => o.id !== Number(editingObject))) {
        await release('field')
        removed.current = true
      }
      if (request.method === 'liveReceive' && wasModal && !inspected(doc)?.tool?.modal) {
        await release('modal')
        await release('pointer')
        removed.current = true
      }
      if (request.method === 'liveReceive' && before?.mode && before.mode !== 'object' && inspected(doc)?.mode?.mode === 'object') {
        await release('mode')
        removed.current = true
      }
      return damage
    }
    return () => {
      disposed = true
      gestures.delete(doc)
      doc.modelBatch = modelBatch
      doc.execute = execute
      doc.tool = tool
      doc.liveUpdate = live
      for (const kind of held.keys()) void release(kind)
    }
  }, [doc, host])
}

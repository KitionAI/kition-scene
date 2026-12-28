import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import { KitRpcError } from '@kition/base/protocol'
import { colourOf, useKitEditor, kitLeases, withObjectLease, type HostConnection, type KitEngine, type LeaseOptions, type LeaseOutcome } from '@kition/base/editor'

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

type Refusal = Extract<LeaseOutcome, { granted: false }>
const refusedWith = (key: string, outcome: Refusal) =>
  new KitRpcError(-32000, outcome.reason === 'unavailable' ? 'The other editors cannot be reached' : outcome.holder?.name ? `${outcome.holder.name} is editing this object` : 'Edit refused', { reason: outcome.reason, holder: outcome.holder, scope: key })

// A tool may submit a command on the same object while its pointer or mode holds a lease.
// Keep the host grant until the last local use ends. Release earlier grants on refusal.
function reservations(host: HostConnection, t: (key: string, values?: Record<string, string>) => string) {
  const active = new Map<string, { users: number; entered: Promise<void>; finish: () => void; ended: Promise<void> }>()
  const leases = kitLeases(host)
  /**
   * A grant taken earlier (a press, a mode, a transform or a field under way) may have expired while
   * the connection was down, and someone else may hold it now: before the edit that writes, this
   * session confirms it still holds it, else asks again (lease gap L2). A refusal tells the person.
   */
  async function confirm(key: string) {
    const outcome = await leases.reconfirm(key)
    if (outcome.granted) return
    if (outcome.reason === 'held') {
      const { holder } = outcome
      const title = holder ? t('leaseHeld', { name: holder.name }) : t('leaseHeldSomeone')
      const coloured = holder && (holder.color || host.init.capabilities.includes('notice-color'))
      host.notify(coloured ? { level: 'info', title, color: colourOf(holder.principalId, holder.color) } : { level: 'info', title })
    } else if (outcome.reason === 'unavailable') host.notify({ level: 'warning', title: t('leaseUnreachable') })
    throw refusedWith(key, outcome)
  }
  async function take(scope: Scope, options?: LeaseOptions): Promise<Close> {
    const key = keyOf(scope)
    let grant = active.get(key)
    if (!grant) {
      const entered = latch(), done = latch()
      const other = kitLeases(host).list().find(l => !l.holder.self && overlaps(scope, l.scope))
      const ended = withObjectLease(host, other?.scope ?? key, async () => {
        entered.open()
        await done.promise
      }, options).then(outcome => {
        if (!outcome.granted) throw refusedWith(key, outcome)
      })
      grant = { users: 0, entered: Promise.race([entered.promise, ended]), finish: done.open, ended }
      active.set(key, grant)
    } else if (grant.users > 0) {
      // Reused while another use holds it: confirmed below, once that use has it.
      grant.users++
      const mine = grant
      const close = async () => {
        if (--mine.users === 0) {
          if (active.get(key) === mine) active.delete(key)
          mine.finish()
          await mine.ended
        }
      }
      try {
        await mine.entered
        await confirm(key)
      } catch (e) {
        await close()
        throw e
      }
      return close
    }
    const mine = grant
    mine.users++
    try { await mine.entered } catch (e) {
      if (active.get(key) === mine) active.delete(key)
      throw e
    }
    return async () => {
      if (--mine.users === 0) {
        if (active.get(key) === mine) active.delete(key)
        mine.finish()
        await mine.ended
      }
    }
  }
  const reserve = async (scopes: Scope[], options?: LeaseOptions) => {
    const grants: Close[] = []
    const drop = async () => { for (const close of grants.splice(0).reverse()) await close() }
    try { for (const scope of scopes) grants.push(await take(scope, options)) } catch (e) { await drop(); throw e }
    return drop
  }
  /** Confirms every grant held now (before a press's release or a key that commits a tool's edit). */
  const confirmHeld = async () => {
    for (const [key, grant] of [...active]) {
      try { await grant.entered } catch { continue }
      await confirm(key)
    }
  }
  return { reserve, confirmHeld }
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

export function useSceneLeases(host: HostConnection, doc: KitEngine | null, t: (key: string, values?: Record<string, string>) => string) {
  // An effect from the previous render can still be pending when the peer update
  // finishes. Publish the notice with the new render, after the session reports
  // the revision to the host, and only for the document that lost the edit.
  const [removedFrom, setRemovedFrom] = useState<KitEngine | null>(null)
  useEffect(() => {
    if (!removedFrom) return
    setRemovedFrom(null)
    if (removedFrom === doc) host.notify({ level: 'info', title: t('editedObjectDeleted') })
  }, [doc, host, removedFrom, t])
  useLayoutEffect(() => {
    if (!doc || !host.init.capabilities.includes('lease') || host.readOnly) return
    const execute = doc.execute.bind(doc), tool = doc.tool.bind(doc), live = doc.liveUpdate.bind(doc)
    const edits = doc.commands().then(rows => new Set(rows.filter(c => c.mutates).map(c => c.id)))
    const { reserve, confirmHeld } = reservations(host, t)
    const held = new Map<Lifetime, Close>()
    let disposed = false
    async function release(kind: Lifetime) {
      const close = held.get(kind)
      held.delete(kind)
      await close?.()
    }
    type Agent = Parameters<KitEngine['execute']>[3]
    /** What a caller states after a command and its parameters: whose step it is, an agent's state, its form. */
    type Stated = Parameters<KitEngine['execute']> extends [unknown, unknown?, ...infer Rest] ? Rest : never
    async function acquire(command: string, params: Record<string, unknown>, agent?: Agent) {
      const context = agent ? JSON.stringify({ state: agent.state.state, set: agent.set }) : ''
      let scopes: Scope[]
      try {
        scopes = JSON.parse(await doc!.invoke<string>('sceneLeaseScopes', command, JSON.stringify(params), context))
      } catch (error) {
        // The engine's trial run found a change no lease covers: refused, never written uncoordinated (L4).
        if (!String(error instanceof Error ? error.message : error).includes('unplanned')) throw error
        if (!agent) host.notify({ level: 'warning', title: t('leaseUnplanned') })
        throw new KitRpcError(-32000, 'This change cannot be coordinated with the other editors', { reason: 'unplanned' })
      }
      // A comment thread is leased with the comment permission: a commenter may take it.
      return reserve(scopes, command.startsWith('comment.') ? { permission: 'comment' } : undefined)
    }
    gestures.set(doc, acquire)
    doc.execute = async (command, params = {}, ...stated: Stated) => {
      // All of it goes on to the engine: without the form, it reads a host's step as the editor's own.
      const send = () => execute(command, params, ...stated)
      const [origin, agent] = stated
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
        const reason = error instanceof KitRpcError ? (error.data as { reason?: string } | undefined)?.reason : undefined
        // A transform whose leases are gone does not commit: it goes back, as Escape takes it back.
        if (reason && command === 'modal.confirm') await execute('modal.cancel', {}, origin, agent).catch(() => undefined)
        // The person was told (another editor has it, the others cannot be reached, it cannot be coordinated).
        if (!agent && (reason === 'held' || reason === 'unavailable' || reason === 'unplanned')) return '{"active":false,"changed":false}'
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
      // The release (or Enter) commits what the press began: the held grants must still be this
      // session's. When one is gone, the gesture is cancelled instead and nothing is written (L2).
      const commits = event?.action === 'up' || (name === 'toolKey' && String(args[0]) === 'Enter')
      if (commits && !refusedPointer && held.size) {
        try { await confirmHeld() } catch (e) {
          if (!(e instanceof KitRpcError)) throw e
          refusedPointer = true
          const cancel = event ? [JSON.stringify({ ...event, action: 'cancel' })] : ['Escape']
          try { await tool(name, cancel, settled, quiet) } catch { /* nothing under way */ }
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
      if (request.method !== 'liveReceive') return damage
      const after = inspected(doc)
      const lostField = editingObject && after?.objects?.every(o => o.id !== Number(editingObject))
      const lostModal = wasModal && !after?.tool?.modal
      const lostMode = before?.mode && before.mode !== 'object' && after?.mode?.mode === 'object'
      if (lostField) await release('field')
      if (lostModal) {
        await release('modal')
        await release('pointer')
      }
      if (lostMode) await release('mode')
      if (!disposed && (lostField || lostModal || lostMode)) setRemovedFrom(doc)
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

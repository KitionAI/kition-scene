import { useRef, useState, type ReactNode } from 'react'
import { useKitEditor } from '@kition/base/editor'
import { useGestureLease } from './sceneLeases'

/** A text box owns the reservation until blur, a scrubber until release or cancel. */
export function LeaseFields({ command, params, children }: { command: string; params: Record<string, unknown>; children: ReactNode }) {
  const { host } = useKitEditor()
  const lease = useGestureLease()
  const editing = useRef<Element | null>(null)
  const [generation, setGeneration] = useState(0)
  function begin(target: EventTarget) {
    if (!(target instanceof HTMLElement) || !host.init.capabilities.includes('lease') || host.readOnly) return
    const field = target.closest('.kui-number-field, input:not([type=checkbox]), [role=slider]')
    if (!field || editing.current === field) return
    editing.current = field
    void lease.begin(command, params).then(granted => {
      if (!granted && editing.current === field) {
        editing.current = null
        // Discard the native input draft without delivering a blur commit.
        setGeneration(n => n + 1)
      }
    })
  }
  function end() {
    editing.current = null
    lease.end()
  }
  return <div key={generation} style={{ display: 'contents' }} data-lease-fields="" data-edit-object={typeof params.object === 'number' ? params.object : undefined}
    onFocusCapture={e => { if (e.target.closest('[data-lease-fields]') === e.currentTarget) begin(e.target) }}
    onBlur={e => { if (editing.current?.contains(e.target)) end() }}
    onPointerDownCapture={e => { if (e.button === 0 && (e.target as Element).closest('[data-lease-fields]') === e.currentTarget) begin(e.target) }}
    onPointerCancel={end}
    onPointerUp={() => { if (!editing.current?.contains(document.activeElement) || document.activeElement?.tagName !== 'INPUT') end() }}>
    {children}
  </div>
}

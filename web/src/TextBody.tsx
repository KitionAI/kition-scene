import { useLayoutEffect, useRef } from 'react'
import { Textarea, useKitEditor } from '@kition/base/editor'

// The DOM owns the draft during composition. Each completed input submits only the
// characters that changed, addressed in the text the person actually saw.
export function TextBody({ object, body, disabled }: { object: number; body: string; disabled: boolean }) {
  const { run } = useKitEditor()
  const element = useRef<HTMLTextAreaElement>(null)
  const basis = useRef(body)
  const selection = useRef<number | null>(null)
  const composing = useRef(false)
  const pending = useRef(0)
  const latest = useRef(body)
  latest.current = body

  function refresh() {
    const el = element.current
    if (!el || composing.current || pending.current) return
    const next = latest.current
    basis.current = next
    if (el.value === next) return
    const { start, end, insert } = difference(el.value, next)
    // setRangeText preserves the selection direction and the scroll in a focused field.
    el.setRangeText(insert, start, end, 'preserve')
  }
  useLayoutEffect(refresh, [body])

  async function submit(el: HTMLTextAreaElement) {
    if (composing.current || el.value === basis.current) return
    const before = basis.current
    const { start, end, insert } = difference(before, el.value, selection.current)
    basis.current = el.value
    selection.current = null
    pending.current++
    try {
      await run('text.insert', { object, text: insert, index: Array.from(before.slice(0, start)).length, count: Array.from(before.slice(start, end)).length, basis: before })
    } finally {
      pending.current--
      // The session publishes its new inspection in the same update as the command result.
      requestAnimationFrame(refresh)
    }
  }
  return <Textarea ref={element} className="scene-text-body" rows={Math.min(6, Math.max(2, body.split('\n').length))}
    defaultValue={body} disabled={disabled} data-testid="scene-text-body"
    onBeforeInput={event => { selection.current = event.currentTarget.selectionStart }}
    onCompositionStart={event => { composing.current = true; selection.current = event.currentTarget.selectionStart }}
    onCompositionEnd={event => { composing.current = false; void submit(event.currentTarget); refresh() }}
    onChange={event => { void submit(event.currentTarget) }} />
}

function difference(before: string, after: string, at: number | null = null) {
  const old = Array.from(before), fresh = Array.from(after)
  const limit = at == null ? old.length : Array.from(before.slice(0, at)).length
  let prefix = 0
  while (prefix < Math.min(limit, fresh.length) && old[prefix] === fresh[prefix]) prefix++
  let suffix = 0
  while (suffix < Math.min(old.length, fresh.length) - prefix && old[old.length-1-suffix] === fresh[fresh.length-1-suffix]) suffix++
  return { start: old.slice(0, prefix).join('').length, end: old.slice(0, old.length-suffix).join('').length, insert: fresh.slice(prefix, fresh.length-suffix).join('') }
}

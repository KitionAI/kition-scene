import { useEffect, useRef, type MouseEvent } from 'react'
import { NumberField } from '@kition/base/editor'
import { parseNumberExpression, type NumberFieldHandle } from '@kition/tessera/ui'

/** Digits after the point that `step` has (0.1 → 1, 1 → 0). */
function decimalsOf(step: number) {
  if (!Number.isFinite(step) || step <= 0) return 0
  const text = String(step)
  const dot = text.indexOf('.')
  return dot === -1 ? 0 : text.length - dot - 1
}

/** Each length unit a field reads, in metres. */
const LENGTHS: Record<string, number> = { mm: 0.001, cm: 0.01, m: 1, km: 1000, in: 0.0254, ft: 0.3048 }
/** Each angle unit a field reads, in degrees. */
const ANGLES: Record<string, number> = { deg: 1, '°': 1, rad: 180 / Math.PI }

/**
 * The units a field whose unit shows as `unit` reads: lengths for `m` and `mm`, angles for `°`, and
 * none for another suffix (`px`, `m/s`), which is only allowed after the number.
 */
function unitsOf(unit: string | undefined) {
  if (unit && Object.hasOwn(LENGTHS, unit)) return LENGTHS
  if (unit && Object.hasOwn(ANGLES, unit)) return ANGLES
  return {}
}

/** Gives the keyboard back to the editor (the viewport's shortcuts) after a field. */
export function focusEditor() {
  document.querySelector<HTMLElement>('.kui-app')?.focus({ preventScroll: true })
}

/** What the pointer's field offers the keys and its right-click menu (the field under the pointer). */
export type FieldActions = {
  label: string
  copy: () => void
  /** Null when the field cannot be changed (read-only). */
  paste: (() => void) | null
  /** Null when the field has no default the engine describes. */
  reset: (() => void) | null
  /** Null when the property is not animatable. */
  insertKey: (() => void) | null
}

/** Each field's actions, by its element. */
const fields = new WeakMap<Element, FieldActions>()

/** Where the pointer last was on the page, in client pixels. */
const pointer = { x: 0, y: 0, seen: false }
if (typeof window !== 'undefined') {
  const seen = (event: globalThis.PointerEvent | globalThis.MouseEvent) => {
    pointer.x = event.clientX
    pointer.y = event.clientY
    pointer.seen = true
  }
  window.addEventListener('pointermove', seen, { capture: true, passive: true })
  window.addEventListener('pointerdown', seen, { capture: true, passive: true })
  window.addEventListener('mousemove', seen, { capture: true, passive: true })
}

/** The field under the pointer, if any (found where the pointer is when a key goes down). */
function hoveredField() {
  if (!pointer.seen) return null
  const element = document.elementFromPoint(pointer.x, pointer.y)?.closest('.kui-number-field')
  return element ? (fields.get(element) ?? null) : null
}

/** The value Ctrl/Cmd+C over a field took (also given to the system clipboard when it allows). */
let copied: string | null = null

/** The event a field's right button sends: the editor opens its menu at the pointer. */
export const FIELD_MENU_EVENT = 'scene-field-menu'
export type FieldMenuDetail = { at: { x: number; y: number }; actions: FieldActions }

/**
 * Over a field, Backspace resets it to its default and Ctrl/Cmd+C and Ctrl/Cmd+V copy and paste
 * its value; answers whether `event` was one of those.
 */
export function fieldKey(event: Pick<globalThis.KeyboardEvent, 'code' | 'key' | 'metaKey' | 'ctrlKey' | 'altKey' | 'shiftKey' | 'preventDefault' | 'stopPropagation'>) {
  if (event.altKey || event.shiftKey) return false
  const field = hoveredField()
  if (!field) return false
  const command = event.metaKey || event.ctrlKey
  let action: (() => void) | null = null
  if (!command && event.key === 'Backspace') action = field.reset ?? (() => undefined)
  else if (command && event.code === 'KeyC') action = field.copy
  else if (command && event.code === 'KeyV') action = field.paste ?? (() => undefined)
  if (!action) return false
  event.preventDefault()
  event.stopPropagation()
  action()
  return true
}

/** For tests: the value Ctrl/Cmd+C over a field took last. */
declare global {
  interface Window {
    sceneFieldCopied?: () => string | null
  }
}
if (import.meta.env.DEV && typeof window !== 'undefined') window.sceneFieldCopied = () => copied

export type NumberBoxProps = {
  label: string
  value: number
  min: number
  max: number
  /** What dragging the label and the arrow keys move the value by. */
  step: number
  /**
   * Digits after the point a value keeps, typed or dragged (`step`'s by default). With it given,
   * the field shows no trailing zeros (0.05, not 0.050).
   */
  precision?: number
  /** The unit shown after the value: `m` and `mm` take lengths, `°` angles (see `unitsOf`). */
  unit?: string
  disabled?: boolean
  testId?: string
  /** The label is the row's own, shown beside the field already: a narrow grip stands in for it. */
  grip?: boolean
  /** Called while dragging with `final: false`, and once with `final: true` on release, Enter, an arrow, or blur. */
  onChange: (value: number, final: boolean) => void
  /** A drag let go of with Escape: the value goes back to where it was. */
  onCancel?: () => void
  /** Puts the field (and the vector it belongs to) back to its default; none when it has none. */
  onReset?: () => void
  /** Keys the property the field shows at the current frame; none when it is not animatable. */
  onInsertKey?: () => void
  /** What its right-click menu is titled (`Location X`); the label by default. */
  title?: string
}

/**
 * Tessera's boxed `NumberField` with Scene's number entry around it. The field itself keeps a
 * typed value to `precision` apart from `step`, reads units and arithmetic through Tessera's
 * `parseNumberExpression` (`50cm`, `1+1`, `90deg`; `2 + 2mm` is 4 mm), shakes
 * and puts the value back on an entry that does not read, scrubs from its label with the primary
 * button only (Shift finely, Ctrl/Cmd in whole tens of steps), previews a drag with `final: false`
 * and ends it with exactly one `final: true` (a plain click on the label sends nothing), cancels a
 * drag on Escape, types into the box after a click on the label, ignores the wheel, and gives the
 * keyboard back to the editor after Enter or Escape. Scene adds, through the field's hooks:
 * Backspace, Ctrl/Cmd+C and Ctrl/Cmd+V over the field (`fieldKey`, with the field's element and its
 * `commit`), and the right button's menu (Copy, Paste, Reset to Default, Insert Keyframe).
 */
export function NumberBox({ label, value, min, max, step, precision, unit, disabled, testId, grip, onChange, onCancel, onReset, onInsertKey, title }: NumberBoxProps) {
  const digits = precision ?? decimalsOf(step)
  /** The box's text, and what Ctrl/Cmd+C copies. */
  const format = (number: number) => {
    const fixed = number.toFixed(digits)
    return precision == null || !fixed.includes('.') ? fixed : fixed.replace(/\.?0+$/, '')
  }
  const units = unitsOf(unit)
  const element = useRef<HTMLElement>(null)
  const handle = useRef<NumberFieldHandle>(null)

  useEffect(() => {
    const field = element.current
    if (!field) return undefined
    fields.set(field, self.current)
    // A press on the label scrubs; WebKit may take a drag from it for a drag of its text (with
    // Ctrl held, for one), which ends the scrub and drops the label's text into the box.
    const noTextDrag = (event: DragEvent) => {
      if (event.target instanceof Element && event.target.closest('.kui-number-field-label')) event.preventDefault()
    }
    field.addEventListener('dragstart', noTextDrag)
    return () => {
      fields.delete(field)
      field.removeEventListener('dragstart', noTextDrag)
    }
    // The field's element and the actions' object stay the same for the field's life.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [])

  const actions = useRef<FieldActions | null>(null)
  actions.current = {
    label: title ?? label,
    copy: () => {
      const shown = format(value)
      copied = shown
      void navigator.clipboard?.writeText(shown).catch(() => undefined)
    },
    paste: disabled ? null : () => {
      if (copied != null) handle.current?.commit(copied)
    },
    reset: disabled || !onReset ? null : () => onReset(),
    insertKey: disabled || !onInsertKey ? null : () => onInsertKey(),
  }
  const self = useRef<FieldActions>({
    get label() {
      return actions.current?.label ?? ''
    },
    copy: () => actions.current?.copy(),
    get paste() {
      return actions.current?.paste ?? null
    },
    get reset() {
      return actions.current?.reset ?? null
    },
    get insertKey() {
      return actions.current?.insertKey ?? null
    },
  } as FieldActions)

  const openMenu = (event: MouseEvent<HTMLElement>) => {
    event.preventDefault()
    event.stopPropagation()
    const detail: FieldMenuDetail = { at: { x: event.clientX, y: event.clientY }, actions: self.current }
    window.dispatchEvent(new CustomEvent(FIELD_MENU_EVENT, { detail }))
  }

  return (
    <NumberField
      label={label}
      value={value}
      min={min}
      max={max}
      step={step}
      precision={precision}
      unit={unit}
      parse={(text) => parseNumberExpression(text, units, { unit })}
      format={format}
      disabled={disabled}
      testId={testId}
      grip={grip}
      selectOnFocus
      fineShift
      onChange={onChange}
      // Always given, so Escape cancels every drag (the field listens for it only with a handler).
      onCancel={() => onCancel?.()}
      onDone={focusEditor}
      onContextMenu={openMenu}
      fieldRef={element}
      handleRef={handle}
    />
  )
}

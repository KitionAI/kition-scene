import { ScenePanelOverlay } from './SceneOverlay'
import { LeaseFields } from './LeaseFields'
import { PresenceBadges } from './Presence'
import { createContext, useContext, useEffect, useRef, useState, type DragEvent as ReactDragEvent, type KeyboardEvent as ReactKeyboardEvent, type MouseEvent as ReactMouseEvent, type ReactNode } from 'react'
import { ArrowDownIcon, ArrowUpIcon, BoxIcon, CameraIcon, WaypointsIcon, CheckIcon, EyeIcon, EyeOffIcon, Grid2x2Icon, LightbulbIcon, Move3dIcon, PlusIcon, SplineIcon, TrashIcon, TypeIcon, type IconComponent } from '@kition/tessera/icons/react'
import {
  Button,
  Checkbox,
  Choice,
  ColorPicker,
  ContextMenu,
  IconButton,
  MenuButton,
  MenuItem,
  NumberField,
  Panel,
  PanelSection,
  Popover,
  PopoverContent,
  PopoverTrigger,
  Segmented,
  TextInput,
  useKitEditor,
  useReadOnly,
} from '@kition/base/editor'
import { SwatchButton, TreeView, type ListDropTarget, type ListRow } from '@kition/tessera/ui'
import { NumberBox } from './NumberBox'
import { runAsOne, runKeyed, uniqueName } from './keying'
import { MenuRows, type PointerMenuRow } from './PointerMenu'
import { TextureSlot } from './TextureSlot'
import { WorldImageSlot } from './WorldImage'
import { RigSections } from './PosePanel'
import { ShapeSections } from './CurvePanel'
import { LatticeSection } from './LatticePanel'
import { DisplaceImageFields, ModifierGroup, moreModifierFields } from './ModifierFields'
import { ConstraintsSection } from './Constraints'
import { ActionsSection, DriversSection, KeyingSetsSection } from './AnimationPanel'
import { PhysicsSection, PhysicsWorldSection } from './PhysicsPanel'
import { ParticlesSection } from './Particles'
import { MultiresFields, SculptSections } from './SculptPanel'
import { GeometryNodesFields } from './NodeEditor'
import { CompositingRows } from './Compositor'
import { axisFlags, childrenOf, flagList, linearHex, type Modifier, type SceneInfo, type SceneObject, type Vec3 } from './scene'

const TYPE_ICONS: Record<SceneObject['kind'], IconComponent> = { mesh: BoxIcon, light: LightbulbIcon, camera: CameraIcon, empty: Move3dIcon, armature: WaypointsIcon, curve: SplineIcon, text: TypeIcon, lattice: Grid2x2Icon }
const round = (value: number, digits = 4) => Math.round(value * 10 ** digits) / 10 ** digits
/** A camera's lens and sensor are stored in metres and shown in millimetres. */
const millimetres = (metres: number) => round(metres * 1000, 3)
const metres = (millimetres: number) => millimetres / 1000
/**
 * What Reset to Default puts an object's transform back to: what Alt+G, Alt+R and Alt+S clear it
 * to (the engine's identity transform).
 */
const CLEARED: { location: Vec3; rotation: Vec3; scale: Vec3 } = { location: [0, 0, 0], rotation: [0, 0, 0], scale: [1, 1, 1] }
/** Whether a property is keyed on this frame, animated, or neither (the field's tint). */
const keyState = (object: SceneObject, property: string) => (object.keyedNow.includes(property) ? 'keyed' : object.animated.includes(property) ? 'animated' : undefined)

/** A run that refreshes the editor; failures toast. */
export function useRun() {
  const { run } = useKitEditor()
  return (command: string, params: Record<string, unknown>) => void run(command, params)
}

// ---------------------------------------------------------------- fields

/** The label of the row a field sits in: a field labelled the same shows a grip instead. */
const RowLabel = createContext<string | null>(null)

/** A labelled row of the properties grid. */
export function Row({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="scene-row">
      <span className="scene-row-label">{label}</span>
      <div className="scene-row-value">
        <RowLabel.Provider value={label}>{children}</RowLabel.Provider>
      </div>
    </div>
  )
}

/**
 * One number that commits once (on release, Enter, or blur), showing its draft meanwhile; `onPreview`
 * hears the draft while the label is dragged (null when the drag ends without a value). `precision`
 * keeps typed values to that many digits, whatever the step (which drags and the arrow keys use).
 */
export function NumberInput({ label, value, onCommit, onPreview, min = -1e6, max = 1e6, step = 0.01, precision, unit, testId, track, defaultValue, onReset, onInsertKey, title }: { label: string; title?: string; value: number; onCommit: (value: number) => void; onPreview?: (value: number | null) => void; min?: number; max?: number; step?: number; precision?: number; unit?: string; testId?: string; track?: boolean; defaultValue?: number | null; onReset?: () => void; onInsertKey?: () => void }) {
  const readOnly = useReadOnly()
  const rowLabel = useContext(RowLabel)
  const [draft, setDraft] = useState<number | null>(null)
  // The value a drag started from: a preview shows the draft in the scene, so `value` follows it.
  const base = useRef<number | null>(null)
  useEffect(() => {
    if (base.current == null) setDraft(null)
  }, [value])
  const change = (next: number, final: boolean) => {
    if (!final) {
      base.current ??= value
      setDraft(next)
      onPreview?.(next)
      return
    }
    const from = base.current ?? value
    base.current = null
    setDraft(null)
    if (Math.abs(next - from) > 1e-9) onCommit(next)
    else onPreview?.(null)
  }
  const cancel = () => {
    base.current = null
    setDraft(null)
    onPreview?.(null)
  }
  // A slider row keeps kit-editor's field (its track is the control). Escape during a drag of its
  // label, a cancelled pointer, or a drag let go of where it began puts the draft back and commits
  // nothing, as with a number box.
  if (track) {
    return <NumberField label={label} value={draft ?? round(value)} min={min} max={max} step={step} unit={unit} track disabled={readOnly} testId={testId} onChange={change} onCancel={cancel} />
  }
  return (
    <NumberBox
      label={label}
      value={draft ?? round(value)}
      min={min}
      max={max}
      step={step}
      precision={precision}
      unit={unit}
      disabled={readOnly}
      testId={testId}
      grip={rowLabel === label}
      onChange={change}
      onCancel={cancel}
      onReset={onReset ?? (defaultValue != null ? () => Math.abs(value - defaultValue) > 1e-9 && onCommit(defaultValue) : undefined)}
      onInsertKey={onInsertKey}
      title={title ?? (rowLabel && rowLabel !== label ? `${rowLabel} ${label}` : undefined)}
    />
  )
}

/**
 * The defaults the engine describes, by command and parameter (a description with the value in
 * brackets, `Index of refraction (1.5)`), or null: a field resets to nothing else.
 */
export function useDescribedDefaults() {
  const { commands } = useKitEditor()
  return (command: string, key: string): number | null => {
    // The engine's schemas are the parameters by name (a JSON schema's `properties` too); a
    // dotted key (`dof.fStop`) names a member of an object parameter.
    type Node = { description?: string; properties?: Record<string, Node> }
    const schema = commands.find((item) => item.id === command)?.schema as (Record<string, Node> & { properties?: Record<string, Node> }) | undefined
    let fields: Record<string, Node> | undefined = schema?.properties ?? schema
    let node: Node | undefined
    for (const part of key.split('.')) {
      node = fields?.[part]
      fields = node?.properties
    }
    const description = node?.description ?? ''
    const found = /\((-?\d+(?:\.\d+)?)\)/.exec(description)
    return found ? Number(found[1]) : null
  }
}

/**
 * Sends a number field's draft as `command` while its label is dragged: one request in flight,
 * the newest draft next, and `{ end: true }` once the drag ends without a value. `settle` is called
 * before the final value commits, so no draft sent later undoes it.
 */
function usePreview(command: string) {
  const { session } = useKitEditor()
  const state = useRef<{ busy: boolean; next: Record<string, unknown> | null; previewing: boolean }>({ busy: false, next: null, previewing: false })
  const latest = useRef(session)
  latest.current = session
  const pump = () => {
    const current = state.current
    if (current.busy || !current.next) return
    const params = current.next
    current.next = null
    current.busy = true
    void latest.current
      .run(command, params)
      .catch(() => undefined)
      .finally(() => {
        current.busy = false
        pump()
      })
  }
  return {
    show: (params: Record<string, unknown> | null) => {
      const current = state.current
      if (params) current.previewing = true
      else if (!current.previewing) return
      else current.previewing = false
      current.next = params ?? { end: true }
      pump()
    },
    /** The final value is on its way: drafts not yet sent are dropped (the final change ends the preview). */
    settle: () => {
      state.current.next = null
      state.current.previewing = false
    },
  }
}

/** X, Y, and Z of one vector; a change sends the whole vector, a drag of a label previews it. */
export function VectorRow({ label, value, unit, step, precision, onCommit, onPreview, testId, animated, defaults, onInsertKey }: { label: string; value: Vec3; unit?: string; step?: number; precision?: number; onCommit: (value: Vec3) => void; onPreview?: (value: Vec3 | null) => void; testId: string; animated?: 'keyed' | 'animated'; defaults?: Vec3; onInsertKey?: () => void }) {
  // Backspace over one of the three resets all three (the reset of a vector).
  const reset = defaults && value.some((item, index) => Math.abs(item - defaults[index]) > 1e-9) ? () => onCommit([...defaults]) : defaults ? () => undefined : undefined
  return (
    <Row label={label}>
      <div className="scene-vector" data-animated={animated} data-testid={animated ? `${testId}-${animated}` : undefined}>
        {(['X', 'Y', 'Z'] as const).map((axis, index) => {
          const vector = (next: number): Vec3 => {
            const changed: Vec3 = [...value]
            changed[index] = next
            return changed
          }
          return (
            <NumberInput
              key={axis}
              label={axis}
              value={value[index]}
              unit={unit}
              step={step}
              precision={precision}
              testId={`${testId}-${axis.toLowerCase()}`}
              onPreview={onPreview ? (next) => onPreview(next == null ? null : vector(next)) : undefined}
              onCommit={(next) => onCommit(vector(next))}
              onReset={reset}
              onInsertKey={onInsertKey}
            />
          )
        })}
      </div>
    </Row>
  )
}

/** A colour swatch that opens a picker; the colour commits when a drag ends. */
function ColorRow({ label, value, onCommit, testId }: { label: string; value: readonly number[]; onCommit: (hex: string) => void; testId: string }) {
  const readOnly = useReadOnly()
  const hex = linearHex(value)
  const rgb = [Number.parseInt(hex.slice(1, 3), 16), Number.parseInt(hex.slice(3, 5), 16), Number.parseInt(hex.slice(5, 7), 16)] as const
  const [draft, setDraft] = useState<readonly [number, number, number] | null>(null)
  const shown = draft ?? rgb
  const toHex = (color: readonly number[]) => `#${color.map((channel) => Math.round(channel).toString(16).padStart(2, '0')).join('')}`
  return (
    <Row label={label}>
      <Popover>
        <PopoverTrigger asChild>
          <SwatchButton className="scene-swatch" color={toHex(shown)} label={<code>{toHex(shown)}</code>} disabled={readOnly} aria-label={label} data-testid={testId} />
        </PopoverTrigger>
        <PopoverContent align="end" className="scene-color-popover">
          <ColorPicker
            value={shown}
            testId={`${testId}-picker`}
            onChange={(next, final) => {
              if (!final) return setDraft(next)
              setDraft(null)
              onCommit(toHex(next))
            }}
          />
        </PopoverContent>
      </Popover>
    </Row>
  )
}

// ---------------------------------------------------------------- outliner

/** The event F2 sends to the outliner: the row of object `detail` starts renaming. */
export const RENAME_EVENT = 'scene-rename'

/** Ctrl/Cmd+A: Apply Transform for the editor, not a list's Select All. */
const selectAllKey = (event: ReactKeyboardEvent) => (event.ctrlKey || event.metaKey) && !event.shiftKey && !event.altKey && event.key.toLowerCase() === 'a'

/** A Tessera list's `onKeyDown`: Ctrl/Cmd+A stays the editor's shortcut (Apply Transform). */
export function leaveSelectAll(event: ReactKeyboardEvent) {
  if (selectAllKey(event)) event.preventDefault()
}

/** What an outliner drag carries: the dragged object's id. */
const OBJECT_MIME = 'application/x-kition-scene-object'

/** `id` and every object under it. */
function hierarchy(objects: SceneObject[], id: number): number[] {
  const found = [id]
  for (let index = 0; index < found.length && found.length <= objects.length; index += 1) {
    for (const child of objects) if (child.parent === found[index] && !found.includes(child.id)) found.push(child.id)
  }
  return found
}

/** The outliner's rows in display order: each object, then the objects under it, one level deeper. */
function outlinerRows(objects: SceneObject[], parent: number | null = null, depth = 0, out: Array<{ object: SceneObject; depth: number }> = []) {
  for (const object of childrenOf(objects, parent)) {
    out.push({ object, depth })
    outlinerRows(objects, object.id, depth + 1, out)
  }
  return out
}

/**
 * The outliner (Tessera's TreeView): a click selects (Ctrl/Cmd or Shift adds), a double click, Enter
 * or F2 renames in place, the eye hides or shows without selecting, a parent's toggle opens and
 * closes its children. A row dragged onto another makes that object its parent (keeping where it
 * is), a row dragged to the empty space below the rows clears its parent; the right button opens
 * the row's menu (Rename, Duplicate, Delete, Hide or Show, Select Hierarchy, Clear Parent).
 */
function Outliner({ info }: { info: SceneInfo }) {
  const { phrase: p, t, run: runNow } = useKitEditor()
  const readOnly = useReadOnly()
  const run = useRun()
  const [menu, setMenu] = useState<{ at: { x: number; y: number }; id: number } | null>(null)
  const [renaming, setRenaming] = useState<string | null>(null)
  // The parents whose children are closed (the person's view; not in the file).
  const [closed, setClosed] = useState<ReadonlySet<number>>(() => new Set())
  const dragging = useRef<number | null>(null)
  const latest = useRef(info)
  latest.current = info
  // F2 renames the active object here, in its row.
  useEffect(() => {
    const rename = (event: Event) => {
      if (!readOnly) setRenaming(String((event as CustomEvent<number>).detail))
    }
    window.addEventListener(RENAME_EVENT, rename)
    return () => window.removeEventListener(RENAME_EVENT, rename)
  }, [readOnly])
  const select = async (id: number, extend: boolean) => {
    // Another object picked while a mesh is edited: edit mode ends first, so the properties and
    // what the commands act on stay the same object (one mesh is edited at a time).
    const shown = latest.current
    if (shown.mode === 'edit' && shown.editing !== id) await runNow('mode.set', { mode: 'object' })
    await runNow('select.objects', { objects: [id], extend })
  }
  const menuAllowed = !readOnly && info.mode === 'object'
  const openMenu = (key: string, event: ReactMouseEvent | ReactKeyboardEvent) => {
    // The list has selected an unselected row first: the menu acts on the row's object.
    let at = { x: 0, y: 0 }
    if ('clientX' in event) {
      event.preventDefault()
      at = { x: event.clientX, y: event.clientY }
    } else {
      const row = event.currentTarget.querySelector<HTMLElement>(`[data-testid="scene-outliner-item"][data-id="${key}"]`)?.getBoundingClientRect()
      if (row) at = { x: row.left + 24, y: row.bottom }
    }
    setMenu({ at, id: Number(key) })
  }
  const drop = (target: ListDropTarget, event: ReactDragEvent) => {
    const id = dragging.current ?? Number(event.dataTransfer.getData(OBJECT_MIME))
    dragging.current = null
    const shown = latest.current
    const dragged = shown.objects.find((object) => object.id === id)
    if (!dragged) return
    if (target.key == null) {
      if (dragged.parent != null) void runNow('object.clearParent', { objects: [dragged.id] })
      return
    }
    const at = Number(target.key)
    if (at !== dragged.id && !hierarchy(shown.objects, dragged.id).includes(at) && dragged.parent !== at) void runNow('object.parent', { objects: [dragged.id], parent: at })
  }
  const rows: ListRow[] = outlinerRows(info.objects).map(({ object, depth }) => {
    const Icon = TYPE_ICONS[object.kind] ?? Move3dIcon
    const parent = childrenOf(info.objects, object.id).length > 0
    return {
      key: String(object.id),
      text: object.name,
      label: (
        <>
          <span className="scene-outliner-label" data-scene-record={`object.${object.id}`}>{object.name}</span>
          {object.id === info.camera ? <span className="scene-badge">{t('activeCamera')}</span> : null}
          <PresenceBadges object={object.id} label={(name, editing) => t(editing ? 'peerEditing' : 'peerSelected', { name })} />
        </>
      ),
      lead: <Icon size={14} strokeWidth={1.75} aria-hidden="true" className="scene-outliner-icon" data-type={object.kind} />,
      labelClassName: 'scene-outliner-name',
      className: 'scene-outliner-row',
      depth,
      muted: object.hidden,
      expanded: parent ? !closed.has(object.id) : undefined,
      testId: 'scene-outliner-item',
      toggleTestId: `scene-outliner-toggle-${object.name}`,
      data: { name: object.name, id: object.id, active: info.active === object.id || undefined, hidden: object.hidden || undefined },
      // Hiding is the scene's (it is saved): a read-only document's rows have no eye.
      trailing: readOnly ? undefined : (
        <IconButton
          icon={object.hidden ? EyeOffIcon : EyeIcon}
          label={p(object.hidden ? 'Show Hidden' : 'Hide')}
          disabled={info.mode === 'edit'}
          className="scene-outliner-eye"
          onClick={() => run(object.hidden ? 'object.reveal' : 'object.hide', { objects: [object.id] })}
          data-testid={`scene-outliner-eye-${object.name}`}
        />
      ),
    }
  })
  const chosen = menu ? info.objects.find((object) => object.id === menu.id) : undefined
  const selection = chosen ? (info.selected.includes(chosen.id) ? info.selected : [chosen.id]) : []
  const menuRows: PointerMenuRow[] = chosen
    ? [
        { id: 'rename', label: p('Rename'), shortcut: 'F2', onSelect: () => window.dispatchEvent(new CustomEvent(RENAME_EVENT, { detail: chosen.id })) },
        'separator',
        { id: 'duplicate', label: p('Duplicate'), onSelect: () => void runNow('edit.duplicate', { objects: selection }) },
        { id: 'delete', label: p('Delete'), shortcut: 'X', onSelect: () => void runNow('edit.delete', { objects: selection }) },
        'separator',
        chosen.hidden ? { id: 'show', label: p('Show Hidden'), onSelect: () => void runNow('object.reveal', { objects: [chosen.id] }) } : { id: 'hide', label: p('Hide'), shortcut: 'H', onSelect: () => void runNow('object.hide', { objects: selection }) },
        { id: 'selectHierarchy', label: p('Select Hierarchy'), onSelect: () => void runNow('select.objects', { objects: hierarchy(info.objects, chosen.id) }) },
        ...(chosen.parent != null ? (['separator', { id: 'clearParent', label: p('Clear Parent'), shortcut: 'Alt+P', onSelect: () => void runNow('object.clearParent', { objects: [chosen.id] }) }] as PointerMenuRow[]) : []),
      ]
    : []
  return (
    <PanelSection title={p('Outliner')} testId="scene-outliner-section">
      <TreeView
        label={p('Outliner')}
        className="scene-outliner"
        testId="scene-outliner"
        rows={rows}
        rowHeight={28}
        empty={t('emptyScene')}
        selection="multiple"
        shiftSelect="toggle"
        selected={info.selected.map(String)}
        onSelect={(_keys, { key, how }) => {
          if (key != null && how !== 'all' && how !== 'clear') void select(Number(key), how !== 'replace')
        }}
        onKeyDown={leaveSelectAll}
        onToggle={(key, open) =>
          setClosed((was) => {
            const next = new Set(was)
            if (open) next.delete(Number(key))
            else next.add(Number(key))
            return next
          })
        }
        onActivate={(key) => !readOnly && setRenaming(key)}
        renaming={renaming}
        renameTestId="scene-rename"
        renameLabel={p('Rename')}
        onRename={(key, text) => {
          setRenaming(null)
          const object = latest.current.objects.find((item) => String(item.id) === key)
          const name = text?.trim()
          if (object && name && name !== object.name) run('object.rename', { object: object.id, name })
        }}
        onContextMenu={menuAllowed ? openMenu : undefined}
        draggable={!readOnly && info.mode === 'object'}
        onDragStart={(key, event) => {
          dragging.current = Number(key)
          event.dataTransfer.effectAllowed = 'move'
          event.dataTransfer.setData(OBJECT_MIME, key)
        }}
        onDragEnd={() => {
          dragging.current = null
        }}
        canDrop={(target, event) => dragging.current != null && event.dataTransfer.types.includes(OBJECT_MIME) && target.key !== String(dragging.current)}
        onDrop={drop}
      />
      <ContextMenu at={menu?.at ?? null} onClose={() => setMenu(null)} label={p('Outliner')} testId="scene-outliner-menu">
        <MenuRows rows={menuRows} prefix="scene-outliner-menu" />
      </ContextMenu>
    </PanelSection>
  )
}

// ---------------------------------------------------------------- item (the sidebar's Item tab)

type Matrix3 = [number, number, number, number, number, number, number, number, number]

/** An object's rotation (XYZ Euler, degrees) and scale as a 3 × 3 matrix (row major). */
function linearOf(object: SceneObject): Matrix3 {
  const [x, y, z] = object.rotation.map((degrees) => (degrees * Math.PI) / 180)
  const [cx, sx, cy, sy, cz, sz] = [Math.cos(x), Math.sin(x), Math.cos(y), Math.sin(y), Math.cos(z), Math.sin(z)]
  // Rz · Ry · Rx, then the scale along the object's own axes.
  const r = [cz * cy, cz * sy * sx - sz * cx, cz * sy * cx + sz * sx, sz * cy, sz * sy * sx + cz * cx, sz * sy * cx - cz * sx, -sy, cy * sx, cy * cx]
  const [a, b, c] = object.scale
  return [r[0] * a, r[1] * b, r[2] * c, r[3] * a, r[4] * b, r[5] * c, r[6] * a, r[7] * b, r[8] * c]
}

const multiply = (m: Matrix3, n: Matrix3): Matrix3 => {
  const out = [0, 0, 0, 0, 0, 0, 0, 0, 0] as Matrix3
  for (let row = 0; row < 3; row += 1) for (let column = 0; column < 3; column += 1) out[row * 3 + column] = m[row * 3] * n[column] + m[row * 3 + 1] * n[3 + column] + m[row * 3 + 2] * n[6 + column]
  return out
}

/** `m`⁻¹ · `v`, or null when `m` flattens space (a zero scale). */
function solve(m: Matrix3, v: Vec3): Vec3 | null {
  const [a, b, c, d, e, f, g, h, i] = m
  const det = a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g)
  if (!Number.isFinite(det) || Math.abs(det) < 1e-12) return null
  const inverse = [e * i - f * h, c * h - b * i, b * f - c * e, f * g - d * i, a * i - c * g, c * d - a * f, d * h - e * g, b * g - a * h, a * e - b * d].map((value) => value / det)
  return [inverse[0] * v[0] + inverse[1] * v[1] + inverse[2] * v[2], inverse[3] * v[0] + inverse[4] * v[1] + inverse[5] * v[2], inverse[6] * v[0] + inverse[7] * v[1] + inverse[8] * v[2]]
}

/** The world's linear part of an object's transform, through its parents. */
function worldLinear(object: SceneObject, objects: SceneObject[]): Matrix3 {
  let matrix = linearOf(object)
  let parent = objects.find((other) => other.id === object.parent)
  for (let depth = 0; parent && depth < 64; depth += 1) {
    matrix = multiply(linearOf(parent), matrix)
    const next = parent.parent
    parent = objects.find((other) => other.id === next)
  }
  return matrix
}

/**
 * The Item section (the sidebar's Item tab): the active object's location, rotation, scale and
 * dimensions; in a mesh's edit mode, the selected vertices' median in world space, which moves them
 * when changed (one Move Elements step).
 */
function ItemSection({ object, info }: { object: SceneObject; info: SceneInfo }) {
  const editor = useKitEditor()
  const { phrase: p, t } = editor
  const run = useRun()
  const objects = [object.id]
  const transform = (values: Record<string, unknown>) => void runKeyed(editor, info.transform.autoKey, 'object.transform', { objects, ...values }, objects, Object.keys(values))
  const keyed = (property: string) => () => run('animation.insertKey', { objects, properties: [property] })
  if (info.mode === 'edit') {
    const median = info.transform.median
    return (
      <PanelSection title={p('Item')} testId="scene-item">
        {median && info.vertices.length ? (
          <VectorRow
            label={t('median')}
            value={median}
            unit="m"
            step={0.1}
            precision={3}
            onCommit={(next) => {
              const edited = info.objects.find((item) => item.id === info.editing) ?? object
              const offset = solve(worldLinear(edited, info.objects), [next[0] - median[0], next[1] - median[1], next[2] - median[2]])
              if (offset) run('mesh.translate', { offset })
            }}
            testId="scene-item-median"
          />
        ) : (
          <p className="kui-muted scene-empty">{t('nothingSelected')}</p>
        )}
      </PanelSection>
    )
  }
  const dimensions = object.dimensions
  // In object mode the Object section below has the same transform; Item starts closed there.
  return (
    <PanelSection title={p('Item')} defaultOpen={false} testId="scene-item">
      <VectorRow label={t('location')} value={object.location} unit="m" step={0.1} precision={3} onCommit={(location) => transform({ location })} testId="scene-item-location" defaults={CLEARED.location} onInsertKey={keyed('location')} />
      <VectorRow label={t('rotation')} value={object.rotation} unit="°" step={1} precision={2} onCommit={(rotation) => transform({ rotation })} testId="scene-item-rotation" defaults={CLEARED.rotation} onInsertKey={keyed('rotation')} />
      <VectorRow label={t('scale')} value={object.scale} step={0.1} precision={3} onCommit={(scale) => transform({ scale })} testId="scene-item-scale" defaults={CLEARED.scale} onInsertKey={keyed('scale')} />
      {dimensions ? (
        <VectorRow
          label={t('dimensions')}
          value={dimensions}
          unit="m"
          step={0.1}
          precision={3}
          onCommit={(next) => {
            // A size along an axis the object has none along (a plane's depth) stays as it is.
            const scale = object.scale.map((value, index) => (Math.abs(dimensions[index]) > 1e-9 ? (value * next[index]) / dimensions[index] : value)) as Vec3
            transform({ scale })
          }}
          testId="scene-item-dimensions"
        />
      ) : null}
    </PanelSection>
  )
}

// ---------------------------------------------------------------- properties

function ObjectSection({ object, info }: { object: SceneObject; info: SceneInfo }) {
  const { phrase: p, t } = useKitEditor()
  const readOnly = useReadOnly()
  const run = useRun()
  const objects = [object.id]
  const preview = usePreview('object.previewTransform')
  const editor = useKitEditor()
  const transform = (values: Record<string, unknown>) => {
    preview.settle()
    void runKeyed(editor, info.transform.autoKey, 'object.transform', { objects, ...values }, objects, Object.keys(values))
  }
  const keyed = (property: string) => () => run('animation.insertKey', { objects, properties: [property] })
  const previewing = (key: 'location' | 'rotation' | 'scale') => (vector: Vec3 | null) => preview.show(vector ? { objects, [key]: vector } : null)
  return (
    <PanelSection title={p('Object')} testId="scene-object">
      <Row label={t('name')}>
        <TextInput
          key={object.name}
          className="scene-name"
          defaultValue={object.name}
          disabled={readOnly}
          onKeyDown={(event) => {
            if (event.key === 'Enter') event.currentTarget.blur()
          }}
          onBlur={(event) => {
            const name = event.currentTarget.value.trim()
            if (name && name !== object.name) run('object.rename', { object: object.id, name })
          }}
          data-testid="scene-name"
        />
      </Row>
      <VectorRow label={t('location')} value={object.location} unit="m" step={0.1} precision={3} onCommit={(location) => transform({ location })} onPreview={previewing('location')} testId="scene-location" animated={keyState(object, 'location')} defaults={CLEARED.location} onInsertKey={readOnly ? undefined : keyed('location')} />
      <VectorRow label={t('rotation')} value={object.rotation} unit="°" step={1} precision={2} onCommit={(rotation) => transform({ rotation })} onPreview={previewing('rotation')} testId="scene-rotation" animated={keyState(object, 'rotation')} defaults={CLEARED.rotation} onInsertKey={readOnly ? undefined : keyed('rotation')} />
      <VectorRow label={t('scale')} value={object.scale} step={0.1} precision={3} onCommit={(scale) => transform({ scale })} onPreview={previewing('scale')} testId="scene-scale" animated={keyState(object, 'scale')} defaults={CLEARED.scale} onInsertKey={readOnly ? undefined : keyed('scale')} />
      {object.dimensions ? (
        <Row label={t('dimensions')}>
          <span className="scene-readout tabular-nums">{object.dimensions.map((value) => `${round(value, 3)} m`).join(' × ')}</span>
        </Row>
      ) : null}
      {object.mesh ? (
        <>
          <Row label={t('geometry')}>
            <span className="scene-readout tabular-nums" data-testid="scene-mesh-stats">
              {t('meshStats', { vertices: object.mesh.vertices, edges: object.mesh.edges, faces: object.mesh.faces })}
            </span>
          </Row>
          <Row label={t('shading')}>
            <Segmented
              label={t('shading')}
              value={object.mesh.smoothAngle != null ? 'auto' : object.mesh.smooth ? 'smooth' : 'flat'}
              disabled={readOnly || info.mode === 'edit'}
              segments={[
                { value: 'flat', label: p('Flat') },
                { value: 'smooth', label: p('Smooth') },
                { value: 'auto', label: p('Auto') },
              ]}
              onChange={(value) =>
                run(value === 'auto' ? 'object.shadeSmoothByAngle' : value === 'smooth' ? 'object.shadeSmooth' : 'object.shadeFlat', { objects })
              }
            />
          </Row>
          <Checkbox label={t('castsShadow')} checked={object.castsShadow} disabled={readOnly} onChange={(castsShadow) => run('object.shadow', { objects, castsShadow })} testId="scene-casts-shadow" />
        </>
      ) : null}
    </PanelSection>
  )
}

const MODIFIER_TYPES = [
  ['mirror', 'Mirror'],
  ['array', 'Array'],
  ['subdivision', 'Subdivision'],
  ['solidify', 'Solidify'],
  ['triangulate', 'Triangulate'],
  ['weld', 'Weld'],
  ['inertia', 'Shape Inertia'],
  ['smooth', 'Smooth'],
  ['relax', 'Surface Relax'],
  ['bevel', 'Bevel'],
  ['boolean', 'Boolean'],
  ['screw', 'Screw'],
  ['displace', 'Displace'],
  ['decimate', 'Decimate'],
  ['wireframe', 'Wireframe'],
  ['simpleDeform', 'SimpleDeform'],
  ['cast', 'Cast'],
  ['multires', 'Multires'],
  ['shrinkwrap', 'Shrinkwrap'],
  ['lattice', 'Lattice'],
  ['geometryNodes', 'Geometry Nodes'],
] as const

function ModifierCard({ object, info, modifier, index, count }: { object: SceneObject; info: SceneInfo; modifier: Modifier; index: number; count: number }) {
  const { phrase: p, t } = useKitEditor()
  const readOnly = useReadOnly()
  const run = useRun()
  const target = { object: object.id, index }
  const needsPlayback = object.modifiers.slice(0, index + 1).some((step, slot) => {
    if (slot !== index && !step.enabled) return false
    if (step.kind === 'inertia') return true
    const usesRestMesh = step.kind === 'relax' || (step.kind === 'smooth' && step.preserveVolume === true)
    return usesRestMesh && object.shapeKeys.length > 0
  })
  const set = (values: Record<string, unknown>) => run('modifier.set', { ...target, ...values })
  const num = (key: string, label: string, options: { min?: number; max?: number; step?: number; unit?: string } = {}) => (
    <Row label={label}>
      <NumberInput label={label} value={Number(modifier[key] ?? 0)} min={options.min} max={options.max} step={options.step} unit={options.unit} onCommit={(value) => set({ [key]: value })} testId={`scene-modifier-${index}-${key}`} />
    </Row>
  )
  let fields: ReactNode = null
  switch (modifier.kind) {
    case 'mirror': {
      const axes = flagList(modifier.axes, [true, false, false])
      fields = (
        <>
          <Row label={t('axes')}>
            <div className="scene-checks">
              {(['X', 'Y', 'Z'] as const).map((axis, slot) => (
                <Checkbox key={axis} label={axis} checked={axes[slot]} disabled={readOnly} onChange={(on) => set({ axes: axisFlags(axes.map((value, other) => (other === slot ? on : value))) })} />
              ))}
            </div>
          </Row>
          <Row label={t('merge')}>
            <Checkbox label={t('mergeSeam')} checked={modifier.merge !== false} disabled={readOnly} onChange={(merge) => set({ merge })} />
          </Row>
        </>
      )
      break
    }
    case 'array': {
      const offset = (modifier.relativeOffset as Vec3 | undefined) ?? [1, 0, 0]
      fields = (
        <>
          {num('count', t('count'), { min: 1, max: 1000, step: 1 })}
          <VectorRow label={t('relativeOffset')} value={offset} step={0.1} onCommit={(relativeOffset) => set({ relativeOffset })} testId={`scene-modifier-${index}-offset`} />
        </>
      )
      break
    }
    case 'subdivision':
      fields = num('levels', t('levels'), { min: 0, max: 6, step: 1 })
      break
    case 'solidify':
      fields = (
        <>
          {num('thickness', t('thickness'), { min: -100, max: 100, step: 0.01, unit: 'm' })}
          {num('offset', t('offset'), { min: -1, max: 1, step: 0.1 })}
        </>
      )
      break
    case 'weld':
      fields = num('distance', t('distance'), { min: 0, max: 10, step: 0.001, unit: 'm' })
      break
    case 'inertia':
      fields = (
        <>
          {num('factor', t('factor'), { min: 0, max: 1, step: 0.05 })}
          {num('frequency', t('inertiaFrequency'), { min: 0.1, max: 120, step: 0.1, unit: 'Hz' })}
          {num('damping', t('inertiaDamping'), { min: 0.2, max: 1, step: 0.05 })}
          <ModifierGroup object={object} modifier={modifier} index={index} />
          <p className="kui-muted scene-empty">{t('inertiaHint')}</p>
        </>
      )
      break
    case 'relax':
      fields = (
        <>
          {num('factor', t('factor'), { min: 0, max: 1, step: 0.05 })}
          {num('iterations', t('iterations'), { min: 0, max: 100, step: 1 })}
          <ModifierGroup object={object} modifier={modifier} index={index} />
          <p className="kui-muted scene-empty">{t('surfaceRelaxHint')}</p>
        </>
      )
      break
    case 'smooth': {
      const corrective = modifier.preserveVolume === true
      fields = (
        <>
          <Row label={t('smoothCorrection')}>
            <Checkbox
              label={t('restoreRestDetail')}
              checked={corrective}
              disabled={readOnly}
              testId={`scene-modifier-${index}-preserveVolume`}
              onChange={(preserveVolume) => {
                const factor = Number(modifier.factor ?? 0.5)
                set(preserveVolume && (factor < 0 || factor > 1) ? { preserveVolume, factor: 0.5 } : { preserveVolume })
              }}
            />
          </Row>
          {num('factor', t('factor'), { min: corrective ? 0 : -10, max: corrective ? 1 : 10, step: 0.1 })}
          {num('iterations', t('iterations'), { min: 0, max: 100, step: 1 })}
          <ModifierGroup object={object} modifier={modifier} index={index} />
        </>
      )
      break
    }
    case 'bevel':
      fields = (
        <>
          {num('width', t('width'), { min: 0, max: 100, step: 0.01, unit: 'm' })}
          {num('segments', t('segments'), { min: 1, max: 64, step: 1 })}
          {num('angleLimit', t('angleLimit'), { min: 0, max: 180, step: 1, unit: '°' })}
        </>
      )
      break
    case 'boolean': {
      const others = info.objects.filter((other) => other.kind === 'mesh' && other.id !== object.id)
      fields = (
        <>
          <Row label={t('operation')}>
            <Choice
              label={t('operation')}
              quiet
              value={String(modifier.operation ?? 'difference')}
              choices={[['difference', t('difference')], ['union', t('union')], ['intersect', t('intersect')]]}
              disabled={readOnly}
              testId={`scene-modifier-${index}-operation`}
              onChange={(operation) => set({ operation })}
            />
          </Row>
          <Row label={t('operand')}>
            <Choice
              label={t('operand')}
              quiet
              value={modifier.operand != null ? String(modifier.operand) : 'none'}
              choices={[['none', t('noOperand')], ...others.map((other) => [String(other.id), other.name] as const)]}
              disabled={readOnly}
              testId={`scene-modifier-${index}-operand`}
              onChange={(value) => value !== 'none' && set({ operand: Number(value) })}
            />
          </Row>
        </>
      )
      break
    }
    case 'screw':
      fields = (
        <>
          {num('steps', t('steps'), { min: 1, max: 1000, step: 1 })}
          {num('angle', t('angle'), { min: -3600, max: 3600, step: 1, unit: '°' })}
          {num('screwOffset', t('screwOffset'), { min: -100, max: 100, step: 0.1, unit: 'm' })}
          <Row label={t('axis')}>
            <Choice
              label={t('axis')}
              quiet
              value={String(modifier.axis ?? 'z')}
              choices={[['x', 'X'], ['y', 'Y'], ['z', 'Z']]}
              disabled={readOnly}
              onChange={(axis) => set({ axis })}
            />
          </Row>
        </>
      )
      break
    case 'displace':
      fields = (
        <>
          {num('strength', t('strength'), { min: -100, max: 100, step: 0.1, unit: 'm' })}
          {num('midLevel', t('midLevel'), { min: -10, max: 10, step: 0.05 })}
          {num('noiseScale', t('noiseScale'), { min: 0, max: 100, step: 0.1, unit: 'm' })}
          <Row label={t('direction')}>
            <Choice
              label={t('direction')}
              quiet
              value={String(modifier.direction ?? 'normal')}
              choices={[['normal', t('normalDirection')], ['x', 'X'], ['y', 'Y'], ['z', 'Z']]}
              disabled={readOnly}
              onChange={(direction) => set({ direction })}
            />
          </Row>
          <DisplaceImageFields object={object} info={info} modifier={modifier} index={index} />
        </>
      )
      break
    case 'wireframe':
      fields = (
        <>
          {num('thickness', t('thickness'), { min: 0, max: 100, step: 0.01, unit: 'm' })}
          {num('offset', t('offset'), { min: -1, max: 1, step: 0.1 })}
        </>
      )
      break
    case 'simpleDeform': {
      const twisting = modifier.mode === 'twist' || modifier.mode === 'bend' || modifier.mode == null
      fields = (
        <>
          <Row label={t('deformMode')}>
            <Choice
              label={t('deformMode')}
              quiet
              value={String(modifier.mode ?? 'twist')}
              choices={[['twist', t('twist')], ['bend', t('bend')], ['taper', t('taper')], ['stretch', t('stretch')]]}
              disabled={readOnly}
              testId={`scene-modifier-${index}-mode`}
              onChange={(mode) => set({ mode })}
            />
          </Row>
          {twisting ? num('angle', t('angle'), { min: -3600, max: 3600, step: 1, unit: '°' }) : num('factor', t('factor'), { min: -100, max: 100, step: 0.05 })}
          <Row label={t('axis')}>
            <Choice label={t('axis')} quiet value={String(modifier.axis ?? 'x')} choices={[['x', 'X'], ['y', 'Y'], ['z', 'Z']]} disabled={readOnly} onChange={(axis) => set({ axis })} />
          </Row>
        </>
      )
      break
    }
    case 'cast':
      fields = num('factor', t('factor'), { min: -10, max: 10, step: 0.1 })
      break
    case 'multires':
      fields = <MultiresFields object={object} info={info} modifier={modifier} index={index} />
      break
    case 'geometryNodes':
      fields = <GeometryNodesFields object={object} info={info} modifier={modifier} index={index} />
      break
    default:
      fields = moreModifierFields({ object, info, modifier, index })
      break
  }
  return (
    <div className="scene-modifier" data-enabled={modifier.enabled} data-testid={`scene-modifier-${index}`}>
      <div className="scene-modifier-header">
        <Checkbox label={<span className="scene-modifier-name">{modifier.name}</span>} checked={modifier.enabled} disabled={readOnly} onChange={(enabled) => set({ enabled })} />
        <span className="scene-modifier-actions">
          <IconButton size="2xs" icon={ArrowUpIcon} label={p('Move Up')} disabled={readOnly || index === 0} onClick={() => run('modifier.move', { ...target, to: index - 1 })} />
          <IconButton size="2xs" icon={ArrowDownIcon} label={p('Move Down')} disabled={readOnly || index === count - 1} onClick={() => run('modifier.move', { ...target, to: index + 1 })} />
          <IconButton size="2xs" icon={CheckIcon} label={p('Apply')} disabled={readOnly || needsPlayback} onClick={() => run('modifier.apply', target)} data-testid={`scene-modifier-${index}-apply`} />
          <IconButton size="2xs" icon={TrashIcon} label={p('Remove')} disabled={readOnly} onClick={() => run('modifier.remove', target)} data-testid={`scene-modifier-${index}-remove`} />
        </span>
      </div>
      {fields ? <div className="scene-modifier-body">{fields}</div> : null}
    </div>
  )
}

function ModifiersSection({ object, info }: { object: SceneObject; info: SceneInfo }) {
  const { phrase: p, t } = useKitEditor()
  const readOnly = useReadOnly()
  const run = useRun()
  return (
    <PanelSection
      title={p('Modifiers')}
      testId="scene-modifiers"
      actions={
        <MenuButton
          align="end"
          trigger={({ open, toggle }) => <IconButton icon={PlusIcon} label={p('Add Modifier')} aria-expanded={open} disabled={readOnly || info.mode === 'edit'} onClick={toggle} data-testid="scene-add-modifier" />}
        >
          {MODIFIER_TYPES.map(([type, label]) => {
            const title = type === 'inertia' ? t('shapeInertia') : type === 'relax' ? t('surfaceRelax') : p(label)
            return <MenuItem key={type} label={title} onSelect={() => run('modifier.add', { object: object.id, kind: type })} testId={`scene-add-modifier-${type}`} />
          })}
        </MenuButton>
      }
    >
      {object.modifiers.length ? (
        <div className="scene-modifiers">
          {object.modifiers.map((modifier, index) => (
            <ModifierCard key={`${index}-${modifier.name}`} object={object} info={info} modifier={modifier} index={index} count={object.modifiers.length} />
          ))}
        </div>
      ) : (
        <p className="kui-muted scene-empty">{t('noModifiers')}</p>
      )}
    </PanelSection>
  )
}

function MaterialSection({ object, info }: { object: SceneObject; info: SceneInfo }) {
  const editor = useKitEditor()
  const { phrase: p, t } = editor
  const readOnly = useReadOnly()
  const run = useRun()
  const material = info.materials.find((item) => item.id === object.material) ?? null
  const users = material?.users ?? 0
  const described = useDescribedDefaults()
  // The count and the empty swatch stay on screen until the editor receives the batch.
  // A second click in that interval would leave a second, unused material.
  const [creating, setCreating] = useState(false)
  const createForObject = (base: string, settings: Record<string, unknown> = {}) => {
    const name = uniqueName(base, info.materials.map((item) => item.name))
    setCreating(true)
    void runAsOne(editor, p('Material'), [
      { command: 'material.new', params: { ...settings, name, assign: false } },
      { command: 'material.assign', params: { material: name, objects: [object.id] } },
    ]).finally(() => setCreating(false))
  }
  const singleUser = () => {
    if (!material) return
    // material.new accepts the inspected settings, including the scene's image IDs.
    // The new material gets its own identity and user count.
    const { id: _id, users: _users, name, ...settings } = material
    createForObject(name, settings)
  }
  const choices: Array<readonly [string, string]> = [['none', t('noMaterial')], ...info.materials.map((item) => [String(item.id), item.name] as const), ['new', t('newMaterial')]]
  return (
    <PanelSection title={p('Material')} testId="scene-material">
      <Row label={t('material')}>
        <Choice
          label={t('material')}
          quiet
          value={material ? String(material.id) : 'none'}
          choices={choices}
          disabled={readOnly}
          testId="scene-material-choice"
          onChange={(value) => {
            // A new material goes to the selection, which holds the active object.
            if (value === 'new') run('material.new', {})
            else if (value === 'none') run('material.clear', { objects: [object.id] })
            else run('material.assign', { material: Number(value), objects: [object.id] })
          }}
        />
        {material && users > 1 ? (
          <Button
            className="scene-material-users"
            disabled={readOnly || creating}
            title={t('materialUsers', { count: users })}
            aria-label={t('materialUsers', { count: users })}
            onClick={singleUser}
            data-testid="scene-material-users"
          >
            {users}
          </Button>
        ) : null}
      </Row>
      {!material ? (
        <Row label={t('baseColor')}>
          <SwatchButton className="scene-swatch" color={null} label={<code>{t('newMaterial')}</code>} disabled={readOnly || creating} aria-label={t('materialAddColor')} title={t('materialAddColor')} onClick={() => createForObject('Material')} data-testid="scene-material-add-color" />
        </Row>
      ) : null}
      {material ? (
        <>
          <ColorRow label={t('baseColor')} value={material.baseColor} onCommit={(baseColor) => run('material.set', { material: material.id, baseColor })} testId="scene-base-color" />
          <div className="scene-track" data-scene-record={`material.${material.id}`}>
            <NumberInput label={t('metallic')} value={material.metallic} min={0} max={1} step={0.01} track onCommit={(metallic) => run('material.set', { material: material.id, metallic })} testId="scene-metallic" />
            <NumberInput label={t('roughness')} value={material.roughness} min={0} max={1} step={0.01} track onCommit={(roughness) => run('material.set', { material: material.id, roughness })} testId="scene-roughness" />
          </div>
          <Row label={t('baseColorImage')}>
            <TextureSlot material={material} info={info} slot="baseColor" label={t('baseColorImage')} />
          </Row>
          <Row label={t('metallicRoughnessImage')}>
            <TextureSlot material={material} info={info} slot="metallicRoughness" label={t('metallicRoughnessImage')} />
          </Row>
          <Row label={t('specularImage')}>
            <TextureSlot material={material} info={info} slot="specular" label={t('specularImage')} />
          </Row>
          <Row label={t('normalImage')}>
            <TextureSlot material={material} info={info} slot="normal" label={t('normalImage')} />
          </Row>
          <ColorRow label={t('emittedColor')} value={material.emission ?? [0, 0, 0]} onCommit={(emission) => run('material.set', { material: material.id, emission })} testId="scene-emission-color" />
          <NumberInput label={t('emittedStrength')} value={material.emissionStrength ?? 0} min={0} step={0.1} onCommit={(emissionStrength) => run('material.set', { material: material.id, emissionStrength })} testId="scene-emission-strength" />
          <Row label={t('emissionImage')}>
            <TextureSlot material={material} info={info} slot="emission" label={t('emissionImage')} />
          </Row>
          {info.render.landscape ? (
            <Row label={t('procedural')}>
              <Choice
                label={t('procedural')}
                quiet
                value={material.procedural ?? 'none'}
                disabled={readOnly}
                choices={[
                  ['none', t('surface_none')],
                  ['rock', t('surface_rock')],
                  ['masonry', t('surface_masonry')],
                  ['tiles', t('surface_tiles')],
                  ['cloth', t('surface_cloth')],
                  ['grass', t('surface_grass')],
                  ['foliage', t('surface_foliage')],
                  ['flowers', t('surface_flowers')],
                  ['mountain', t('surface_mountain')],
                  ['waterfall', t('surface_waterfall')],
                  ['river', t('surface_river')],
                  ['lake', t('surface_lake')],
                  ['boulder', t('surface_boulder')],
                  ['arch', t('surface_arch')],
                  ['cloud', t('surface_cloud')],
                ]}
                testId="scene-procedural"
                onChange={(procedural) => run('material.set', { material: material.id, procedural })}
              />
            </Row>
          ) : null}
          <Row label={t('shaderNodes')}>
            <Choice
              label={t('shaderNodes')}
              quiet
              value={material.shader != null ? String(material.shader) : 'none'}
              disabled={readOnly}
              choices={[['none', t('noneChoice')], ...info.nodeGroups.filter((group) => group.tree === 'shader').map((group) => [String(group.id), group.name] as const), ['new', t('newShader')]]}
              testId="scene-material-shader"
              onChange={(value) =>
                value === 'new' ? run('node.newGroup', { tree: 'shader', material: material.id }) : run('material.set', { material: material.id, shader: value === 'none' ? null : Number(value) })
              }
            />
          </Row>
          <div className="scene-track">
            <NumberInput label={t('transmission')} value={material.transmission ?? 0} min={0} max={1} step={0.01} track onCommit={(transmission) => run('material.set', { material: material.id, transmission })} testId="scene-transmission" />
            <NumberInput label={t('ior')} value={material.ior ?? 1.5} min={1} max={10} step={0.01} defaultValue={described('material.set', 'ior')} onCommit={(ior) => run('material.set', { material: material.id, ior })} testId="scene-ior" />
          </div>
          <Row label={t('alpha')}>
            <Choice
              label={t('alphaMode')}
              quiet
              value={material.alphaMode ?? 'opaque'}
              disabled={readOnly}
              choices={[
                ['opaque', t('alphaOpaque')],
                ['clip', t('alphaClip')],
                ['blend', t('alphaBlend')],
              ]}
              testId="scene-alpha-mode"
              onChange={(alphaMode) => run('material.set', { material: material.id, alphaMode })}
            />
          </Row>
          {(material.alphaMode ?? 'opaque') !== 'opaque' ? (
            <div className="scene-track">
              <NumberInput
                label={t('alpha')}
                value={material.baseColor[3]}
                min={0}
                max={1}
                step={0.01}
                track
                onCommit={(alpha) => run('material.set', { material: material.id, baseColor: [material.baseColor[0], material.baseColor[1], material.baseColor[2], alpha] })}
                testId="scene-alpha"
              />
              {material.alphaMode === 'clip' ? (
                <NumberInput label={t('alphaCutoff')} value={material.alphaCutoff ?? 0.5} min={0} max={1} step={0.01} defaultValue={described('material.set', 'alphaCutoff')} onCommit={(alphaCutoff) => run('material.set', { material: material.id, alphaCutoff })} testId="scene-alpha-cutoff" />
              ) : null}
            </div>
          ) : null}
        </>
      ) : null}
    </PanelSection>
  )
}

function LightSection({ object }: { object: SceneObject }) {
  const { phrase: p, t } = useKitEditor()
  const readOnly = useReadOnly()
  const run = useRun()
  const light = object.light
  if (!light) return null
  const target = { object: object.id }
  return (
    <PanelSection title={p('Light')} testId="scene-light">
      <Row label={t('kind')}>
        <Choice
          label={t('kind')}
          quiet
          value={light.lightKind}
          disabled={readOnly}
          choices={[
            ['point', p('Point')],
            ['sun', p('Sun')],
            ['spot', p('Spot')],
            ['area', p('Area')],
          ]}
          onChange={(lightKind) => run('light.set', { ...target, lightKind })}
        />
      </Row>
      <ColorRow label={t('color')} value={light.color} onCommit={(color) => run('light.set', { ...target, color })} testId="scene-light-color" />
      <Row label={t(light.lightKind === 'sun' ? 'strength' : 'power')}>
        <NumberInput label={t('power')} value={light.power} min={0} max={1e6} step={light.lightKind === 'sun' ? 0.1 : 10} unit={light.lightKind === 'sun' ? 'W/m²' : 'W'} onCommit={(power) => run('light.set', { ...target, power })} onInsertKey={readOnly ? undefined : () => run('animation.insertKey', { objects: [object.id], properties: ['power'] })} testId="scene-light-power" />
      </Row>
      {light.lightKind === 'spot' ? (
        <Row label={t('spotSize')}>
          <NumberInput label={t('spotSize')} value={light.spotSize} min={1} max={180} step={1} unit="°" onCommit={(spotSize) => run('light.set', { ...target, spotSize })} />
        </Row>
      ) : null}
      {light.lightKind === 'spot' ? (
        <Row label={t('spotBlend')}>
          <NumberInput label={t('spotBlend')} value={light.spotBlend ?? 0.15} min={0} max={1} step={0.01} track onCommit={(spotBlend) => run('light.set', { ...target, spotBlend })} testId="scene-light-spot-blend" />
        </Row>
      ) : null}
      {light.lightKind === 'sun' ? (
        <Row label={t('sunAngle')}>
          <NumberInput label={t('sunAngle')} value={light.angle ?? 0} min={0} max={180} step={0.1} unit="°" onCommit={(angle) => run('light.set', { ...target, angle })} testId="scene-light-angle" />
        </Row>
      ) : null}
      {light.lightKind !== 'sun' ? (
        <Row label={t(light.lightKind === 'area' ? 'width' : 'lightRadius')}>
          <NumberInput label={t(light.lightKind === 'area' ? 'width' : 'lightRadius')} value={light.radius} min={0} max={1000} step={0.05} unit="m" onCommit={(radius) => run('light.set', { ...target, radius })} testId="scene-light-radius" />
        </Row>
      ) : null}
      {light.lightKind === 'area' ? (
        <>
          <Row label={t('height')}>
            <NumberInput label={t('height')} value={light.height ?? light.radius} min={0} max={1000} step={0.05} unit="m" onCommit={(height) => run('light.set', { ...target, height })} testId="scene-light-height" />
          </Row>
          <Checkbox label={t('lightRound')} checked={light.round === true} disabled={readOnly} onChange={(round) => run('light.set', { ...target, round })} testId="scene-light-round" />
        </>
      ) : null}
      {light.lightKind === 'point' || light.lightKind === 'spot' ? (
        <Checkbox label={t('softFalloff')} checked={light.softFalloff === true} disabled={readOnly} onChange={(softFalloff) => run('light.set', { ...target, softFalloff })} testId="scene-light-soft-falloff" />
      ) : null}
    </PanelSection>
  )
}

function CameraSection({ object, info }: { object: SceneObject; info: SceneInfo }) {
  const { phrase: p, t } = useKitEditor()
  const readOnly = useReadOnly()
  const run = useRun()
  const described = useDescribedDefaults()
  const camera = object.camera
  if (!camera) return null
  const target = { object: object.id }
  return (
    <PanelSection title={p('Camera')} testId="scene-camera">
      <Row label={t('projection')}>
        <Segmented
          label={t('projection')}
          value={camera.orthographic ? 'ortho' : 'persp'}
          disabled={readOnly}
          segments={[
            { value: 'persp', label: p('Perspective') },
            { value: 'ortho', label: p('Orthographic') },
          ]}
          onChange={(value) => run('camera.set', { ...target, orthographic: value === 'ortho' })}
        />
      </Row>
      {camera.orthographic ? (
        <Row label={t('orthoScale')}>
          <NumberInput label={t('orthoScale')} value={camera.orthoScale} testId="scene-camera-ortho-scale" min={0.001} max={1e5} step={0.1} unit="m" onCommit={(orthoScale) => run('camera.set', { ...target, orthoScale })} />
        </Row>
      ) : (
        <Row label={t('lens')}>
          <NumberInput label={t('lens')} value={millimetres(camera.lens)} min={1} max={5000} step={1} unit="mm" onCommit={(lens) => run('camera.set', { ...target, lens: metres(lens) })} onInsertKey={readOnly ? undefined : () => run('animation.insertKey', { objects: [object.id], properties: ['lens'] })} testId="scene-camera-lens" />
        </Row>
      )}
      <Row label={t('sensorFit')}>
        <Choice label={t('sensorFit')} quiet value={camera.sensorFit} disabled={readOnly}
          choices={[["auto", t('sensorFitAuto')], ["horizontal", t('sensorFitHorizontal')], ["vertical", t('sensorFitVertical')]]}
          testId="scene-camera-sensor-fit" onChange={(sensorFit) => run('camera.set', { ...target, sensorFit })} />
      </Row>
      {!camera.orthographic ? (
        <Row label={camera.sensorFit === 'vertical' ? t('sensorHeight') : t('sensorWidth')}>
          {camera.sensorFit === 'vertical' ? (
            <NumberInput label={t('sensorHeight')} value={millimetres(camera.sensorHeight)} min={1} max={200} step={1} unit="mm" testId="scene-camera-sensor-height"
              onCommit={(sensorHeight) => run('camera.set', { ...target, sensorHeight: metres(sensorHeight) })} />
          ) : (
            <NumberInput label={t('sensorWidth')} value={millimetres(camera.sensor)} min={1} max={200} step={1} unit="mm" testId="scene-camera-sensor-width"
              onCommit={(sensor) => run('camera.set', { ...target, sensor: metres(sensor) })} />
          )}
        </Row>
      ) : null}
      <p className="kui-muted">{t('sensorFitHint')}</p>
      <Row label={t('clip')}>
        <div className="scene-vector scene-vector-2">
          <NumberInput label={t('clipStart')} value={camera.clipStart} min={0.0001} max={1e5} step={0.01} unit="m" onCommit={(clipStart) => run('camera.set', { ...target, clipStart })} />
          <NumberInput label={t('clipEnd')} value={camera.clipEnd} min={0.001} max={1e6} step={1} unit="m" onCommit={(clipEnd) => run('camera.set', { ...target, clipEnd })} />
        </div>
      </Row>
      {!camera.orthographic ? (
        <>
          <Row label={t('depthOfField')}>
            <Checkbox label={t('depthOfFieldOn')} checked={camera.dof?.enabled === true} disabled={readOnly} onChange={(enabled) => run('camera.set', { ...target, dof: { enabled } })} testId="scene-dof" />
          </Row>
          {camera.dof?.enabled ? (
            <>
              <Row label={t('focusObject')}>
                <Choice
                  label={t('focusObject')}
                  quiet
                  value={camera.dof.focusObject != null ? String(camera.dof.focusObject) : 'none'}
                  disabled={readOnly}
                  choices={[['none', t('focusDistanceOnly')], ...info.objects.filter((other) => other.id !== object.id).map((other) => [String(other.id), other.name] as const)]}
                  testId="scene-focus-object"
                  onChange={(value) => run('camera.set', { ...target, dof: { focusObject: value === 'none' ? null : Number(value) } })}
                />
              </Row>
              <div className="scene-track">
                <NumberInput label={t('fStop')} defaultValue={described('camera.set', 'dof.fStop')} value={camera.dof.fStop} min={0.01} max={1000} step={0.1} onCommit={(fStop) => run('camera.set', { ...target, dof: { fStop } })} testId="scene-fstop" />
                {camera.dof.focusObject == null ? (
                  <NumberInput label={t('focusDistance')} defaultValue={described('camera.set', 'dof.focusDistance')} value={camera.dof.focusDistance} min={0.001} max={1e6} step={0.1} unit="m" onCommit={(focusDistance) => run('camera.set', { ...target, dof: { focusDistance } })} testId="scene-focus-distance" />
                ) : null}
              </div>
              <div className="scene-track">
                <NumberInput
                  label={t('bokehBlades')}
                  value={camera.dof.blades}
                  min={0}
                  max={64}
                  step={1}
                  onCommit={(value) => {
                    // 0 is a round opening; a polygon has at least three blades.
                    const blades = Math.round(value)
                    run('camera.set', { ...target, dof: { blades: blades < 3 ? (blades > (camera.dof?.blades ?? 0) ? 3 : 0) : blades } })
                  }}
                  testId="scene-bokeh-blades"
                />
                <NumberInput label={t('bladeRotation')} defaultValue={described('camera.set', 'dof.rotation')} value={camera.dof.rotation} min={-360} max={360} step={1} unit="°" onCommit={(rotation) => run('camera.set', { ...target, dof: { rotation } })} testId="scene-bokeh-rotation" />
                <NumberInput label={t('bokehRatio')} defaultValue={described('camera.set', 'dof.ratio')} value={camera.dof.ratio} min={0.01} max={100} step={0.05} onCommit={(ratio) => run('camera.set', { ...target, dof: { ratio } })} testId="scene-bokeh-ratio" />
              </div>
            </>
          ) : null}
        </>
      ) : null}
      {info.camera !== object.id ? (
        <Row label="">
          <Button disabled={readOnly} onClick={() => run('object.setCamera', target)} data-testid="scene-set-camera">
            {p('Set Active Camera')}
          </Button>
        </Row>
      ) : null}
    </PanelSection>
  )
}

function SceneSection({ info }: { info: SceneInfo }) {
  const { phrase: p, t } = useKitEditor()
  const readOnly = useReadOnly()
  const run = useRun()
  const described = useDescribedDefaults()
  const cameras = info.objects.filter((object) => object.kind === 'camera')
  const shaderGroups = info.nodeGroups.filter((group) => group.tree === 'shader')
  return (
    <PanelSection title={p('Scene')} defaultOpen={false} testId="scene-settings">
      <Row label={t('renderSize')}>
        <div className="scene-vector scene-vector-2">
          <NumberInput label="W" value={info.render.width} min={1} max={8192} step={1} unit="px" onCommit={(width) => run('render.set', { width: Math.round(width) })} testId="scene-render-width" />
          <NumberInput label="H" value={info.render.height} min={1} max={8192} step={1} unit="px" onCommit={(height) => run('render.set', { height: Math.round(height) })} testId="scene-render-height" />
        </div>
      </Row>
      <CompositingRows info={info} />
      <Row label={t('ambientOcclusion')}>
        <Checkbox label={t('ambientOcclusionOn')} checked={info.render.ao} disabled={readOnly} onChange={(ao) => run('render.set', { ao })} testId="scene-ao" />
      </Row>
      {info.render.ao ? (
        <div className="scene-track">
          <Checkbox
            label={t('aoAuto')}
            checked={info.render.aoDistance == null}
            disabled={readOnly}
            onChange={(auto) => run('render.set', { aoDistance: auto ? null : 0.2 })}
            testId="scene-ao-auto"
          />
          {info.render.aoDistance != null ? (
            <NumberInput label={t('aoDistance')} value={info.render.aoDistance} min={0.001} max={1000} step={0.05} unit="m" onCommit={(aoDistance) => run('render.set', { aoDistance })} testId="scene-ao-distance" />
          ) : null}
          <NumberInput label={t('aoStrength')} defaultValue={described('render.set', 'aoStrength')} value={info.render.aoStrength} min={0} max={4} step={0.05} onCommit={(aoStrength) => run('render.set', { aoStrength })} testId="scene-ao-strength" />
        </div>
      ) : null}
      <Row label={t('viewTransform')}>
        <Choice
          label={t('viewTransform')}
          quiet
          value={info.render.view}
          disabled={readOnly}
          choices={[
            ['standard', t('viewStandard')],
            ['agx', t('viewAgx')],
            ['khronosPbrNeutral', t('viewKhronos')],
            ['raw', t('viewRaw')],
          ]}
          testId="scene-view-transform"
          onChange={(view) => run('render.set', { view })}
        />
      </Row>
      <Row label={t('look')}>
        <Choice
          label={t('look')}
          quiet
          value={info.render.look}
          disabled={readOnly}
          choices={[
            ['none', t('lookNone')],
            ['punchy', t('lookPunchy')],
            ['greyscale', t('lookGreyscale')],
            ['veryHighContrast', t('lookVeryHighContrast')],
            ['highContrast', t('lookHighContrast')],
            ['mediumHighContrast', t('lookMediumHighContrast')],
            ['mediumLowContrast', t('lookMediumLowContrast')],
            ['lowContrast', t('lookLowContrast')],
            ['veryLowContrast', t('lookVeryLowContrast')],
          ]}
          testId="scene-look"
          onChange={(look) => run('render.set', { look })}
        />
      </Row>
      <Row label={t('landscape')}>
        <Checkbox label={t('landscapeOn')} checked={info.render.landscape} disabled={readOnly} onChange={(landscape) => run('render.set', { landscape })} testId="scene-landscape" />
      </Row>
      <Row label={t('cameraFilterSize')}>
        <NumberInput label={t('cameraFilterSize')} value={info.render.filterScale} min={0} max={4} step={0.1} unit="px" defaultValue={0} onCommit={(filterScale) => run('render.set', { filterScale })} testId="scene-filter-size" />
      </Row>
      <Row label={t('exposure')}>
        <NumberInput label={t('exposure')} defaultValue={described('render.set', 'exposure')} value={info.render.exposure} min={-32} max={32} step={0.1} onCommit={(exposure) => run('render.set', { exposure })} testId="scene-exposure" />
      </Row>
      <Row label={t('motionBlur')}>
        <Checkbox label={t('cameraBlur')} checked={info.render.motionBlur} disabled={readOnly} onChange={(motionBlur) => run('render.set', { motionBlur })} testId="scene-motion-blur" />
      </Row>
      {info.render.motionBlur ? (
        <div className="scene-track">
          <NumberInput label={t('shutter')} defaultValue={described('render.set', 'shutter')} value={info.render.shutter} min={0.01} max={100} step={0.05} onCommit={(shutter) => run('render.set', { shutter })} testId="scene-shutter" />
          <Choice
            label={t('shutterPosition')}
            quiet
            value={info.render.shutterPosition}
            disabled={readOnly}
            choices={[
              ['center', t('shutterCenter')],
              ['start', t('shutterStart')],
              ['end', t('shutterEnd')],
            ]}
            testId="scene-shutter-position"
            onChange={(shutterPosition) => run('render.set', { shutterPosition })}
          />
        </div>
      ) : null}
      <Row label={t('camera')}>
        <Choice
          label={t('camera')}
          quiet
          value={info.camera != null ? String(info.camera) : 'none'}
          disabled={readOnly || cameras.length === 0}
          choices={info.camera == null ? [['none', t('noCamera')], ...cameras.map((camera) => [String(camera.id), camera.name] as const)] : cameras.map((camera) => [String(camera.id), camera.name] as const)}
          onChange={(value) => value !== 'none' && run('object.setCamera', { object: Number(value) })}
        />
      </Row>
      <Row label={t('worldImage')}>
        <WorldImageSlot info={info} />
      </Row>
      {shaderGroups.length > 0 ? (
        <Row label={t('worldSurface')}>
          <Choice
            label={t('worldSurface')}
            quiet
            value={info.world.surface != null ? String(info.world.surface) : 'none'}
            disabled={readOnly}
            choices={[['none', t('noneChoice')], ...shaderGroups.map((group) => [String(group.id), group.name] as const)]}
            testId="scene-world-surface"
            onChange={(value) => run('world.set', { surface: value === 'none' ? null : Number(value) })}
          />
        </Row>
      ) : null}
      {info.world.image || info.world.surface != null ? (
        <Row label={t('worldRotation')}>
          <NumberInput label={t('worldRotation')} value={info.world.rotation} min={-360} max={360} step={1} unit="°" onCommit={(rotation) => run('world.set', { rotation })} testId="scene-world-rotation" />
        </Row>
      ) : (
        <ColorRow label={t('world')} value={info.world.color} onCommit={(color) => run('world.set', { color })} testId="scene-world-color" />
      )}
      <Row label={t('strength')}>
        <NumberInput label={t('strength')} value={info.world.strength} min={0} max={100} step={0.1} onCommit={(strength) => run('world.set', { strength })} />
      </Row>
      <Row label={t('worldVolume')}>
        <Choice
          label={t('worldVolume')}
          quiet
          value={info.world.volume != null ? String(info.world.volume) : 'none'}
          disabled={readOnly}
          choices={[['none', t('noneChoice')], ...shaderGroups.map((group) => [String(group.id), group.name] as const), ['new', t('newVolume')]]}
          testId="scene-world-volume"
          onChange={(value) => (value === 'new' ? run('node.newGroup', { tree: 'shader', world: true }) : run('world.set', { volume: value === 'none' ? null : Number(value) }))}
        />
      </Row>
    </PanelSection>
  )
}

/** The Scene kit's panels beside the viewport: Outliner, the active object's properties, Scene. */
export function SidePanel({ info }: { info: SceneInfo }) {
  const { t } = useKitEditor()
  const active = info.objects.find((object) => object.id === info.active) ?? null
  return (
    <Panel
      side="right"
      className="scene-side"
      testId="scene-side"
      // A right-click on an outliner row never opens the browser's menu: the tree prevents it where
      // it opens its own (object mode, not read-only); elsewhere there is no menu at all.
      onContextMenu={(event) => event.target instanceof Element && event.target.closest('.scene-outliner .kui-list-row') && event.preventDefault()}
    >
      <Outliner info={info} />
      {active ? (
        <LeaseFields key={active.id} command="object.rename" params={{object: active.id}}>
          <ItemSection key={`item-${active.id}-${info.mode}`} object={active} info={info} />
          <ObjectSection key={`object-${active.id}`} object={active} info={info} />
          <SculptSections info={info} />
          {active.kind === 'mesh' ? <ModifiersSection object={active} info={info} /> : null}
          {active.kind === 'mesh' ? <ParticlesSection object={active} info={info} /> : null}
          <ShapeSections object={active} info={info} />
          {active.kind === 'lattice' ? <LatticeSection key={`lattice-${active.id}`} object={active} info={info} /> : null}
          {active.kind === 'mesh' || active.kind === 'curve' || active.kind === 'text' ? <LeaseFields command={active.material == null ? 'object.rename' : 'material.set'} params={active.material == null ? {object: active.id} : {material: active.material}}><MaterialSection object={active} info={info} /></LeaseFields> : null}
          {active.kind === 'light' ? <LightSection object={active} /> : null}
          {active.kind === 'camera' ? <CameraSection object={active} info={info} /> : null}
          <RigSections object={active} info={info} />
          <ConstraintsSection key={`constraints-${active.id}`} object={active} info={info} />
          <DriversSection key={`drivers-${active.id}`} object={active} info={info} />
          <PhysicsSection key={`physics-${active.id}`} object={active} info={info} />
        </LeaseFields>
      ) : (
        <p className="kui-muted scene-empty scene-no-active">{t('nothingSelected')}</p>
      )}
      <SceneSection info={info} />
      <ActionsSection info={info} />
      <KeyingSetsSection info={info} />
      <PhysicsWorldSection info={info} />
      <ScenePanelOverlay />
    </Panel>
  )
}

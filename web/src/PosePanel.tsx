import { useState } from 'react'
import { DiamondIcon, PlusIcon, TrashIcon } from '@kition/tessera/icons/react'
import { ListBox } from '@kition/tessera/ui'
import { Button, Checkbox, Choice, IconButton, PanelSection, Segmented, useKitEditor, useReadOnly } from '@kition/base/editor'
import { NumberInput, Row, VectorRow, leaveSelectAll, useRun } from './SidePanel'
import type { VariableTarget } from './AnimationData'
import { AxisDistanceFields, validPair, type AxisDistance } from './AxisDistanceFields'
import { BendTarget } from './BendTarget'
import { ConstraintsSection } from './Constraints'
import { FALLOFFS } from './Proportional'
import type { SceneBone, SceneInfo, SceneObject } from './scene'

/** The armature's mode switch, its bones, and the active bone's rest shape or pose. */
function BonesSection({ object, info }: { object: SceneObject; info: SceneInfo }) {
  const { phrase: p, t } = useKitEditor()
  const readOnly = useReadOnly()
  const run = useRun()
  const editing = info.mode === 'armatureEdit' || info.mode === 'pose'
  const mode = info.mode === 'armatureEdit' ? 'edit' : info.mode === 'pose' ? 'pose' : 'object'
  const bone: SceneBone | undefined = object.bones.find((item) => item.name === info.activeBone)
  return (
    <PanelSection title={p('Bones')} testId="scene-bones">
      <Row label={t('armatureMode')}>
        <Segmented
          label={t('armatureMode')}
          value={mode}
          disabled={readOnly}
          segments={[
            { value: 'object', label: t('modeObject') },
            { value: 'edit', label: t('modeEdit') },
            { value: 'pose', label: t('modePose') },
          ]}
          onChange={(value) => {
            if (value === 'pose') run('mode.pose', { object: object.id, on: true })
            else if (value === 'object') run(info.mode === 'pose' ? 'mode.pose' : 'mode.armature', info.mode === 'pose' ? { on: false } : {})
            else if (info.mode !== 'armatureEdit') run('mode.armature', { object: object.id })
          }}
        />
      </Row>
      <ListBox
        label={p('Bones')}
        className="scene-bone-list"
        testId="scene-bone-list"
        rows={object.bones.map((item) => ({
          key: item.name,
          label: item.name,
          className: 'scene-bone-row',
          style: { paddingInlineStart: 8 + depthOf(object.bones, item) * 12 },
          testId: 'scene-bone-item',
          data: { name: item.name, active: item.name === info.activeBone || undefined },
        }))}
        disabled={!editing}
        selection="multiple"
        shiftSelect="toggle"
        selected={info.bones}
        onSelect={(_keys, { key, how }) => {
          if (key != null && how !== 'all' && how !== 'clear') run('bone.select', { bones: [key], extend: how !== 'replace' })
        }}
        onKeyDown={leaveSelectAll}
      />
      {info.mode === 'armatureEdit' ? (
        <div className="scene-bone-actions">
          <Button size="sm" disabled={readOnly} onClick={() => run('bone.add', {})} data-testid="scene-bone-add">
            {p('Add Bone')}
          </Button>
          <Button size="sm" disabled={readOnly || info.bones.length === 0} onClick={() => run('bone.extrude', {})} data-testid="scene-bone-extrude">
            {p('Extrude Bone')}
          </Button>
        </div>
      ) : null}
      {bone && info.mode === 'armatureEdit' ? (
        <>
          <VectorRow label={t('head')} value={bone.head} unit="m" step={0.1} onCommit={(head) => run('bone.set', { bone: bone.name, head })} testId="scene-bone-head" />
          <VectorRow label={t('tail')} value={bone.tail} unit="m" step={0.1} onCommit={(tail) => run('bone.set', { bone: bone.name, tail })} testId="scene-bone-tail" />
          <Row label={t('roll')}>
            <NumberInput label={t('roll')} value={bone.roll} unit="°" step={1} onCommit={(roll) => run('bone.set', { bone: bone.name, roll })} testId="scene-bone-roll" />
          </Row>
          <Row label={t('parentBone')}>
            <Choice
              label={t('parentBone')}
              quiet
              value={bone.parent ?? ''}
              disabled={readOnly}
              choices={[['', t('noParent')], ...object.bones.filter((other) => other.name !== bone.name).map((other) => [other.name, other.name] as const)]}
              onChange={(parent) => run('bone.set', { bone: bone.name, parent })}
            />
          </Row>
          <Row label={t('boneOptions')}>
            <div className="scene-checks">
              <Checkbox label={t('connected')} checked={bone.connected} disabled={readOnly || !bone.parent} onChange={(connected) => run('bone.set', { bone: bone.name, connected })} />
              <Checkbox label={t('deform')} checked={bone.deform} disabled={readOnly} onChange={(deform) => run('bone.set', { bone: bone.name, deform })} />
            </div>
          </Row>
          <EnvelopeRows bone={bone} />
        </>
      ) : null}
      {bone && info.mode === 'pose' ? (
        <>
          <VectorRow label={t('location')} value={bone.pose.location} unit="m" step={0.1} onCommit={(location) => run('pose.set', { bones: [bone.name], location })} testId="scene-pose-location" />
          <VectorRow label={t('rotation')} value={bone.pose.rotation} unit="°" step={1} onCommit={(rotation) => run('pose.set', { bones: [bone.name], rotation })} testId="scene-pose-rotation" />
          <VectorRow label={t('scale')} value={bone.pose.scale} step={0.1} onCommit={(scale) => run('pose.set', { bones: [bone.name], scale })} testId="scene-pose-scale" />
          <ShapeRows bone={bone} object={object} info={info} />
          <div className="scene-bone-actions">
            <Button size="sm" disabled={readOnly} onClick={() => run('pose.insertKey', {})} data-testid="scene-pose-key">
              {p('Insert Keyframe')}
            </Button>
            <Button size="sm" disabled={readOnly} onClick={() => run('pose.clear', {})}>
              {p('Clear Pose')}
            </Button>
          </div>
        </>
      ) : null}
    </PanelSection>
  )
}

/** A bone's envelope: the radii at its head and tail, how far past them it fades, its weight,
 * and whether it multiplies the bone's vertex group. */
function EnvelopeRows({ bone }: { bone: SceneBone }) {
  const { t } = useKitEditor()
  const readOnly = useReadOnly()
  const run = useRun()
  const set = (values: Record<string, unknown>) => run('bone.set', { bone: bone.name, ...values })
  const field = (key: 'headRadius' | 'tailRadius' | 'distance' | 'weight', name: string, unit?: string) => (
    <Row label={t(name)}>
      <NumberInput label={t(name)} value={bone.envelope[key]} min={0} max={1000} step={0.05} unit={unit} onCommit={(value) => set({ [name]: value })} testId={`scene-bone-${name}`} />
    </Row>
  )
  return (
    <>
      {field('headRadius', 'headRadius', 'm')}
      {field('tailRadius', 'tailRadius', 'm')}
      {field('distance', 'envelopeDistance', 'm')}
      {field('weight', 'envelopeWeight')}
      <Row label={t('envelope')}>
        <Checkbox label={t('envelopeMultiply')} checked={bone.envelope.multiply} disabled={readOnly} onChange={(envelopeMultiply) => set({ envelopeMultiply })} />
      </Row>
    </>
  )
}

/** A bone's custom shape: the object drawing it, and its offset, turn, and scale in the bone's
 * axes, scaled by the bone's length or not, drawn as wire or not. */
function ShapeRows({ bone, object, info }: { bone: SceneBone; object: SceneObject; info: SceneInfo }) {
  const { t } = useKitEditor()
  const readOnly = useReadOnly()
  const run = useRun()
  const set = (values: Record<string, unknown>) => run('bone.set', { bone: bone.name, ...values })
  const shapes = info.objects.filter((other) => other.id !== object.id && (other.kind === 'mesh' || other.kind === 'curve' || other.kind === 'text'))
  const shape = bone.shape
  return (
    <>
      <Row label={t('customShape')}>
        <Choice
          label={t('customShape')}
          quiet
          value={shape ? String(shape.object) : 'none'}
          disabled={readOnly}
          choices={[['none', t('noShape')], ...shapes.map((other) => [String(other.id), other.name] as const)]}
          onChange={(value) => set({ shape: value === 'none' ? null : Number(value) })}
          testId="scene-bone-shape"
        />
      </Row>
      {shape ? (
        <>
          <VectorRow label={t('shapeTranslation')} value={shape.translation} unit="m" step={0.1} onCommit={(shapeTranslation) => set({ shapeTranslation })} testId="scene-bone-shape-translation" />
          <VectorRow label={t('shapeRotation')} value={shape.rotation} unit="°" step={1} onCommit={(shapeRotation) => set({ shapeRotation })} testId="scene-bone-shape-rotation" />
          <VectorRow label={t('shapeScale')} value={shape.scale} step={0.1} onCommit={(shapeScale) => set({ shapeScale })} testId="scene-bone-shape-scale" />
          <Row label={t('boneOptions')}>
            <div className="scene-checks">
              <Checkbox label={t('shapeBoneSize')} checked={shape.boneSize} disabled={readOnly} onChange={(shapeBoneSize) => set({ shapeBoneSize })} />
              <Checkbox label={t('shapeWire')} checked={shape.wire} disabled={readOnly} onChange={(shapeWire) => set({ shapeWire })} testId="scene-bone-shape-wire" />
            </div>
          </Row>
        </>
      ) : null}
    </>
  )
}

function depthOf(bones: SceneBone[], bone: SceneBone) {
  let depth = 0
  let parent = bone.parent
  while (parent && depth < bones.length) {
    depth += 1
    parent = bones.find((other) => other.name === parent)?.parent ?? null
  }
  return depth
}

/** A mesh's vertex groups: add, remove, and (in edit mode) assign the selection at a weight. */
function GroupsSection({ object, info }: { object: SceneObject; info: SceneInfo }) {
  const { phrase: p, t } = useKitEditor()
  const readOnly = useReadOnly()
  const run = useRun()
  const [current, setCurrent] = useState<string | null>(null)
  const [weight, setWeight] = useState(1)
  const chosen = object.vertexGroups.find((group) => group.name === current)?.name ?? object.vertexGroups[0]?.name ?? null
  const editing = info.mode === 'edit' && info.editing === object.id
  return (
    <PanelSection
      title={p('Vertex Groups')}
      testId="scene-vertex-groups"
      actions={<IconButton icon={PlusIcon} label={p('Add Vertex Group')} disabled={readOnly} onClick={() => run('vertexGroup.add', { object: object.id })} data-testid="scene-group-add" />}
    >
      {object.vertexGroups.length ? (
        <ListBox
          label={p('Vertex Groups')}
          className="scene-bone-list"
          testId="scene-group-list"
          rows={object.vertexGroups.map((group) => ({
            key: group.name,
            label: group.name,
            className: 'scene-bone-row',
            testId: 'scene-group-item',
            data: { name: group.name },
            trailing: (
              <>
                <span className="kui-muted tabular-nums">{t('groupCount', { count: group.vertices })}</span>
                <IconButton icon={TrashIcon} label={p('Remove Vertex Group')} disabled={readOnly} onClick={() => run('vertexGroup.remove', { object: object.id, name: group.name })} />
              </>
            ),
          }))}
          selected={chosen ? [chosen] : []}
          onSelect={([key]) => key != null && setCurrent(key)}
        />
      ) : (
        <p className="kui-muted scene-empty">{t('noGroups')}</p>
      )}
      {editing && chosen ? (
        <>
          <Row label={t('weight')}>
            <NumberInput label={t('weight')} value={weight} min={0} max={1} step={0.05} track onCommit={setWeight} testId="scene-group-weight" />
          </Row>
          <div className="scene-bone-actions">
            <Button size="sm" disabled={readOnly || info.vertices.length === 0} onClick={() => run('vertexGroup.assign', { name: chosen, weight })} data-testid="scene-group-assign">
              {p('Assign to Group')}
            </Button>
            <Button size="sm" disabled={readOnly || info.vertices.length === 0} onClick={() => run('vertexGroup.unassign', { name: chosen })}>
              {p('Remove from Group')}
            </Button>
            <Button size="sm" onClick={() => run('vertexGroup.select', { name: chosen })}>
              {p('Select Group')}
            </Button>
          </div>
        </>
      ) : null}
    </PanelSection>
  )
}

/** The same consecutive armature block that pose capture inverts. */
function poseLayers(object: SceneObject) {
  const layers: string[] = []
  for (const step of object.modifiers) {
    if (!step.enabled || (!layers.length && step.kind === 'inertia')) continue
    if (step.kind !== 'armature') break
    layers.push(step.name)
  }
  return layers
}

function PoseShape({ object, info, layers }: { object: SceneObject; info: SceneInfo; layers: string[] }) {
  const { t } = useKitEditor()
  const readOnly = useReadOnly()
  const run = useRun()
  const [picked, setPicked] = useState('')
  const sources = info.objects.filter((o) => o.id !== object.id && o.mesh && o.mesh.vertices === object.mesh?.vertices && o.mesh.faces === object.mesh?.faces)
  const source = sources.find((o) => String(o.id) === picked)
  return (
    <>
      <Row label={t('posedMesh')}>
        <Choice
          label={t('posedMesh')}
          quiet
          value={source ? picked : ''}
          choices={[['', t('noTarget')], ...sources.map((o) => [String(o.id), o.name] as const)]}
          onChange={setPicked}
          disabled={readOnly || !sources.length}
          testId="scene-pose-source"
        />
      </Row>
      <div className="scene-bone-actions">
        <Button size="sm" disabled={readOnly || !source} onClick={() => source && run('shapeKey.add', { object: object.id, space: 'pose', from: source.id, name: source.name })} data-testid="scene-pose-capture">
          {t('captureCorrection')}
        </Button>
      </div>
      <p className="kui-muted scene-empty">{t('poseShapeHint')}</p>
      {layers.length > 1 ? <p className="kui-muted scene-anim-status">{layers.join(' → ')}</p> : null}
    </>
  )
}

/** Keep existing key tracks and drivers intact when binding a shape. */
function availableShapes(object: SceneObject, info: SceneInfo, picked: string) {
  const used = new Set(info.animation.channels.filter((ch) => ch.object === object.id && ch.property === 'shapeKey').map((ch) => ch.path))
  const keys = object.shapeKeys.filter((key) => !used.has(key.name))
  const name = keys.find((key) => key.name === picked)?.name ?? keys.at(-1)?.name
  return { keys, name }
}

/** A standard driver, editable afterwards in Drivers. Descending limits activate on extension. */
function BendCorrection({ object, info }: { object: SceneObject; info: SceneInfo }) {
  const { t } = useKitEditor()
  const run = useRun()
  const readOnly = useReadOnly()
  const [open, setOpen] = useState(false)
  const [picked, setPicked] = useState('')
  const [joint, setJoint] = useState<VariableTarget>()
  const [start, setStart] = useState(45)
  const [full, setFull] = useState(110)
  if (!info.objects.some((rig) => rig.bones.some((bone) => bone.parent))) return null
  const { keys, name } = availableShapes(object, info, picked)
  if (!name) return null
  const valid = joint && info.objects.find((rig) => rig.id === joint.object)?.bones.some((bone) => bone.name === joint.bone && bone.parent)
  if (!open) {
    return (
      <div className="scene-bone-actions">
        <Button size="sm" disabled={readOnly} onClick={() => setOpen(true)} data-testid="scene-bend-show">{t('driveByBend')}</Button>
      </div>
    )
  }
  return (
    <>
      <Row label={t('shapeKey')}>
        <Choice label={t('shapeKey')} quiet disabled={readOnly} choices={keys.map((key) => [key.name, key.name] as const)} value={name} onChange={setPicked} testId="scene-bend-key" />
      </Row>
      <Row label={t('targetBone')}>
        <BendTarget info={info} target={joint} onChange={setJoint} testId="scene-bend-joint" />
      </Row>
      <Row label={t('bendStart')}>
        <NumberInput label={t('bendStart')} value={start} min={0} max={180} unit="°" step={1} onCommit={setStart} testId="scene-bend-start" />
      </Row>
      <Row label={t('bendFull')}>
        <NumberInput label={t('bendFull')} value={full} min={0} max={180} unit="°" step={1} onCommit={setFull} testId="scene-bend-full" />
      </Row>
      <p className="kui-muted scene-empty">{t(start === full ? 'bendEqual' : 'bendHint')}</p>
      <div className="scene-bone-actions">
        <Button size="sm" disabled={readOnly || !valid || start === full} onClick={() => {
          run('driver.add', {
            object: object.id, property: 'shapeKey', shapeKey: name,
            expression: `smoothstep(${start},${full},degrees(bend))`,
            variables: [{ name: 'bend', kind: 'bendAngle', target: joint }],
          })
          setOpen(false)
        }} data-testid="scene-bend-bind">{t('driveByBend')}</Button>
        <Button size="sm" onClick={() => setOpen(false)}>{t('cancel')}</Button>
      </div>
    </>
  )
}

function DistanceCorrection({ object, info }: { object: SceneObject; info: SceneInfo }) {
  const { t } = useKitEditor()
  const readOnly = useReadOnly()
  const run = useRun()
  const [open, setOpen] = useState(false)
  const [picked, setPicked] = useState('')
  const [points, setPoints] = useState<AxisDistance>({ axis: 0 })
  const [start, setStart] = useState(0)
  const [full, setFull] = useState(0.1)
  const { keys, name } = availableShapes(object, info, picked)
  if (!name) return null
  if (!open) {
    return (
      <div className="scene-bone-actions">
        <Button size="sm" disabled={readOnly} onClick={() => setOpen(true)} data-testid="scene-distance-show">{t('driveByDistance')}</Button>
      </div>
    )
  }
  return (
    <>
      <Row label={t('shapeKey')}>
        <Choice label={t('shapeKey')} quiet disabled={readOnly} choices={keys.map((key) => [key.name, key.name] as const)} value={name} onChange={setPicked} testId="scene-distance-key" />
      </Row>
      <AxisDistanceFields info={info} value={points} onChange={setPoints} testId="scene-distance" />
      <Row label={t('distanceStart')}>
        <NumberInput label={t('distanceStart')} value={start} unit="m" step={0.01} precision={4} onCommit={setStart} testId="scene-distance-start" />
      </Row>
      <Row label={t('distanceFull')}>
        <NumberInput label={t('distanceFull')} value={full} unit="m" step={0.01} precision={4} onCommit={setFull} testId="scene-distance-full" />
      </Row>
      {start === full ? <p className="kui-muted scene-empty">{t('distanceEqual')}</p> : null}
      <div className="scene-bone-actions">
        <Button size="sm" disabled={readOnly || !validPair(info, points) || start === full} onClick={() => {
          run('driver.add', {
            object: object.id, property: 'shapeKey', shapeKey: name,
            expression: `smoothstep(${start},${full},offset)`,
            variables: [{ name: 'offset', kind: 'axisDistance', ...points }],
          })
          setOpen(false)
        }} data-testid="scene-distance-bind">{t('driveByDistance')}</Button>
        <Button size="sm" onClick={() => setOpen(false)}>{t('cancel')}</Button>
      </div>
    </>
  )
}

function ShapeKeysSection({ object, info }: { object: SceneObject; info: SceneInfo }) {
  const { phrase: p, t } = useKitEditor()
  const readOnly = useReadOnly()
  const run = useRun()
  const editing = info.mode === 'edit' && info.editing === object.id
  const layers = poseLayers(object)
  const driven = new Set(info.animation.drivers.filter((d) => d.object === object.id && d.property === 'shapeKey').map((d) => d.path))
  return (
    <PanelSection
      title={p('Shape Keys')}
      testId="scene-shape-keys"
      actions={<IconButton icon={PlusIcon} label={p('Add Shape Key')} disabled={readOnly} onClick={() => run('shapeKey.add', { object: object.id })} data-testid="scene-shape-add" />}
    >
      {layers.length ? <PoseShape key={object.id} object={object} info={info} layers={layers} /> : null}
      {object.shapeKeys.length ? (
        <>
          {info.mode === 'object' ? <BendCorrection key={object.id} object={object} info={info} /> : null}
          {info.mode === 'object' ? <DistanceCorrection key={`distance-${object.id}`} object={object} info={info} /> : null}
          <div className="scene-key-row scene-basis">
            <span>{t('basis')}</span>
          </div>
          {object.shapeKeys.map((key) => (
            <div key={key.name} className="scene-key-row" data-testid="scene-shape-item" data-name={key.name}>
              <span className="scene-key-name">{key.name}</span>
              {driven.has(key.name) ? (
                <output title={p('Drivers')} data-testid={`scene-shape-driven-${key.name}`}>{key.value.toFixed(3)}</output>
              ) : (
                <NumberInput label={key.name} value={key.value} min={0} max={1} step={0.05} track onCommit={(value) => run('shapeKey.set', { object: object.id, name: key.name, value })} testId={`scene-shape-value-${key.name}`} />
              )}
              <IconButton icon={DiamondIcon} label={p('Key Shape Value')} disabled={readOnly || driven.has(key.name)} onClick={() => run('shapeKey.insertKey', { object: object.id, name: key.name })} />
              <IconButton icon={TrashIcon} label={p('Remove Shape Key')} disabled={readOnly} onClick={() => run('shapeKey.remove', { object: object.id, name: key.name })} />
            </div>
          ))}
          {editing ? <ShapeNudge key={`nudge-${object.id}`} object={object} info={info} canPose={layers.length > 0} /> : null}
        </>
      ) : (
        <p className="kui-muted scene-empty">{t('noShapeKeys')}</p>
      )}
    </PanelSection>
  )
}

/** Edits the selected part of a key without moving the basis or changing its weight. */
function ShapeNudge({ object, info, canPose }: { object: SceneObject; info: SceneInfo; canPose: boolean }) {
  const { phrase: p, t } = useKitEditor()
  const readOnly = useReadOnly()
  const run = useRun()
  const [key, setKey] = useState(object.shapeKeys[0]?.name ?? '')
  const [posed, setPosed] = useState(false)
  const localOffset = useState<[number, number, number]>([0, 0, 0.1])
  const poseOffset = useState<[number, number, number]>([0, 0, 0.001])
  const [turn, setTurn] = useState(false)
  const [soften, setSoften] = useState(false)
  const [smoothing, setSmoothing] = useState(0.5)
  const [iterations, setIterations] = useState(2)
  const [resize, setResize] = useState(false)
  const [scale, setScale] = useState<[number, number, number]>([1, 1, 1])
  const [rotation, setRotation] = useState<[number, number, number]>([0, 0, 0])
  const [customOrigin, setCustomOrigin] = useState(false)
  const [origin, setOrigin] = useState<[number, number, number]>([0, 0, 0])
  const afterEdit = useState<[number, number, number]>([0, 0, 0])
  const [spread, setSpread] = useState(false)
  const [radius, setRadius] = useState(0.05)
  const [connected, setConnected] = useState(true)
  const [falloff, setFalloff] = useState('smooth')
  const inPose = canPose && posed
  const transform = soften || turn || resize
  const [offset, setOffset] = transform ? afterEdit : inPose ? poseOffset : localOffset
  const changed = offset.some(v => v !== 0) || (turn && rotation.some(v => v !== 0))
    || (resize && scale.some(v => v !== 1)) || (soften && smoothing > 0)
  const name = object.shapeKeys.some((item) => item.name === key) ? key : (object.shapeKeys[0]?.name ?? '')
  const move = () => run('shapeKey.offset', {
    name, offset, space: inPose ? 'pose' : 'local',
    ...(soften ? { smoothing, iterations } : {}),
    ...(resize ? { scale } : {}),
    ...(turn ? { rotation } : {}),
    ...((turn || resize) && customOrigin ? { origin } : {}),
    ...(spread ? { radius, connected, falloff } : {}),
  })
  return (
    <>
      <Row label={t('shapeKey')}>
        <Choice label={t('shapeKey')} quiet value={name} choices={object.shapeKeys.map((item) => [item.name, item.name] as const)} onChange={setKey} />
      </Row>
      {canPose ? (
        <>
          <Checkbox label={t('poseOffset')} checked={posed} disabled={readOnly} onChange={setPosed} testId="scene-shape-pose-offset" />
          {posed ? <p className="kui-muted scene-empty">{t('poseOffsetHint')}</p> : null}
        </>
      ) : null}
      <Checkbox label={t('shapeSoften')} checked={soften} disabled={readOnly} onChange={setSoften} testId="scene-shape-soften" />
      {soften ? (
        <>
          <Row label={t('shapeSmoothing')}>
            <NumberInput label={t('shapeSmoothing')} value={smoothing} min={0} max={1} step={0.05} precision={2} onCommit={setSmoothing} testId="scene-shape-smoothing" />
          </Row>
          <Row label={t('iterations')}>
            <NumberInput label={t('iterations')} value={iterations} min={1} max={32} step={1} precision={0} onCommit={v => setIterations(Math.round(v))} testId="scene-shape-iterations" />
          </Row>
          <p className="kui-muted scene-empty">{t('shapeSoftenHint')}</p>
        </>
      ) : null}
      <Checkbox label={t('shapeResize')} checked={resize} disabled={readOnly} onChange={setResize} testId="scene-shape-resize" />
      {resize ? <VectorRow label={t('scale')} value={scale} step={0.01} precision={3} defaults={[1, 1, 1]} onCommit={setScale} testId="scene-shape-scale" /> : null}
      <Checkbox label={t('shapeTurn')} checked={turn} disabled={readOnly} onChange={setTurn} testId="scene-shape-turn" />
      {turn ? <VectorRow label={t('rotation')} value={rotation} unit="°" step={1} onCommit={setRotation} testId="scene-shape-rotation" /> : null}
      {turn || resize ? (
        <>
          <Checkbox label={t('shapeCustomOrigin')} checked={customOrigin} disabled={readOnly} onChange={setCustomOrigin} testId="scene-shape-custom-origin" />
          {customOrigin ? <VectorRow label={t('shapeOrigin')} value={origin} unit="m" step={0.001} precision={4} onCommit={setOrigin} testId="scene-shape-origin" /> : null}
          <p className="kui-muted scene-empty">{t('shapeTurnHint')}</p>
        </>
      ) : null}
      <VectorRow label={t('offset')} value={offset} unit="m" step={inPose || transform ? 0.001 : 0.05} precision={inPose || transform ? 4 : undefined} onCommit={setOffset} testId="scene-shape-offset" />
      <Checkbox label={t('shapeSpread')} checked={spread} disabled={readOnly} onChange={setSpread} testId="scene-shape-spread" />
      {spread ? (
        <>
          <Row label={t('shapeRadius')}>
            <NumberInput label={t('shapeRadius')} value={radius} min={0.0001} unit="m" step={0.001} precision={4} onCommit={setRadius} testId="scene-shape-radius" />
          </Row>
          <Row label={t('falloff')}>
            <Choice label={t('falloff')} quiet value={falloff} choices={FALLOFFS.map((item) => [item, t(`falloff_${item}`)] as const)} disabled={readOnly} onChange={setFalloff} testId="scene-shape-falloff" />
          </Row>
          <Checkbox label={t('connectedOnly')} checked={connected} disabled={readOnly} onChange={setConnected} testId="scene-shape-connected" />
          <p className="kui-muted scene-empty">{t(connected ? 'shapeEdgeRadius' : 'shapeDirectRadius')}</p>
        </>
      ) : null}
      <div className="scene-bone-actions">
        <Button size="sm" disabled={readOnly || info.vertices.length === 0 || !name || !changed} onClick={move} data-testid="scene-shape-move">
          {transform ? t('shapeApplyEdit') : p('Move in Shape Key')}
        </Button>
      </div>
    </>
  )
}

/** The rigging sections the active object has. */
export function RigSections({ object, info }: { object: SceneObject; info: SceneInfo }) {
  if (object.kind === 'armature')
    return (
      <>
        <BonesSection object={object} info={info} />
        {info.mode === 'pose' && info.activeBone ? <ConstraintsSection key={`bone-${info.activeBone}`} object={object} info={info} bone={info.activeBone} /> : null}
      </>
    )
  if (object.kind !== 'mesh') return null
  return (
    <>
      <GroupsSection object={object} info={info} />
      <ShapeKeysSection object={object} info={info} />
    </>
  )
}

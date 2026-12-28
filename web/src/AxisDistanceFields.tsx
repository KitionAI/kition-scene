import { Choice, useKitEditor, useReadOnly } from '@kition/base/editor'
import type { VariableTarget } from './AnimationData'
import { Row } from './SidePanel'
import type { SceneInfo } from './scene'

export type AxisDistance = { a?: VariableTarget; b?: VariableTarget; axis?: number }

function samePoint(a?: VariableTarget, b?: VariableTarget) {
  return a?.object === b?.object && a?.bone === b?.bone
}

/** Recheck references when a picker stays open across an edit or undo. */
export function validPair(info: SceneInfo, { a, b }: AxisDistance) {
  const present = (target?: VariableTarget) =>
    target && info.objects.some((object) => object.id === target.object && (!target.bone || object.bones.some((bone) => bone.name === target.bone)))
  return Boolean(present(a) && present(b) && !samePoint(a, b))
}

export function AxisDistanceFields({ info, value, onChange, testId }: {
  info: SceneInfo
  value: AxisDistance
  onChange: (next: AxisDistance) => void
  testId: string
}) {
  const { t } = useKitEditor()
  const readOnly = useReadOnly()
  const { a, b, axis = 0 } = value
  const points = info.objects.flatMap((object) => [
    { target: { object: object.id }, label: object.name },
    ...object.bones.map((bone) => ({ target: { object: object.id, bone: bone.name }, label: `${object.name} · ${bone.name}` })),
  ])
  function point(field: 'a' | 'b', label: string) {
    const id = (target: VariableTarget) => JSON.stringify([target.object, target.bone])
    const selected = points.find((point) => samePoint(point.target, value[field]))
    return (
      <Row label={label}>
        <Choice
          label={label}
          quiet
          disabled={readOnly}
          value={selected ? id(selected.target) : ''}
          choices={[['', t('noTarget')], ...points.map((item) => [id(item.target), item.label] as const)]}
          onChange={(key) => onChange({ a, b, axis, [field]: points.find((item) => id(item.target) === key)?.target })}
          testId={`${testId}-${field}`}
        />
      </Row>
    )
  }
  return (
    <div style={{ gridColumn: '1 / -1', minWidth: 0 }}>
      {point('a', t('variableFirst'))}
      {point('b', t('variableSecond'))}
      <Row label={t('axis')}>
        <Choice label={t('axis')} quiet disabled={readOnly} value={String(axis)} choices={[['0', 'X'], ['1', 'Y'], ['2', 'Z']]} onChange={(next) => onChange({ a, b, axis: Number(next) })} testId={`${testId}-axis`} />
      </Row>
      <p className="kui-muted scene-anim-status">{t('axisDistanceHint')}</p>
    </div>
  )
}

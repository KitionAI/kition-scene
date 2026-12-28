import { Choice, useKitEditor, useReadOnly } from '@kition/base/editor'
import type { VariableTarget } from './AnimationData'
import type { SceneInfo } from './scene'

/** Select both ends of a joint in one edit. A root has no bend to measure. */
export function BendTarget({ info, target, onChange, testId }: { info: SceneInfo; target?: VariableTarget; onChange: (target?: VariableTarget) => void; testId: string }) {
  const { t } = useKitEditor()
  const readOnly = useReadOnly()
  const joints = info.objects.flatMap((rig) =>
    rig.bones.filter((bone) => bone.parent).map((bone) => ({
      id: JSON.stringify([rig.id, bone.name]),
      label: `${rig.name} · ${bone.parent} → ${bone.name}`,
      target: { object: rig.id, bone: bone.name },
    })),
  )
  const current = joints.find((joint) => joint.target.object === target?.object && joint.target.bone === target?.bone)
  return (
    <Choice
      label={t('var_bendAngle')}
      quiet
      value={current?.id ?? ''}
      disabled={readOnly || !joints.length}
      choices={[['', t('noTarget')], ...joints.map((joint) => [joint.id, joint.label] as const)]}
      onChange={(id) => onChange(joints.find((joint) => joint.id === id)?.target)}
      testId={testId}
    />
  )
}

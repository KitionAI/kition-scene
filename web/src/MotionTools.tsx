import { useState } from 'react'
import { Button, Checkbox, Choice, TextInput, useKitEditor, useReadOnly } from '@kition/sdk/editor'
import { animationOf } from './animation'
import { NumberInput, Row } from './SidePanel'
import type { SceneInfo, SceneObject } from './scene'

type Measurement = {
  baseline: number
  added: number
  first: number | null
  minimum: number
  groups: { drift: number; intervals: { start: number; end: number }[] }[]
}

/** All sampling and geometry changes go through the worker's Scene commands. */
export function MotionTools({ info, active }: { info: SceneInfo; active: SceneObject }) {
  const { t, session, run } = useKitEditor()
  const doc = session.doc
  const readOnly = useReadOnly()
  const timeline = animationOf(doc?.info)
  const [operation, setOperation] = useState('motionContact')
  const [start, setStart] = useState(timeline.frame)
  const [end, setEnd] = useState(Math.max(timeline.frame, Math.min(timeline.end, timeline.frame + 8)))
  const [anchor, setAnchor] = useState(timeline.frame)
  const [source, setSource] = useState(timeline.start)
  const [blendIn, setBlend] = useState(4)
  const [scale, setScale] = useState(1)
  const [interpolation, setInterpolation] = useState('bezier')
  const [axis, setAxis] = useState('1')
  const [root, setRoot] = useState('')
  const [target, setTarget] = useState('')
  const [region, setRegion] = useState('')
  const [center, setCenter] = useState('')
  const [samples, setSamples] = useState(1)
  const [pose, setPose] = useState(false)
  const [protect, setProtect] = useState(true)
  const [offsets, setOffsets] = useState({ x: '0', y: '0', z: '0' })
  const [busy, setBusy] = useState(false)
  const [report, setReport] = useState('')
  const contact = operation === 'motionContact'
  const inspect = operation === 'motionInspect'
  const sculpt = operation === 'motionField'
  const blend = operation === 'motionBlend'
  const meshes = info.objects.filter((o) => o.kind === 'mesh')
  const roots = info.objects.filter((o) => o.parent == null && info.selected.includes(o.id))
  const invalid = (!inspect && readOnly) || busy || (!sculpt && (end < start || end - start >= 4096))
    || ((contact || blend) && (anchor < start || anchor > end))
    || (contact && !!target && (!region.trim() || !meshes.some((o) => String(o.id) === target)))
    || (inspect && !region.trim() && !!center.trim())
    || (blend && (blendIn > end - start + 1 || (!!root && !roots.some((o) => String(o.id) === root))))
    || (sculpt && !Object.values(offsets).some((s) => s.trim() && s.trim() !== '0'))

  const number = (name: string, value: number, change: (n: number) => void, min?: number, max?: number, step = 1) => (
    <Row label={t(name)}><NumberInput label={t(name)} value={value} onCommit={change} step={step} min={min} max={max} testId={`scene-${name}`} /></Row>
  )
  const text = (label: string, value: string, change: (v: string) => void) => (
    <Row label={label}><TextInput aria-label={label} className="scene-anim-text" data-mono value={value} onKeyDown={(e) => e.stopPropagation()} onChange={(e) => change(e.currentTarget.value)} /></Row>
  )
  const apply = async () => {
    if (!doc || invalid) return
    const objects = info.selected
    const patch = { expression: region, ...(center.trim() && { center }) }
    setBusy(true)
    setReport('')
    try {
      if (contact) {
        await run('animation.insertKey', { objects: [active.id], frame: anchor, ...(target && { target: Number(target) }), range: { start, end, contact: true, ...(target && patch) } })
      } else if (blend) {
        await run('animation.insertKey', { objects, frame: anchor, ...(root && { root: Number(root) }), range: { start, end, actionStart: source, scale, blendIn, interpolation, ...(root && { axis: Number(axis) }) } })
      } else if (sculpt) {
        await run('shapeKey.add', { object: active.id, space: pose ? 'pose' : 'local', protect, expression: { ...offsets, weight: region.trim() || '1' } })
      } else if (inspect) {
        const answer = JSON.parse(await doc.execute('animation.inspectMotion', {
          object: active.id, start, end, samples, groups: region.trim() ? [{ name: active.name, ...patch }] : [],
        })) as Measurement
        const group = answer.groups[0]
        const lines = [t('motionMeasured', { baseline: answer.baseline, added: answer.added, height: (answer.minimum * 1000).toFixed(3) })]
        if (answer.first != null) lines.push(t('motionFirst', { frame: answer.first }))
        if (group) lines.push(t('motionMeasuredContact', { count: group.intervals.length, drift: (group.drift * 1000).toFixed(4) }))
        setReport(lines.join(' '))
      } else {
        await run('frame.range', { objects, start, end, scale })
      }
    } catch (error) {
      setReport(String(error))
    } finally {
      setBusy(false)
    }
  }
  const choices = ['motionContact', 'motionBlend', 'motionRetime', ...(active.kind === 'mesh' ? ['motionInspect', 'motionField'] : [])]
  return (
    <details className="scene-motion-fields" data-testid="scene-motion-tools" onChange={() => setReport('')}>
      <summary>{t('motionTools')}</summary>
      <Choice label={t('motionTools')} value={operation} choices={choices.map((k) => [k, t(k)] as const)} onChange={(v) => { setReport(''); setOperation(v) }} />
      <p className="scene-anim-status">{t(`${operation}Hint`, { name: active.name, count: info.selected.length })}</p>
      {!sculpt && <>{number('motionStart', start, setStart)}{number('motionEnd', end, setEnd)}</>}
      {(contact || blend) && number('motionAnchor', anchor, setAnchor)}
      {contact && <Choice label={t('motionSole')} value={target} choices={[[ '', t('motionOrigin') ], ...meshes.map((o) => [String(o.id), o.name] as const)]} onChange={setTarget} />}
      {blend && <>
        {number('motionSource', source, setSource)}
        {number('motionBlendLength', blendIn, setBlend, 0)}
        <Choice label={t('motionBlendWeight')} value={interpolation} choices={[[ 'bezier', t('motionSmooth') ], [ 'linear', t('motionLinear') ]]} onChange={setInterpolation} />
        <Choice label={t('motionRoot')} value={root} choices={[[ '', t('motionNoRoot') ], ...roots.map((o) => [String(o.id), o.name] as const)]} onChange={setRoot} />
        {root && <Choice label={t('motionAxis')} value={axis} choices={[[ '0', 'X' ], [ '1', 'Y' ], [ '2', 'Z' ]]} onChange={setAxis} />}
      </>}
      {(blend || operation === 'motionRetime') && number(blend ? 'motionSpeed' : 'motionScale', scale, setScale, 0.001, 1000, 0.05)}
      {inspect && number('motionSamples', samples, setSamples, 1, 16)}
      {(inspect || sculpt || (contact && target)) && <>
        <p className="scene-anim-status">{t('motionRegionHint')}</p>
        {text(t(sculpt ? 'motionWeight' : 'motionRegion'), region, setRegion)}
        {!sculpt && text(t('motionCenter'), center, setCenter)}
      </>}
      {sculpt && <>
        {(['x', 'y', 'z'] as const).map((k) => <div key={k}>{text(k.toUpperCase(), offsets[k], (value) => setOffsets({ ...offsets, [k]: value }))}</div>)}
        <Checkbox label={t('motionAfterSkin')} checked={pose} onChange={setPose} />
        <Checkbox label={t('motionProtect')} checked={protect} onChange={setProtect} />
      </>}
      <Button size="sm" disabled={invalid} onClick={() => void apply()} data-testid="scene-motion-apply">{t(operation)}</Button>
      {(busy || report) && <output className="scene-motion-preview" aria-live="polite">{busy ? '…' : report}</output>}
    </details>
  )
}

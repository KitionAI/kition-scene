import { useState } from 'react'
import { Button, Choice, useKitEditor, useReadOnly } from '@kition/sdk/editor'
import { NumberInput, Row } from './SidePanel'

type Kind = 'flightArc' | 'smoothPulse'
type Call = { time: string; kind: Kind; from: number; to: number; start: number; end: number; peak: number; height: number }
type Props = { expression: string; testId: string; apply: (expression: string) => void }

// Only offer individual edits for literal frame windows. Variables, nested
// expressions and coefficients outside a call stay exactly as the author wrote them.
function literalCalls(expression: string): Call[] {
  const calls: Call[] = []
  for (const match of expression.matchAll(/\b(flightArc|smoothPulse)\s*\(\s*(frame|\(\s*frame\s*\*\s*\d+(?:\.\d+)?\s*(?:[+-]\s*\d+(?:\.\d+)?)?\s*\))\s*,([^()]*)\)/g)) {
    const args = match[3].split(',').map((s) => s.trim())
    if (args.length !== 3 || !args.every((s) => /^[+-]?(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?$/i.test(s) && Number.isFinite(Number(s)))) continue
    const [start, second, third] = args.map(Number)
    const kind = match[1] as Kind
    const end = kind === 'flightArc' ? second : third
    calls.push({ time: match[2], kind, start, end, peak: kind === 'flightArc' ? (start + end) / 2 : second, height: kind === 'flightArc' ? third : 1, from: match.index, to: match.index + match[0].length })
  }
  return calls
}

function WindowFields({ expression, testId, apply, call, append }: Props & { call?: Call; append: boolean }) {
  const { t } = useKitEditor()
  const readOnly = useReadOnly()
  const [kind, setKind] = useState<Kind>(call?.kind ?? 'flightArc')
  const [start, setStart] = useState(call?.start ?? 1)
  const [end, setEnd] = useState(call?.end ?? 25)
  const [peak, setPeak] = useState(call?.peak ?? 13)
  const [height, setHeight] = useState(call?.height ?? 0.25)
  const arc = kind === 'flightArc'
  const ordered = arc ? start < end : start < peak && peak < end
  const time = call?.time ?? 'frame'
  const segment = arc ? `flightArc(${time},${start},${end},${height})` : `smoothPulse(${time},${start},${peak},${end})`
  const next = call ? expression.slice(0, call.from) + segment + expression.slice(call.to) : append ? `(${expression})+${segment}` : segment
  const error = !ordered ? t(arc ? 'motionRangeError' : 'motionPeakError') : new TextEncoder().encode(next).length > 1024 ? t('motionLengthError') : ''
  const field = (name: string, value: number, onCommit: (v: number) => void, step = 1) => (
    <Row label={t(name)}>
      <NumberInput label={t(name)} value={value} step={step} precision={4} onCommit={onCommit} testId={`${testId}-${name}`} />
    </Row>
  )
  return (
    <>
      <Row label={t('motionKind')}>
        <Choice label={t('motionKind')} quiet disabled={readOnly} value={kind} choices={(['flightArc', 'smoothPulse'] as const).map((id) => [id, t(id)] as const)} onChange={setKind} testId={`${testId}-kind`} />
      </Row>
      {time !== 'frame' && <div className="scene-motion-preview">{t('motionTimeSource')} {time}</div>}
      {field('motionStart', start, setStart)}
      {!arc && field('motionPeak', peak, setPeak)}
      {field('motionEnd', end, setEnd)}
      {arc && field('motionHeight', height, setHeight, 0.01)}
      <div className="scene-motion-preview" data-error={error ? true : undefined} aria-live="polite">{error || next}</div>
      <Button size="sm" disabled={readOnly || !!error || next === expression} onClick={() => apply(next)} data-testid={`${testId}-apply`}>{t(call ? 'motionUpdate' : append ? 'motionAdd' : 'motionReplace')}</Button>
    </>
  )
}

export function MotionCurveFields(props: Props) {
  const { t } = useKitEditor()
  const calls = literalCalls(props.expression)
  const [choice, setChoice] = useState(calls.length ? '0' : 'replace')
  const choices: [string, string][] = calls.map((c, i) => [String(i), `${i + 1} · ${t(c.kind)}  ${c.start}–${c.end}`])
  choices.push(['append', t('motionAdd')], ['replace', t('motionReplace')])
  return (
    <details className="scene-motion-fields" data-testid={props.testId}>
      <summary>{t('motionWindow')}</summary>
      <div className="scene-anim-variables">
        <Choice label={t('motionWindow')} value={choice} choices={choices} onChange={setChoice} testId={`${props.testId}-select`} />
        <WindowFields key={choice} {...props} call={calls[Number(choice)]} append={choice === 'append'} />
      </div>
    </details>
  )
}

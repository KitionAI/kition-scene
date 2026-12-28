import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import { CircleDotIcon, KeyframeIcon, KeyframeNextIcon, KeyframePreviousIcon, PauseIcon, PlayIcon, SkipBackIcon, SkipForwardIcon, TrashIcon } from '@kition/tessera/icons/react'
import { IconButton, NumberField, TransportBar, useKitEditor, useReadOnly } from '@kition/base/editor'
import type { AnimationInfo } from './animation'
import { KeyingSetChoice } from './AnimationPanel'
import { FrameRequests, PLAYBACK_EVENT, playback, playbackFrame, type PlaybackRequest } from './playback'
import type { SceneInfo } from './scene'

/** Pixels between the ruler's edges and its first and last frames. */
const INSET = 8

/** Ruler ticks at a step that leaves room for their numbers. */
function tickStep(frames: number, width: number) {
  const steps = [1, 2, 5, 10, 20, 25, 50, 100, 200, 250, 500, 1000, 2500, 5000, 10000]
  return steps.find((step) => (width / frames) * step >= 44) ?? 10000
}

/**
 * The timeline under the viewport: play and pause, stepping through frames and keys, the
 * frame range, inserting and deleting keys on the selection, and a ruler that shows the
 * selection's keys and scrubs. Playback asks the engine for one frame at a time and skips
 * frames it cannot keep up with, as a player does.
 */
export function Timeline({ animation, hasSelection, info }: { animation: AnimationInfo; hasSelection: boolean; info: SceneInfo | null }) {
  const editor = useKitEditor()
  const { t } = editor
  const readOnly = useReadOnly()
  const ruler = useRef<HTMLDivElement>(null)
  const [width, setWidth] = useState(600)
  const [playing, setPlaying] = useState(false)
  const latest = useRef({ animation, editor })
  latest.current = { animation, editor }
  const root = useRef<HTMLDivElement>(null)
  // The frame playback began at: Escape goes back to it.
  const began = useRef<number | null>(null)
  // A manual seek or Escape already chose where to stop. Only a pause restores the displayed frame.
  const stopped = useRef(false)
  // One frame request in flight; a newer request replaces the one waiting. The timeline says while
  // a frame is on its way (tests wait for it to land).
  const [requests] = useState(
    () =>
      new FrameRequests({
        run: (frame) => latest.current.editor.run('frame.set', { frame }),
        shown: () => latest.current.animation.frame,
        seeking: (on) => (on ? root.current?.setAttribute('data-seeking', 'true') : root.current?.removeAttribute('data-seeking')),
      }),
  )
  const seek = (frame: number | null) => {
    // Between ticks this request can be in flight by the time playback cleans up.
    // Queueing a pause then would send the old playhead right after the chosen frame.
    stopped.current = true
    setPlaying(false)
    if (frame != null) requests.goTo(frame)
  }
  const typedFrame = useRef<number | null>(null)

  useEffect(() => {
    const element = ruler.current
    if (!element) return
    const observer = new ResizeObserver(() => setWidth(element.clientWidth || 600))
    observer.observe(element)
    setWidth(element.clientWidth || 600)
    return () => observer.disconnect()
  }, [])

  // A tap of Space plays and pauses; Escape stops and goes back to where playback began.
  useEffect(() => {
    const request = (event: Event) => {
      const kind = (event as CustomEvent<PlaybackRequest>).detail
      if (kind === 'toggle') setPlaying((on) => !on)
      else if (kind === 'stop') seek(began.current)
    }
    playback.beforeNavigate = () => {
      const active = playback.playing && !stopped.current
      if (active) seek(null)
      return requests.takeOrigin(active)
    }
    window.addEventListener(PLAYBACK_EVENT, request)
    return () => {
      playback.beforeNavigate = null
      window.removeEventListener(PLAYBACK_EVENT, request)
    }
    // `seek` keeps one queue for the timeline's life.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [])

  // Cancel the playback tick and queue the pause before the paused controls
  // become interactive. A seek from the field must come after this request.
  useLayoutEffect(() => {
    playback.playing = playing
    if (!playing) return
    began.current = latest.current.animation.frame
    stopped.current = false
    requests.play()
    let handle = 0
    const begin = performance.now()
    const from = latest.current.animation.frame
    const tick = (now: number) => {
      if (!stopped.current && !requests.busy) requests.goTo(playbackFrame(latest.current.animation, from, now - begin))
      handle = requestAnimationFrame(tick)
    }
    handle = requestAnimationFrame(tick)
    return () => {
      cancelAnimationFrame(handle)
      playback.playing = false
      // A frame still on its way, or landed but not drawn yet, would move a pause on past the frame
      // shown when it came (on a heavy scene, by a second or more): the shown frame follows it.
      // A manual seek or Escape has its own destination.
      if (!stopped.current) requests.pause()
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [playing])

  const { start, end, frame, fps } = animation
  const frames = Math.max(1, end - start)
  // The range sits inside an inset, so the first and last keys are not cut off.
  const inner = Math.max(1, width - 2 * INSET)
  const x = (value: number) => INSET + ((value - start) / frames) * inner
  const frameAt = (clientX: number) => {
    const bounds = ruler.current?.getBoundingClientRect()
    if (!bounds) return frame
    return Math.min(end, Math.max(start, Math.round(start + ((clientX - bounds.left - INSET) / inner) * frames)))
  }
  const step = tickStep(frames, inner)
  const ticks: number[] = []
  for (let tick = Math.ceil(start / step) * step; tick <= end; tick += step) ticks.push(tick)
  const keyed = animation.selectedKeyFrames.includes(frame)

  return (
    <div ref={root} className="scene-timeline" data-testid="scene-timeline">
      <div className="scene-timeline-controls">
        {/* A read-only document plays and goes through its frames: no keying, no auto-keying. */}
        {readOnly ? null : (
          <IconButton
            icon={CircleDotIcon}
            label={t('autoKey')}
            className="scene-timeline-autokey"
            aria-pressed={info?.transform.autoKey ?? false}
            data-on={info?.transform.autoKey || undefined}
            disabled={!info}
            onClick={() => void editor.run('transform.set', { autoKey: !info?.transform.autoKey })}
            data-testid="scene-timeline-autokey"
          />
        )}
        <TransportBar
          buttons={[
            { id: 'start', label: t('jumpStart'), icon: SkipBackIcon, onPress: () => void editor.run('frame.start', {}) },
            { id: 'previousKey', label: t('previousKey'), icon: KeyframePreviousIcon, disabled: animation.keyFrames.length === 0, onPress: () => void editor.run('animation.previousKey', {}) },
            { id: 'play', label: `${playing ? t('pause') : t('play')} (Space)`, icon: playing ? PauseIcon : PlayIcon, large: true, onPress: () => setPlaying((on) => !on), testId: 'scene-timeline-play', data: { 'data-playing': playing || undefined } },
            { id: 'nextKey', label: t('nextKey'), icon: KeyframeNextIcon, disabled: animation.keyFrames.length === 0, onPress: () => void editor.run('animation.nextKey', {}) },
            { id: 'end', label: t('jumpEnd'), icon: SkipForwardIcon, onPress: () => void editor.run('frame.end', {}) },
          ]}
        />
        <span className="scene-timeline-field scene-timeline-frame">
          <NumberField
            label={t('frame')} value={frame} step={1} min={-1048574} max={1048574} testId="scene-timeline-frame"
            onChange={(value, final) => final && seek(value)}
            onKeyDown={(event) => {
              // Escape reports the displayed value too, but discards the entry.
              if (event.key === 'Escape') typedFrame.current = null
            }}
            onEntry={({ typing, value }) => {
              // Confirming the displayed number omits onChange. It still ends playback
              // or supersedes a pause that has yet to reach the engine.
              if (!typing && value === frame && typedFrame.current === frame) seek(frame)
              typedFrame.current = typing ? value : null
            }}
          />
        </span>
        {readOnly ? null : (
          <>
            <IconButton
              icon={KeyframeIcon}
              label={`${t('insertKey')} (I)`}
              disabled={!hasSelection}
              onClick={() => void editor.run('animation.insertKey', {})}
              data-testid="scene-timeline-insert"
              data-keyed={keyed || undefined}
            />
            {info ? (
              <span className="scene-timeline-keying">
                <KeyingSetChoice info={info} />
              </span>
            ) : null}
            <IconButton icon={TrashIcon} label={`${t('deleteKey')} (Alt+I)`} disabled={!hasSelection || !keyed} onClick={() => void editor.run('animation.deleteKey', {})} data-testid="scene-timeline-delete" />
          </>
        )}
      </div>
      <div
        ref={ruler}
        className="scene-timeline-ruler"
        data-testid="scene-timeline-ruler"
        onPointerDown={(event) => {
          event.currentTarget.setPointerCapture(event.pointerId)
          seek(frameAt(event.clientX))
        }}
        onPointerMove={(event) => {
          if (event.buttons & 1) seek(frameAt(event.clientX))
        }}
      >
        {ticks.map((tick) => (
          <span key={tick} className="scene-timeline-tick" style={{ left: x(tick) }}>
            {tick}
          </span>
        ))}
        {animation.selectedKeyFrames
          .filter((key) => key >= start && key <= end)
          .map((key) => (
            <span key={key} className="scene-timeline-key" data-current={Math.abs(key - frame) < 1e-4 || undefined} style={{ left: x(key) }} title={`${t('frame')} ${key}`} />
          ))}
        <span className="scene-timeline-playhead" style={{ left: x(Math.min(end, Math.max(start, frame))) }} data-testid="scene-timeline-playhead">
          <span className="scene-timeline-playhead-label">{frame}</span>
        </span>
      </div>
      <div className="scene-timeline-range">
        {/* The frame range is the scene's: a read-only document shows it as text. */}
        {readOnly ? (
          <span className="scene-timeline-range-text kui-muted tabular-nums" data-testid="scene-timeline-range-text">
            {t('start')} {start} · {t('end')} {end}
          </span>
        ) : (
          <>
            <span className="scene-timeline-field">
              <NumberField label={t('start')} value={start} step={1} min={-1048574} max={end} testId="scene-timeline-start" onChange={(value, final) => final && value !== start && void editor.run('frame.range', { start: value })} />
            </span>
            <span className="scene-timeline-field">
              <NumberField label={t('end')} value={end} step={1} min={start} max={1048574} testId="scene-timeline-end" onChange={(value, final) => final && value !== end && void editor.run('frame.range', { end: value })} />
            </span>
          </>
        )}
        <span className="scene-timeline-fps kui-muted">{t('fpsValue', { fps: Math.round(fps * 100) / 100 })}</span>
      </div>
    </div>
  )
}

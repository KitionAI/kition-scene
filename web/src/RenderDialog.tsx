import { useCallback, useEffect, useRef, useState } from 'react'
import { Button, Checkbox, Dialog, NumberField, Segmented, toast, useKitEditor, type HostConnection } from '@kition/base/editor'
import { encodeBase64 } from './TextureSlot'
import { engineManifest, fontAddresses } from './engine'
import { gpuRender, movieFile, type MovieProgress } from './pageRender'
import { MAX_TRACE_WORKERS, TracePool, autoTraceWorkers, traceWorkersAvailable } from './trace/tracePool'

/** How a render is made: the rasterizer at once, or the path tracer a little at a time. */
export type RenderEngine = 'fast' | 'path'

type Cue = { id: number; name: string; data: string; frame: number; gain: number; loop: boolean; offset: number; fadeIn: number; fadeOut: number }
type Picture = { url: string; bytes: Uint8Array }
type Status = {
  state: 'idle' | 'running' | 'done' | 'failed' | 'cancelled'
  fraction: number
  samples: number
  target: number
  message?: string
  /** How long the render took, once done (milliseconds), and the workers that made it (1: the engine's own). */
  elapsed?: number
  workers?: number
  /** Who drew a fast render. */
  by?: 'gpu' | 'engine'
}
type TraceProgress = { samples: number; target: number; fraction: number; done: boolean }

/** The worker time one path tracing step takes, and how often the picture is refreshed. */
const STEP_MS = 60
const PREVIEW_MS = 400

function decodeBase64(text: string) {
  const binary = atob(text)
  const bytes = new Uint8Array(binary.length)
  for (let index = 0; index < binary.length; index += 1) bytes[index] = binary.charCodeAt(index)
  return bytes
}

/**
 * The render dialog: a picture through the scene camera, with the fast rasterizer (shadows and
 * ambient occlusion) or the path tracer (bounced light, soft shadows), which renders in short
 * steps and shows the picture as it clears: split across workers (each with the engine and the
 * scene, see `trace/`) when the machine has the cores, else in the engine's own worker.
 */
export function RenderDialog({
  host,
  base,
  aspect,
  compositing,
  onClose,
}: {
  host: HostConnection
  base: string
  aspect: string | undefined
  /** Whether renders pass through the scene's compositing group; null when it has none. */
  compositing: boolean | null
  onClose: () => void
}) {
  const editor = useKitEditor()
  const { t } = editor
  const [engine, setEngine] = useState<RenderEngine>('fast')
  const [samples, setSamples] = useState(64)
  const [denoise, setDenoise] = useState(true)
  const [workers, setWorkers] = useState(autoTraceWorkers)
  const cueId = useRef(0)
  const [cues, setCues] = useState<Cue[]>([])
  const [picking, setPicking] = useState(false)
  const [movie, setMovie] = useState<MovieProgress | null>(null)
  const exporting = movie !== null
  const [picture, setPicture] = useState<Picture | null>(null)
  const [status, setStatus] = useState<Status>({ state: 'idle', fraction: 0, samples: 0, target: 0 })
  // The render under way; a newer render or closing the dialog stops it.
  const run = useRef(0)
  const movieRun = useRef(0)
  const pool = useRef<TracePool | null>(null)
  const latest = useRef(editor)
  latest.current = editor

  const show = useCallback((bytes: Uint8Array) => {
    const url = URL.createObjectURL(new Blob([new Uint8Array(bytes)], { type: 'image/png' }))
    setPicture((current) => {
      if (current) URL.revokeObjectURL(current.url)
      return { url, bytes }
    })
  }, [])

  const render = useCallback(
    async (how: RenderEngine, count: number, smooth: boolean, split = 1) => {
      const mine = ++run.current
      pool.current?.stop()
      pool.current = null
      const doc = latest.current.session.doc
      if (!doc) return
      const started = performance.now()
      const report = (progress: TraceProgress, used: number) =>
        setStatus({
          state: progress.done ? 'done' : 'running',
          fraction: progress.fraction,
          samples: progress.samples,
          target: progress.target,
          workers: used,
          elapsed: progress.done ? Math.round(performance.now() - started) : undefined,
        })
      setStatus({ state: 'running', fraction: 0, samples: 0, target: how === 'path' ? count : 1 })
      try {
        if (how === 'fast') {
          // The picture File > Export… writes as PNG (file.export's defaults): the GPU draws it as
          // the engine would, or leaves it to the engine.
          let bytes = await gpuRender(doc, 2, () => mine === run.current)
          if (mine !== run.current) return
          const by = bytes ? 'gpu' : 'engine'
          bytes ??= decodeBase64((JSON.parse(await doc.execute('file.export', { format: 'png', samples: 2, scale: 1 })) as { base64: string }).base64)
          if (mine !== run.current) return
          show(bytes)
          setStatus({ state: 'done', fraction: 1, samples: 1, target: 1, elapsed: Math.round(performance.now() - started), by })
          return
        }
        if (split > 1 && traceWorkersAvailable()) {
          try {
            // Workers open the scene as it is now and trace interleaved rows; the engine merges.
            const snapshot = await doc.invoke<Uint8Array>('traceSnapshot')
            await doc.execute('render.trace.start', { samples: count, denoise: smooth, collect: true })
            if (mine !== run.current) return
            const workersPool = new TracePool(split)
            pool.current = workersPool
            const manifest = engineManifest()
            const kitEngine = { base: manifest.base ?? '', module: manifest.module ?? 'kition_scene_kit', documentClass: manifest.documentClass ?? 'SceneDocument', resources: await fontAddresses() }
            let shown = 0
            // The file holds no current frame (it is the person's view state): the workers trace
            // the frame the editor shows, as the engine's own render does.
            const frame = (doc.info.inspected as { animation?: { frame?: unknown } }).animation?.frame
            const options = { samples: count, denoise: smooth, ...(typeof frame === 'number' ? { frame } : {}) }
            await workersPool.run(kitEngine, snapshot, options, PREVIEW_MS, async (sums) => {
              if (mine !== run.current) return
              const progress = JSON.parse(await doc.invoke<string>('traceMerge', sums)) as TraceProgress
              if (mine !== run.current) return
              // The picture first, so "done" never shows beside an older one.
              if (progress.done || performance.now() - shown > PREVIEW_MS) {
                shown = performance.now()
                const bytes = await doc.invoke<Uint8Array>('traceImage')
                if (mine !== run.current) return
                show(bytes)
              }
              report(progress, split)
            })
            return
          } catch (error) {
            if (mine !== run.current) return
            // Workers could not run here: the engine's own tracer renders instead.
            console.warn('trace workers failed; rendering in the engine', error)
            pool.current?.stop()
            pool.current = null
          }
        }
        await doc.execute('render.trace.start', { samples: count, denoise: smooth })
        let shown = 0
        for (;;) {
          if (mine !== run.current) return
          const progress = JSON.parse(await doc.invoke<string>('traceStep', STEP_MS)) as TraceProgress
          if (mine !== run.current) return
          if (progress.done || performance.now() - shown > PREVIEW_MS) {
            shown = performance.now()
            const bytes = await doc.invoke<Uint8Array>('traceImage')
            if (mine !== run.current) return
            show(bytes)
          }
          report(progress, 1)
          if (progress.done) return
        }
      } catch (error) {
        if (mine === run.current) setStatus({ state: 'failed', fraction: 0, samples: 0, target: 0, message: error instanceof Error ? error.message : String(error) })
      }
    },
    [show],
  )

  const cancel = useCallback(() => {
    run.current += 1
    pool.current?.stop()
    pool.current = null
    setStatus((current) => (current.state === 'running' ? { ...current, state: 'cancelled' } : current))
    void latest.current.session.doc?.execute('render.trace.cancel', {}).catch(() => {})
  }, [])

  // A fast render as the dialog opens; nothing keeps running once it closes.
  useEffect(() => {
    void render('fast', 1, false)
    return () => {
      run.current += 1
      pool.current?.stop()
      pool.current = null
      void latest.current.session.doc?.execute('render.trace.cancel', {}).catch(() => {})
    }
  }, [render])
  useEffect(() => () => {
    if (picture) URL.revokeObjectURL(picture.url)
  }, [picture])

  const running = status.state === 'running'
  const addCue = async () => {
    const doc = editor.session.doc
    if (!doc || picking || exporting) return
    setPicking(true)
    try {
      const path = await host.pick('import', ['wav', 'mp3', 'flac', 'aiff', 'aif', 'ogg', 'm4a', 'mp4', 'mov', 'webm'])
      if (!path) return
      const { bytes } = await host.files.read(path)
      if (latest.current.session.doc !== doc) return
      const remaining = cues.reduce((left, cue) => left - cue.data.length, 64 * 1024 * 1024)
      if (Math.ceil(bytes.byteLength / 3) * 4 > remaining) throw new Error(t('movieAudioLimit'))
      const frame = (doc.info.inspected as { animation?: { start?: number } }).animation?.start ?? 1
      const cue = { id: ++cueId.current, name: path.split('/').pop() ?? path, frame, gain: 1, loop: false, offset: 0, fadeIn: 0, fadeOut: 0, data: encodeBase64(new Uint8Array(bytes)) }
      setCues((current) => [...current, cue])
    } catch (error) {
      editor.report(t('movieAudioFailed'), error)
    } finally {
      setPicking(false)
    }
  }
  const changeCue = (id: number, patch: Partial<Pick<Cue, 'frame' | 'gain' | 'loop' | 'offset' | 'fadeIn' | 'fadeOut'>>) =>
    setCues((current) => current.map((cue) => cue.id === id ? { ...cue, ...patch } : cue))
  const saveMovie = async () => {
    const doc = editor.session.doc
    if (!doc || exporting || running) return
    const mine = ++movieRun.current
    setMovie({ drawn: 0, frames: 0 })
    try {
      const audio = cues.map(({ data, name, frame, gain, loop, offset, fadeIn, fadeOut }) => ({ data, name, frame, gain, loop, offset, fadeIn, fadeOut }))
      const wanted = () => mine === movieRun.current
      const file = await movieFile(doc, { format: 'mp4', audio }, (now) => wanted() && setMovie((shown) => shown && now), wanted)
      if (!file) return
      const written = await host.exportFile(`${base}.mp4`, file)
      toast('success', t('exported', { name: written.split('/').pop() ?? written }))
    } catch (error) {
      editor.report(t('exportFailed'), error)
    } finally {
      setMovie(null)
    }
  }
  return (
    <Dialog
      title={t('renderTitle')}
      // Wider than a form's dialog: the picture.
      width="min(960px, calc(92vw - 40px))"
      testId="scene-render-dialog"
      onClose={onClose}
      actions={
        <>
          <Button onClick={onClose}>{t('close')}</Button>
          {running || exporting ? (
            <Button onClick={exporting ? () => void (movieRun.current += 1) : cancel} data-testid="scene-render-cancel">
              {t('cancel')}
            </Button>
          ) : (
            <Button disabled={exporting} onClick={() => void render(engine, samples, denoise, workers)} data-testid="scene-render-start">
              {t('renderAgain')}
            </Button>
          )}
          <Button disabled={running || exporting || picking} onClick={() => void saveMovie()} data-testid="scene-render-movie">
            {t(exporting ? 'renderingMovie' : 'saveMovie')}
            {movie?.frames ? <span className="tabular-nums"> {movie.drawn} / {movie.frames}</span> : null}
          </Button>
          <Button
            variant="primary"
            disabled={!picture || running || exporting}
            onClick={async () => {
              if (!picture) return
              try {
                // Written as an export is (KitCommon CM-F12): beside the document, with the shared notice.
                const written = await host.exportFile(`${base}.png`, picture.bytes)
                toast('success', t('exported', { name: written.split('/').pop() ?? written }))
              } catch (error) {
                editor.report(t('exportFailed'), error)
              }
            }}
            data-testid="scene-render-save"
          >
            {t('saveImage')}
          </Button>
        </>
      }
    >
      <div className="scene-render-options">
        <Segmented
          label={t('renderEngine')}
          value={engine}
          segments={[
            { value: 'fast', label: t('engineFast') },
            { value: 'path', label: t('enginePath') },
          ]}
          onChange={(value) => {
            const next = value as RenderEngine
            setEngine(next)
            void render(next, samples, denoise, workers)
          }}
          testId="scene-render-engine"
        />
        {engine === 'path' ? (
          <>
            <span className="scene-render-samples">
              <NumberField label={t('traceSamples')} value={samples} min={1} max={4096} step={1} onChange={(value, final) => final && setSamples(Math.round(value))} testId="scene-render-samples" />
            </span>
            <span className="scene-render-samples">
              <NumberField
                label={t('traceWorkers')}
                value={workers}
                min={1}
                max={MAX_TRACE_WORKERS}
                step={1}
                onChange={(value, final) => final && setWorkers(Math.max(1, Math.min(MAX_TRACE_WORKERS, Math.round(value))))}
                testId="scene-render-workers"
              />
            </span>
            <Checkbox label={t('denoise')} checked={denoise} onChange={setDenoise} />
          </>
        ) : null}
        {compositing != null ? (
          <Checkbox
            label={t('compositing')}
            checked={compositing}
            disabled={running}
            onChange={(on) => void editor.run('compositor.set', { compositing: on }).then(() => render(engine, samples, denoise, workers))}
            testId="scene-render-compositing"
          />
        ) : null}
      </div>
      <div className="scene-render-options">
        <Button disabled={exporting || picking || cues.length >= 128} onClick={() => void addCue()} data-testid="scene-render-cue">{t('addMovieAudio')}</Button>
        {cues.length > 0 && <span className="kui-muted">{t('movieAudioScope')}</span>}
      </div>
      {cues.length > 0 && (
        <div className="scene-render-cues">
          {cues.map((cue) => (
            <div key={cue.id} className="scene-render-options">
              <span className="scene-render-cue-name" title={cue.name}>{cue.name}</span>
              <NumberField label={t('frame')} value={cue.frame} min={-1048574} max={1048574} step={1} disabled={exporting} onChange={(value, final) => final && changeCue(cue.id, { frame: Math.round(value) })} />
              <NumberField label={t('movieGain')} value={cue.gain} min={0} max={8} step={0.1} disabled={exporting} onChange={(gain, final) => final && changeCue(cue.id, { gain })} />
              <Checkbox label={t('movieLoop')} checked={cue.loop} disabled={exporting} onChange={(loop) => changeCue(cue.id, { loop })} />
              <NumberField label={t('movieOffset')} value={cue.offset} min={0} max={120} step={0.1} disabled={exporting} onChange={(offset, final) => final && changeCue(cue.id, { offset })} />
              <NumberField label={t('movieFadeIn')} value={cue.fadeIn} min={0} max={120} step={0.1} disabled={exporting} onChange={(fadeIn, final) => final && changeCue(cue.id, { fadeIn })} />
              <NumberField label={t('movieFadeOut')} value={cue.fadeOut} min={0} max={120} step={0.1} disabled={exporting} onChange={(fadeOut, final) => final && changeCue(cue.id, { fadeOut })} />
              <Button disabled={exporting} onClick={() => setCues((current) => current.filter((item) => item.id !== cue.id))}>{t('removeMovieAudio')}</Button>
            </div>
          ))}
        </div>
      )}
      <div className="scene-render" style={aspect ? { aspectRatio: aspect } : undefined}>
        {picture ? (
          <img src={picture.url} alt={t('renderTitle')} data-testid="scene-render-image" />
        ) : (
          <span className="kui-muted">{status.state === 'failed' ? `${t('renderFailed')}: ${status.message ?? ''}` : t('rendering')}</span>
        )}
      </div>
      <div
        className="scene-render-progress"
        data-state={status.state}
        data-elapsed-ms={status.elapsed}
        data-workers={status.workers}
        data-by={status.by}
        data-testid="scene-render-progress"
      >
        <div className="scene-render-bar">
          <div style={{ width: `${Math.round(status.fraction * 100)}%` }} />
        </div>
        <span className="tabular-nums">
          {status.state === 'failed'
            ? t('renderFailed')
            : status.state === 'cancelled'
              ? t('renderCancelled')
              : engine === 'path'
                ? t('samplesProgress', { done: status.samples, target: status.target })
                : status.state === 'done'
                  ? t('renderDone')
                  : t('rendering')}
        </span>
      </div>
    </Dialog>
  )
}

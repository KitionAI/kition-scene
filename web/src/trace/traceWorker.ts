/// <reference lib="webworker" />
/**
 * A path tracing worker: loads the kit's engine, opens the scene's bytes, and traces one shard
 * of the render, posting its rows' sums every so often and when they are done. The page stops
 * it by terminating it.
 */
import type { TraceReply, TraceRequest } from './protocol'

/** The worker time one step takes: short, so sums go out close to when they are due. */
const STEP_MS = 40

type ShardDocument = {
  traceShard(json: string): string
  traceStep(budget: number): string
  traceSums(): Uint8Array
  packageFonts(): string
  free(): void
}
type ShardClass = {
  open(name: string, bytes: Uint8Array): ShardDocument
  addPackageFont(file: string, bytes: Uint8Array): number
}
type EngineModule = { default: (init: { module_or_path: URL | WebAssembly.Module }) => Promise<unknown> } & Record<string, unknown>

const scope = self as unknown as DedicatedWorkerGlobalScope

/** Gives the engine the font files the scene's text needs, as the page's engine has them, before anything is traced. */
async function giveFonts(documentClass: ShardClass, doc: ShardDocument, folder: string) {
  for (;;) {
    const files = JSON.parse(doc.packageFonts()) as string[]
    if (!files.length) return
    for (const file of files) {
      // A file that does not load is told as empty, as on the page: its characters show as `?`.
      const response = await fetch(new URL(file, folder)).catch(() => null)
      documentClass.addPackageFont(file, response?.ok ? new Uint8Array(await response.arrayBuffer()) : new Uint8Array(0))
    }
  }
}

function post(reply: TraceReply, transfer: Transferable[] = []) {
  scope.postMessage(reply, transfer)
}

function sendSums(doc: ShardDocument, done: boolean) {
  const sums = doc.traceSums()
  const buffer = sums.buffer.slice(sums.byteOffset, sums.byteOffset + sums.byteLength) as ArrayBuffer
  post({ kind: 'sums', sums: buffer, done }, [buffer])
}

scope.onmessage = async (event: MessageEvent<TraceRequest>) => {
  const { engine, compiled, bytes, shard, previewMs } = event.data
  try {
    const base = new URL(engine.base.endsWith('/') ? engine.base : `${engine.base}/`)
    const module = (await import(/* @vite-ignore */ new URL(`${engine.module}.js`, base).href)) as EngineModule
    await module.default({ module_or_path: compiled ?? new URL(`${engine.module}_bg.wasm`, base) })
    const documentClass = module[engine.documentClass] as ShardClass | undefined
    if (!documentClass) throw new Error(`${engine.module} has no ${engine.documentClass}`)
    const doc = documentClass.open('Scene.kscene', new Uint8Array(bytes))
    await giveFonts(documentClass, doc, engine.fonts)
    doc.traceShard(JSON.stringify(shard))
    let sent = performance.now()
    for (;;) {
      const progress = JSON.parse(doc.traceStep(STEP_MS)) as { done: boolean }
      if (progress.done) {
        sendSums(doc, true)
        break
      }
      if (performance.now() - sent >= previewMs) {
        sendSums(doc, false)
        sent = performance.now()
      }
    }
    doc.free()
  } catch (error) {
    post({ kind: 'failed', message: error instanceof Error ? error.message : String(error) })
  }
}

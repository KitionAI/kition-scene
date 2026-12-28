import { useCallback, useEffect, useMemo, useRef, useState, type KeyboardEvent } from 'react'
import { KitRpcError } from '@kition/base/protocol'
import {
  Button,
  Checkbox,
  Dialog,
  EditorFrame,
  EngineToolRail,
  IconButton,
  KitEditorProvider,
  TextInput,
  commandForShortcut,
  commandIcon,
  isMac,
  commandMenuTabs,
  createKitStrings,
  fileTab,
  toast,
  useEngineTools,
  useKitEditorState,
  useKitSession,
  type CommentAnchor,
  type CommentsOptions,
  type ExportOptions,
  type FrameTab,
  type HostConnection,
  type IconComponent,
  type KitCanvasHandle,
  type KitCommand,
  type KitOwnKey,
  type Phrases,
} from '@kition/base/editor'
import { MoveIcon, RotateCwIcon, ScalingIcon, SearchIcon, SliceIcon, TextCursorInputIcon } from '@kition/tessera/icons/react'
import kitManifest from '../../kit.json'
import { engineManifest } from './engine'
import { CATALOGS } from './strings'
import { DEFAULT_TAB, HOST_FILE_COMMANDS, MENU_ORDER, VIEW_MENUS, describe } from './scene'
import { useSceneLeases } from './sceneLeases'
import { SceneAssets, type AssetRef } from './assets'
import { hostAssetStore, showAssets } from './hostAssets'
import { importModel } from './importFile'
import { leftOutText } from './leftOut'
import { PeersProvider, useScenePresence } from './Presence'
import { SceneViewport } from './Viewport'
import { commentPlace } from './CommentPins'
import { SidePanel } from './SidePanel'
import { Timeline } from './Timeline'
import { GraphEditor } from './GraphEditor'
import { NlaEditor } from './NlaEditor'
import { NodeEditor } from './NodeEditor'
import { animationOf } from './animation'
import { ProportionalControl } from './Proportional'
import { WeightPaintToggle } from './WeightPaint'
import { SculptToggle } from './Sculpt'
import { RenderDialog } from './RenderDialog'
import { UvEditor } from './UvEditor'
import { useSceneViewState, type SceneViewState } from './viewState'
import { TRANSFORM_MODES, toolGesture } from './gesture'
import { modalTransform, type ModalKind, type ModalOperation } from './modal'
import { NO_PICTURE, gpuShown, selectionGestures } from './selection'
import { PointerMenu, pointerPoint, type PointerMenuRow, type PointerMenuState } from './PointerMenu'
import { toggleAdjustLast } from './AdjustLast'
import { ModalKeys, useModalActive } from './ModalUi'
import { RENAME_EVENT } from './SidePanel'
import { FIELD_MENU_EVENT, fieldKey, focusEditor, type FieldMenuDetail } from './NumberBox'
import { playback, requestPlayback, spaceTap } from './playback'
import { runKeyed } from './keying'
import { viewMenuRows, viewNavigator } from './navigator'
import { orientationMenuRows, pivotMenuRows, selectionToCursor, snapMenuRows } from './TransformControls'
import { ViewportHeader } from './ViewportHeader'
import { ADD_MENU, KIND_SUBMENUS, buildRows, contextMenu, frameMenuShown, MODE_LABELS, modeSteps, modesFor, viewerCommand, viewerContext, viewerContextMenu, type MenuContext, type SceneMode } from './menus'
import { PieMenu, type PieState } from './PieMenu'
import { CommandSearch, searchEntries } from './CommandSearch'
import { StatusHints } from './StatusHints'

/** The formats that write the scene's objects (the export dialog's scopes apply to them); png renders through the camera. */
const MODEL_FORMATS = ['glb', 'gltf', 'obj', 'stl', 'fbx', 'usda', 'usdc', 'usdz']
/** The export formats' names, by the kit's string keys. */
const FORMAT_LABELS: Record<string, string> = { glb: 'formatGlb', gltf: 'formatGltf', obj: 'formatObj', stl: 'formatStl', fbx: 'formatFbx', usda: 'formatUsda', usdc: 'formatUsdc', usdz: 'formatUsdz', png: 'formatPng' }
const IMPORT_FORMATS = ['glb', 'gltf', 'obj', 'stl', 'fbx', 'usd', 'usda', 'usdc', 'usdz', 'blend']

/** The keys a transform under way takes, as `modal.key` names them, by the key's code. */
const MODAL_KEYS: Record<string, string> = {
  KeyX: 'x', KeyY: 'y', KeyZ: 'z', KeyC: 'c', KeyG: 'g', KeyR: 'r', KeyS: 's',
  Period: '.', NumpadDecimal: '.', Minus: '-', NumpadSubtract: '-', Slash: '/', NumpadDivide: '/',
  Backspace: 'Backspace', Tab: 'Tab',
}

/** What G, R and S start. */
const MODAL_START: Record<string, ModalKind> = { KeyG: 'move', KeyR: 'rotate', KeyS: 'scale' }

/** Menu rows that start a modal instead of running once with fixed values. */
const MENU_MODALS: Record<string, ModalKind | ModalOperation> = {
  'mesh.extrude': 'extrude',
  'mesh.inset': 'inset',
  'mesh.bevel': 'bevel',
}

/**
 * Menu rows whose commands need values the frame would ask for in a form of raw parameters: the
 * editor puts its own rows at the top of their menus instead, which start the modal (or the
 * rename box), by menu.
 */
const FORM_ROWS: Record<string, Array<{ id: string; label: string; shortcut: string; icon: IconComponent; modal?: ModalKind | ModalOperation }>> = {
  Object: [
    { id: 'object.translate', label: 'Move', shortcut: 'G', icon: MoveIcon, modal: 'move' },
    { id: 'object.rotate', label: 'Rotate', shortcut: 'R', icon: RotateCwIcon, modal: 'rotate' },
    { id: 'object.scale', label: 'Scale', shortcut: 'S', icon: ScalingIcon, modal: 'scale' },
    { id: 'object.rename', label: 'Rename', shortcut: 'F2', icon: TextCursorInputIcon },
  ],
  Mesh: [
    { id: 'mesh.loopCut', label: 'Loop Cut', shortcut: 'Ctrl+R', icon: SliceIcon, modal: 'loopCut' },
    { id: 'mesh.translate', label: 'Move', shortcut: 'G', icon: MoveIcon, modal: 'move' },
    { id: 'mesh.rotate', label: 'Rotate', shortcut: 'R', icon: RotateCwIcon, modal: 'rotate' },
    { id: 'mesh.scale', label: 'Scale', shortcut: 'S', icon: ScalingIcon, modal: 'scale' },
  ],
  Curve: [{ id: 'curve.translate', label: 'Move', shortcut: 'G', icon: MoveIcon, modal: 'move' }],
}
const FORM_ROW_IDS = Object.values(FORM_ROWS).flatMap((rows) => rows.map((row) => row.id))

// Both tools operate on the entire edit mesh, even with a single face selected.
const isMeshDialog = (id: string) => id === 'mesh.bisect' || id === 'mesh.symmetrize'

/** Rows of the editor's own menus (the header's, the right button's, the search) that start a modal. */
const ROW_MODALS: Record<string, ModalKind | ModalOperation> = {
  ...MENU_MODALS,
  ...Object.fromEntries(Object.values(FORM_ROWS).flatMap((rows) => rows.flatMap((row) => (row.modal ? [[row.id, row.modal]] : [])))),
}

/**
 * Commands that need a kind chosen first: the frame's menus offer a row (at the top of the menu)
 * that opens the kinds at the pointer instead of the frame's form of raw parameters. Add Modifier
 * was the Modifier menu's one row: it goes to the Object menu (Object ▸ Modifiers).
 */
const KIND_ROWS: Record<string, string[]> = { Object: ['modifier.add', 'constraint.add', 'animation.setInterpolation'], Curve: ['curve.setHandleType'] }
const KIND_ROW_IDS = Object.values(KIND_ROWS).flat()

/** The key `modal.key` takes for `event`, or null. */
function modalKey(event: Pick<KeyboardEvent, 'code'>) {
  const digit = /^(?:Digit|Numpad)([0-9])$/.exec(event.code)
  return digit ? digit[1] : (MODAL_KEYS[event.code] ?? null)
}

/** A shortcut without a modifier (single keys: X, A, E, Tab), which the frame leaves to the kit. */
function plainShortcut(shortcut: string | null | undefined) {
  return !!shortcut && !shortcut.includes('+') && !/^(Delete|Backspace|PageUp|PageDown|F[0-9]{1,2})$/.test(shortcut)
}

/** What the view's keys read of a key event. */
type NavKey = { code: string; key: string; metaKey: boolean; ctrlKey: boolean; altKey: boolean; shiftKey: boolean; target: EventTarget | null; preventDefault: () => void; stopPropagation: () => void }

/** A key event's keys, for handing on with a modifier left out. */
function pick(event: Pick<NavKey, 'code' | 'key' | 'metaKey' | 'ctrlKey' | 'altKey' | 'shiftKey' | 'target'>) {
  return { code: event.code, key: event.key, metaKey: event.metaKey, ctrlKey: event.ctrlKey, altKey: event.altKey, shiftKey: event.shiftKey, target: event.target }
}

/**
 * Commands the engine declares as reads (session commands, no undo step of their own) that change
 * the scene: a transform's begin (Shift+D's copies at once) and confirm (the transform's step), and
 * Adjust Last Operation. A read-only document's editor refuses them as the SDK refuses the
 * commands that declare a change.
 */
const WRITING_READS = new Set(['modal.begin', 'modal.confirm', 'operation.set'])

/** The tools that work on the mesh being edited, off the rail in other modes. */
const EDIT_TOOLS = ['loopCut', 'knife', 'slide']
const NO_TOOLS: string[] = []

/** Edit mode's operations on the toolbar, under the tools: a press starts the operation as its key does. */
const RAIL_OPERATIONS: Array<{ id: string; label: string; shortcut: string; modal: ModalOperation }> = [
  { id: 'mesh.extrude', label: 'Extrude Region', shortcut: 'E', modal: 'extrude' },
  { id: 'mesh.inset', label: 'Inset Faces', shortcut: 'I', modal: 'inset' },
  { id: 'mesh.bevel', label: 'Bevel', shortcut: 'Ctrl+B', modal: 'bevel' },
  { id: 'mesh.loopCut', label: 'Loop Cut', shortcut: 'Ctrl+R', modal: 'loopCut' },
]

/** The commands that add an object: the editor puts what they add at the 3D cursor. */
const addsObject = (id: string) => id.startsWith('object.add')
/** The keys a Tessera list (the outliner, the bones) moves, opens and renames with on a focused row. */
const LIST_KEYS = new Set(['ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight', 'Home', 'End', 'F2'])

// Only commands that choose a new position. Playback itself sends frame.set.
const FRAME_NAVIGATION = new Set(['frame.start', 'frame.end', 'frame.previous', 'frame.next', 'animation.previousKey', 'animation.nextKey'])

function keyMatches(shortcut: string, event: Pick<KeyboardEvent, 'code' | 'key' | 'metaKey' | 'ctrlKey' | 'altKey' | 'shiftKey'>) {
  if (event.metaKey || event.ctrlKey || event.altKey || event.shiftKey) return false
  if (/^[A-Za-z]$/.test(shortcut)) return event.code === `Key${shortcut.toUpperCase()}`
  // The number row only: the numeric keypad changes the view, not the edit mode's select modes.
  if (/^[0-9]$/.test(shortcut)) return event.code === `Digit${shortcut}`
  // The keypad's point frames the selection; the main keyboard's opens the pivot point menu.
  if (shortcut === '.') return event.code === 'NumpadDecimal'
  return event.key === shortcut
}

export function App({ host, phrase }: { host: HostConnection; phrase: Phrases }) {
  const t = useMemo(() => createKitStrings(CATALOGS, host.init.locale), [host])
  const manifest = useMemo(engineManifest, [])
  // The person's view state: kept with the host after each save, never in the file.
  const viewState = useRef<SceneViewState | null>(null)
  const sessionOptions = useMemo(() => ({ viewState: () => (viewState.current ? { state: viewState.current } : undefined) }), [])
  const engineSession = useKitSession(host, manifest, describe, sessionOptions)
  useSceneViewState(host, engineSession, viewState)
  // Wait for the frame to resolve the command. Arrow keys can also belong to
  // a field, a list or a modal tool, none of which should interrupt playback.
  const session: typeof engineSession = {
    ...engineSession,
    run: (id, ...args) => {
      if (!FRAME_NAVIGATION.has(id)) return engineSession.run(id, ...args)
      const origin = playback.beforeNavigate?.()
      if (origin == null || id === 'frame.start' || id === 'frame.end') return engineSession.run(id, ...args)
      // Keep the restore and the jump together, without painting an intermediate frame.
      // Keyboard shortcuts may already hold the session's input queue.
      const [params, damage, options] = args
      const jump = async () => {
        await engineSession.run('frame.set', { frame: origin }, null, { inOrder: true, refresh: 'none' })
        return engineSession.run(id, params, damage, { ...options, inOrder: true })
      }
      return options?.inOrder ? jump() : engineSession.inOrder(jump)
    },
  }
  // A command refused because there is nothing for it to act on (Show Hidden with nothing hidden,
  // Delete with nothing selected) says so in the status bar, not as an error card.
  const [note, setNote] = useState<{ text: string; serial: number } | null>(null)
  const editorOptions = useMemo(
    () => ({
      report: (title: string, error: unknown) => {
        const message = error instanceof Error ? error.message : String(error)
        const nothing = /^not-allowed: (nothing is hidden|select an object first)/.exec(message)
        if (nothing) {
          setNote({ text: t(nothing[1] === 'nothing is hidden' ? 'nothingHidden' : 'noSelection'), serial: Date.now() })
          return
        }
        toast('error', title, message)
      },
    }),
    [t],
  )
  const { doc, change, state } = session
  const editTarget = state?.mode === 'edit' && state.editing != null ? `object:${state.editing}` : null
  const commandDefaults = (command: KitCommand) => editTarget && isMeshDialog(command.id) ? { id: editTarget } : {}
  const editor = useKitEditorState(session, host, t, 'scene', phrase, commandDefaults, editorOptions)

  // Naming a mesh runs with a temporary selection. Use the editor's own selection
  // for the default target so Bisect cuts through its centre and selects the cut.
  // Keep explicit elements and other targets exactly as entered in the dialog.
  const dialogId = editor.dialog?.command.id
  const runDialog: typeof editor.run = (id, params, options) => {
    if (id === dialogId && editTarget && params?.id === editTarget && params.vertices == null && params.faces == null) {
      const { id: _target, ...operation } = params
      return editor.run(id, operation, options)
    }
    return editor.run(id, params, options)
  }
  const frameEditor = dialogId && isMeshDialog(dialogId) ? { ...editor, run: runDialog } : editor
  useSceneLeases(host, doc, t)
  // The scene's attachments (images, the parts of meshes and hair) in the host's asset store
  // (assets.ts): kept there once, and the engine handed the bytes of those it names and lacks, at
  // open and after every change, and again a few times for what the host did not take or give.
  const [missing, setMissing] = useState<string[]>([])
  const sceneAssets = useMemo(
    () =>
      doc
        ? new SceneAssets(
            hostAssetStore(host),
            {
              assets: async () => JSON.parse(await doc.invoke<string>('assets')) as AssetRef[],
              bytes: (ref) => doc.invoke<Uint8Array>('assetBytes', ref),
              carries: () => doc.invoke<boolean>('carriesAssets'),
              wanted: async () => JSON.parse(await doc.invoke<string>('wantedAssets')) as string[],
              give: (bundle) => doc.invoke<boolean>('addAssets', bundle),
            },
            (news) => {
              // Bytes handed over change what the viewport shows: it draws again.
              if (news.took) void latest.current.editor.session.run('view.state', {}, null, { refresh: 'repaint' }).catch(() => undefined)
              const names = news.missing ? doc.invoke<string>('missingNames').then((json) => JSON.parse(json) as string[]) : Promise.resolve([])
              void names.then((next) => setMissing((before) => (before.join('\n') === next.join('\n') ? before : next)), () => undefined)
            },
          )
        : null,
    [doc, host],
  )
  useEffect(() => (sceneAssets ? showAssets(host, sceneAssets) : undefined), [host, sceneAssets])
  useEffect(() => {
    void sceneAssets?.sync()
  }, [change.revision, sceneAssets])
  useEffect(
    () => () => {
      sceneAssets?.close()
      setMissing([])
    },
    [sceneAssets],
  )
  // What did not come is said for as long as it is not there, with how to get it (closing the
  // notice keeps it closed until something else is missing).
  useEffect(() => {
    if (!missing.length) return
    const id = 'scene-missing-assets'
    toast.warning(t('assetsMissingTitle', { count: missing.length }), {
      id,
      duration: Number.POSITIVE_INFINITY,
      description: t('assetsMissing', { names: missing.slice(0, 3).join(', ') + (missing.length > 3 ? '…' : '') }),
    })
    return () => toast.dismiss(id)
  }, [missing, t])
  // A saved file names its attachments: it is taken once the host keeps them all. A host that
  // keeps none gets a file that carries them.
  useEffect(() => {
    if (!doc || !sceneAssets || host.readOnly) return
    if (!hostAssetStore(host).keeps()) {
      void doc.invoke('savesPackages').catch((error: unknown) => console.warn('[kition-scene] this scene saves without its meshes and images', error))
      return
    }
    const { serialize, saveWithKdmState } = doc
    const notKept = (count: number) => t('assetsNotKept', { count })
    doc.serialize = () => sceneAssets.saved(() => serialize.call(doc), notKept)
    doc.saveWithKdmState = () => sceneAssets.saved(() => saveWithKdmState.call(doc), notKept)
    return () => {
      doc.serialize = serialize
      doc.saveWithKdmState = saveWithKdmState
    }
  }, [doc, host, sceneAssets, t])
  // A read-only document runs none of the reads that change the scene, whoever asks.
  useEffect(() => {
    if (!doc || !host.readOnly) return
    const execute = doc.execute
    doc.execute = async (command, params = {}, ...stated) => {
      if (WRITING_READS.has(command)) {
        throw Object.assign(new KitRpcError(-32000, `\`${command}\` is not allowed: the document is read-only`, { reason: 'read-only', command }), { reason: 'read-only' })
      }
      return execute.call(doc, command, params, ...stated)
    }
    return () => {
      doc.execute = execute
    }
  }, [doc, host])
  const presence = useScenePresence(host, editor, state)
  // A key pressed while the tools were busy (a pointer event in flight) comes back here once they
  // are done: it runs the command or picks the tool it would have, so no key is lost.
  const deferredKey = useRef<(key: string, shift: boolean) => void>(() => {})
  const tools = useEngineTools(session.tool, doc != null, change, { initial: 'select', onDeferredKey: (key, shift) => deferredKey.current(key, shift) })
  const latestTools = useRef(tools)
  latestTools.current = tools
  /**
   * G, R and S (and Shift+D) from the keyboard: the tool active when the key was pressed. The key
   * picks its own tool too (the frame's tool shortcut), for as long as the transform runs; when
   * that ends, by a click, Enter, the right button or Escape, the tool from before comes back, so
   * the next drag on empty space boxes. A press the transform hands to the tool (the
   * key, then a press before anything changed) is the tool's: the key only picked it, and it stays.
   */
  const keyTool = useRef<{ before: string; running: boolean } | null>(null)
  useEffect(
    () =>
      modalTransform.subscribe(() => {
        const remembered = keyTool.current
        if (!remembered) return
        const answer = modalTransform.answer
        if (answer.active && answer.started === 'key') {
          remembered.running = true
          return
        }
        // Still starting: the engine has not answered yet.
        if (modalTransform.active && !answer.active) return
        keyTool.current = null
        // The key began nothing (nothing to transform), or handed its press to the tool: the tool stays.
        if (!remembered.running || (answer.active && answer.started === 'press')) return
        const now = latestTools.current
        if (now.active !== remembered.before) now.select(remembered.before)
      }),
    [],
  )
  const canvas = useRef<KitCanvasHandle>(null)
  // A text's edit mode takes typed text: the tools answer whether they want it once the mode
  // changes, however it changed (Tab, the panel, an agent).
  const shapeMode = state?.mode === 'textEdit' || state?.mode === 'curveEdit' ? state.mode : null
  const refreshTools = tools.refresh
  useEffect(() => {
    if (doc) refreshTools()
  }, [shapeMode, doc, refreshTools])
  const { commands } = editor
  const [rendering, setRendering] = useState(false)
  const [uvOpen, setUvOpen] = useState(false)
  const latest = useRef({ editor, host })
  latest.current = { editor, host }
  const base = (host.init.document.path.split('/').pop() ?? 'Scene').replace(/\.kscene$/i, '')
  // The export dialog (File > Export…, the frame's export button, Mod+Shift+E): the scene's
  // objects, all or the selected ones, for the exchange formats; a PNG renders the camera's view.
  const hasSelection = (state?.selected.length ?? 0) > 0
  const exportOptions = useMemo<ExportOptions>(
    () => ({
      scopes: [
        { id: 'scene', label: t('exportScene'), formats: MODEL_FORMATS },
        {
          id: 'selection',
          label: t('exportSelection'),
          formats: MODEL_FORMATS,
          disabled: !hasSelection,
          params: () => ({ ids: (latest.current.editor.session.state?.selected ?? []).map(String) }),
        },
      ],
      formatLabels: Object.fromEntries(Object.entries(FORMAT_LABELS).map(([format, key]) => [format, t(key)])),
      fields: { scale: { label: t('exportScale') }, samples: { label: t('exportSamples') }, frame: { label: t('exportFrame') } },
    }),
    [hasSelection, t],
  )

  // The development page's flows set the person's selection, view, mode and frame through this:
  // an agent's ai/run keeps an editor state of its own (C3b), so it cannot set the person's.
  useEffect(() => {
    if (!import.meta.env.DEV) return
    const page = window as Window & { kitScene?: { run: (steps: Array<{ command: string; params?: Record<string, unknown> }>) => Promise<void>; state: () => unknown; engine: () => unknown } }
    page.kitScene = {
      run: async (steps) => {
        for (const step of steps) await latest.current.editor.run(step.command, step.params ?? {})
      },
      // The scene as the person's editor shows it now (a number field's preview included).
      state: () => latest.current.editor.session.state,
      // The engine itself, for measuring what its calls cost.
      engine: () => latest.current.editor.session.doc,
    }
    return () => {
      delete page.kitScene
    }
  }, [])

  const renderImage = useCallback(() => setRendering(true), [])

  const importFile = useCallback(async () => {
    const { editor: current, host: connection } = latest.current
    const open = current.session.doc
    try {
      const path = await connection.pick('import', IMPORT_FORMATS)
      if (!path || !open) return
      toast.dismiss('scene-import-left-out')
      await importModel(path, {
        read: async (file) => (await connection.files.read(file)).bytes,
        lend: (name, bytes) => open.lendHandle(name, bytes),
        run: (file) => current.session.run('file.import', { path: file }),
        tooLarge: (files, megabytes) => t('importTooLarge', { files, megabytes }),
        // It stays until the person closes it: what it names is not in the scene to be found.
        leftOut: (what) =>
          toast.warning(t('importLeftOut'), {
            id: 'scene-import-left-out',
            duration: Number.POSITIVE_INFINITY,
            description: typeof what === 'string' ? what : leftOutText(what, t),
          }),
      })
    } catch (error) {
      current.report(t('importFailed'), error)
    }
  }, [t])

  /**
   * Menu rows the editor runs itself: they answer files and pictures, not changes. Export… and
   * Properties… run without parameters, which opens the frame's dialog for them.
   */
  const onCommand = useCallback(
    (id: string) => {
      const modal = MENU_MODALS[id]
      if (modal) {
        modalTransform.begin(modal)
        return
      }
      if (id === 'render.image' || id === 'render.trace.start') void renderImage()
      else if (id === 'file.import') void importFile()
      else if (addsObject(id) && latest.current.editor.session.state?.mode === 'object') {
        // A new object goes where the 3D cursor is (world aligned).
        void latest.current.editor.run(id, { location: latest.current.editor.session.state.transform.cursor })
      } else void latest.current.editor.run(id)
    },
    [importFile, renderImage],
  )

  // The File menu is the shared one (KitCommon CM-S1): Import…, Export…, Properties…; Import asks
  // the host for the file.
  const { byId } = editor
  const tabs = useMemo<FrameTab[]>(() => [fileTab({ byId, host, t }, { onCommand }), ...commandMenuTabs(commands, {
    order: MENU_ORDER,
    exclude: [...HOST_FILE_COMMANDS, 'file.export', 'file.import', ...FORM_ROW_IDS, ...KIND_ROW_IDS],
    before: {
      Edit: [{ label: `${t('searchTitle')}… (F3)`, icon: SearchIcon, testId: 'scene-cmd-search', onSelect: () => latestSearch.current() }],
      ...Object.fromEntries(
        [...new Set([...Object.keys(FORM_ROWS), ...Object.keys(KIND_ROWS)])].map((menu) => [
          menu,
          [
            ...(FORM_ROWS[menu] ?? []).map((row) => ({
              label: `${phrase(row.label)} (${row.shortcut})`,
              icon: row.icon,
              testId: `scene-cmd-${row.id}`,
              onSelect: () => (row.modal ? modalTransform.begin(row.modal) : latestRename.current()),
            })),
            ...(KIND_ROWS[menu] ?? []).map((id) => ({
              label: `${phrase(KIND_SUBMENUS[id].label)}…`,
              icon: commandIcon({ id }),
              testId: `scene-cmd-${id}`,
              onSelect: () => latestKinds.current(id),
            })),
          ],
        ]),
      ),
    },
    phrase,
    view: VIEW_MENUS,
    onCommand,
  })], [byId, commands, host, onCommand, phrase, t])
  // The frame's menus the mode has a use for (the header changes with the mode): Mesh in edit
  // mode, Object in object mode, and so on.
  const activeType = state?.objects.find((object) => object.id === state.active)?.kind ?? null
  const shownKey = `${state?.mode ?? 'object'}|${activeType}`
  const latestShown = useRef(state)
  latestShown.current = state
  const shownTabs = useMemo(
    () => tabs.filter((tab) => frameMenuShown(tab.id, latestShown.current)),
    // The filter reads the mode and the active object's type, which `shownKey` names.
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [tabs, shownKey],
  )

  // Comments (KitCommon CM-C; comments-by-hand-1216): the frame's button and panel over the
  // engine's `comment.*`; the pins are CommentPins.tsx, and a press on one shows its thread beside
  // it. A new thread goes, in this order: on the whole scene when it came from the menu on empty
  // space; on the objects a press chose while a place was asked for; in edit, pose, sculpt and the
  // other modes on the object they edit (its elements, bones or strokes are the object's); on the
  // selected objects (their records' ids); else the field opens without a place, says so, holds its
  // Send and asks for a place: a press on an object puts it there, a press on empty space on the
  // whole scene (a deliberate choice, as the menu on empty space is), Escape cancels (plan 5.2 D5,
  // D9: never a place the person did not point at). Selecting a thread in
  // the panel selects its objects and frames them, or, on the whole scene, frames everything and
  // outlines the viewport.
  // Each object's record, by the object's id: kept with each change, so a new thread's place is
  // known at once (the field is open before a slower answer could come back).
  const records = useRef<{ revision: unknown; map: Map<number, string> }>({ revision: null, map: new Map() })
  const readRecords = useCallback(async () => {
    if (!doc) return records.current.map
    const tags = JSON.parse(await doc.invoke<string>('collaborationPanelIds')) as Record<string, string>
    const map = new Map(Object.entries(tags).flatMap(([record, tag]) => (tag.startsWith('object.') ? [[Number(tag.slice(7)), record] as const] : [])))
    records.current = { revision: change.revision, map }
    return map
  }, [doc, change.revision])
  useEffect(() => {
    void readRecords().catch(() => undefined)
  }, [readRecords])
  // New comment from the menu on empty space: on the whole scene, without asking for a place.
  const commentOnScene = useRef(false)
  const commentOptions = useMemo<CommentsOptions | undefined>(
    () =>
      doc
        ? {
            markerVariant: () => 'pin',
            markers: 'kit',
            revisionKey: change.revision,
            selectionAnchor: () => {
              const info = latestShown.current
              const whole = { page: 'scene', label: t('commentScene') }
              const onScene = commentOnScene.current
              commentOnScene.current = false
              if (onScene) return whole
              const picked = commentPlace.takePicked()
              // A press on empty space while a place was asked for: the whole scene, chosen.
              if (picked && !picked.length) return whole
              const editing = info && info.mode !== 'object' ? (info.editing ?? info.active) : null
              const objects = picked ?? (editing != null ? [editing] : (info?.selected ?? []))
              if (!objects.length) {
                // No place yet: the field says to choose one, and cannot be sent until then.
                commentPlace.set({ hint: t('commentPlace') })
                return { label: t('commentPlaceField') } as CommentAnchor
              }
              commentPlace.set(null)
              const anchor = (map: Map<number, string>) => {
                const ids = objects.flatMap((id) => map.get(id) ?? []).slice(0, 100)
                if (!ids.length) return whole
                const name = info?.objects.find((object) => object.id === objects[0])?.name ?? ''
                return { ids, label: t('commentOn', { name }) }
              }
              const known = records.current.map
              return objects.every((id) => known.has(id)) ? anchor(known) : readRecords().then(anchor)
            },
            onActivate: (thread) => {
              const ids = (thread.anchor as CommentAnchor).ids ?? []
              if (!ids.length) {
                void latest.current.editor.run('view.frameAll', {})
                return
              }
              void readRecords().then(async (map) => {
                const byRecord = new Map([...map].map(([object, record]) => [record, object]))
                const objects = ids.flatMap((id) => byRecord.get(id) ?? [])
                if (!objects.length) return
                await latest.current.editor.run('select.objects', { objects })
                await latest.current.editor.run('view.frameSelected', {})
              })
            },
          }
        : undefined,
    [doc, change.revision, t, readRecords],
  )
  /** New comment from the viewport's menu: on what it was opened on, or on the whole scene from empty space. */
  const newComment = useCallback(
    (onScene: boolean) => {
      commentOnScene.current = onScene
      if (!commentPlace.start()) commentOnScene.current = false
    },
    [],
  )
  const canComment = (host.init.document.comments ? host.init.document.comments.canComment === true : !host.readOnly) && editor.byId.has('comment.add')
  // Single keys (X, A, E, Tab, 1, 3, .) the frame binds only with a modifier.
  // A read-only document's keys run only what a viewer is offered: the rest are left to the frame.
  const viewer = host.readOnly === true
  const plain = useMemo(() => commands.filter((command: KitCommand) => plainShortcut(command.shortcut) && (!viewer || viewerCommand(command))), [commands, viewer])
  const runPlain = (event: Pick<KeyboardEvent, 'code' | 'key' | 'metaKey' | 'ctrlKey' | 'altKey' | 'shiftKey'>) => {
    // A key several commands share (I: inset in edit mode, insert keyframe in object mode) runs the one that can.
    const matching = plain.filter((item) => keyMatches(item.shortcut!, event))
    const command = matching.find((item) => editor.enabled(item.id))
    if (command) {
      void editor.run(command.id, {})
      return true
    }
    // The editor's list of what can run may lag a change made a moment ago (a mode switch, a
    // selection): ask the engine itself before letting the key go.
    const doc = editor.session.doc
    if (!matching.length || !doc) return false
    void doc.disabledCommands().then((disabled) => {
      const ready = matching.find((item) => !disabled.includes(item.id))
      if (ready) void latest.current.editor.run(ready.id, {})
    })
    return true
  }
  deferredKey.current = (key, shift) => {
    // A key held back while a pointer event was on its way, and the gesture still under way.
    if (toolGesture.held) return
    const wanted = (shift ? `Shift+${key}` : key).toLowerCase()
    const matching = commands.filter((item: KitCommand) => item.shortcut?.toLowerCase() === wanted && (!viewer || viewerCommand(item)))
    const command = matching.find((item: KitCommand) => editor.enabled(item.id))
    if (command) {
      void editor.run(command.id, {})
      return
    }
    // As for keys pressed now: the engine says which can run when the editor's list lags.
    const doc = editor.session.doc
    if (matching.length && doc) {
      void doc.disabledCommands().then((disabled) => {
        const ready = matching.find((item: KitCommand) => !disabled.includes(item.id))
        if (ready) void latest.current.editor.run(ready.id, {})
      })
      return
    }
    const tool = tools.toolForKey(key, shift)
    if (tool) tools.select(tool)
  }
  /** A key one of the editor's single-key shortcuts or Delete answers, enabled or not. */
  const editorKey = (event: Pick<KeyboardEvent, 'code' | 'key' | 'metaKey' | 'ctrlKey' | 'altKey' | 'shiftKey'>) => {
    const plainKey = !event.metaKey && !event.ctrlKey && !event.altKey && !event.shiftKey
    return (plainKey && (event.key === 'Delete' || event.key === 'Backspace')) || plain.some((item) => keyMatches(item.shortcut!, event))
  }
  /**
   * A Ctrl/Cmd shortcut whose command the editor's list says cannot run: that list follows a
   * change a moment later (one more call to the engine), and the frame drops such a key, so a
   * Ctrl+Z right after the first change (a menu's row) undid nothing. The engine itself says
   * whether it can run. Answers whether the key was taken.
   */
  const laggingShortcut = (event: KeyboardEvent<HTMLDivElement>) => {
    if (!(event.metaKey || event.ctrlKey)) return false
    const command = commandForShortcut(commands, event)
    const doc = editor.session.doc
    if (!command || !doc || editor.enabled(command.id) || (viewer && !viewerCommand(command))) return false
    void doc.disabledCommands().then((disabled) => {
      if (!disabled.includes(command.id)) void latest.current.editor.run(command.id, {})
    })
    return true
  }
  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.target instanceof HTMLInputElement || event.target instanceof HTMLTextAreaElement || event.target instanceof HTMLSelectElement) return false
    if (laggingShortcut(event)) return true
    // Delete and Backspace delete the selection from a panel too (an outliner row keeps the focus
    // after a click); on the viewport the active tool takes them first.
    const plainKey = !event.metaKey && !event.ctrlKey && !event.altKey && !event.shiftKey
    const deletes = plainKey && (event.key === 'Delete' || event.key === 'Backspace') && editor.enabled('edit.delete')
    if (deletes) void editor.run('edit.delete', {})
    // Backspace outside a text field is the editor's (a delete, or nothing in a viewer), never the
    // browser's Back: WebKit goes back on it, and the editor's frame with it.
    else if (!runPlain(event)) return plainKey && event.key === 'Backspace'
    return true
  }
  // A key pressed while nothing in the editor has the focus (it fell to the page): the editor's
  // single-key shortcuts still answer, and the editor takes the focus.
  const latestPlain = useRef(runPlain)
  latestPlain.current = runPlain
  useEffect(() => {
    const keyDown = (event: globalThis.KeyboardEvent) => {
      if (event.target !== document.body && event.target !== document.documentElement) return
      if (toolGesture.held || modalTransform.active) return
      if (fieldKey(event)) return
      if (latestNavigation.current(event)) {
        document.querySelector<HTMLElement>('.kui-app')?.focus({ preventScroll: true })
        return
      }
      if (MODAL_START[event.code] || event.code === 'KeyD') {
        latestStart.current(event)
        document.querySelector<HTMLElement>('.kui-app')?.focus({ preventScroll: true })
        return
      }
      if (!latestPlain.current(event)) {
        // Nor does Backspace on the page go Back (WebKit's), taking the editor away.
        if (event.key === 'Backspace' && !event.metaKey && !event.ctrlKey && !event.altKey) event.preventDefault()
        return
      }
      event.preventDefault()
      document.querySelector<HTMLElement>('.kui-app')?.focus({ preventScroll: true })
    }
    window.addEventListener('keydown', keyDown)
    return () => window.removeEventListener('keydown', keyDown)
  }, [])
  // F12 renders (the engine's command answers the picture).
  const frameKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    // A menu at the pointer, the pie and the search take the keys (the arrows, Enter, Escape).
    if (popup || pie || searching) return
    // A transform under way (or a transform tool's press) takes the keys: Escape cancels it,
    // Enter confirms it, axis letters, digits and the rest go to it, and no shortcut runs.
    if (modalTransform.active || (toolGesture.held && toolGesture.transform)) {
      modalKeyDown(event)
      return
    }
    // While the left button holds a tool's gesture on the viewport (a box), keys run no
    // shortcut: X there deleted the object being moved. Escape still cancels the gesture.
    if (toolGesture.held && !['Escape', 'Shift', 'Control', 'Alt', 'Meta'].includes(event.key)) {
      event.preventDefault()
      event.stopPropagation()
      return
    }
    const typing = event.target instanceof HTMLInputElement || event.target instanceof HTMLTextAreaElement || event.target instanceof HTMLSelectElement
    // Over a number field: Backspace resets it, Ctrl/Cmd+C and V copy and paste its value.
    if (!typing && state?.mode !== 'textEdit' && fieldKey(event)) return
    // A text's edit mode types spaces.
    if (!typing && state?.mode !== 'textEdit' && playbackKey(event)) return
    if (!typing && keyingKey(event)) return
    if (!typing && selectKey(event)) return
    if (!typing && navigationKey(event)) return
    if (!typing && transformKey(event)) return
    if (!typing && startKey(event)) return
    if (!typing && editKey(event)) return
    if (!typing && chromeKey(event)) return
    if (event.key === 'F2' && !event.metaKey && !event.ctrlKey && !event.altKey && !event.shiftKey && !typing) {
      event.preventDefault()
      event.stopPropagation()
      renameActive()
      return
    }
    if (event.key === 'F12' && !event.metaKey && !event.ctrlKey) {
      event.preventDefault()
      event.stopPropagation()
      if (editor.enabled('render.image')) void renderImage()
      return
    }
    // A key for the editor pressed on a panel's button or a list's row (an outliner row keeps the
    // focus after a click) gives the editor the keyboard first, whoever runs it: the engine's tools
    // hold a key while a pointer event is under way and run it afterwards. The button may go away
    // with the mode (disabled in edit mode) or with what it showed (a deleted object's row), and the
    // focus would fall to the page, where Cmd+S and Cmd+Z reach nothing. The keys a list moves and
    // opens with (the arrows, Home, End, Enter) stay on its row.
    const target = event.target
    const listRow = target instanceof HTMLElement && target.classList.contains('kui-list-row')
    if ((target instanceof HTMLButtonElement || (listRow && !LIST_KEYS.has(event.key))) && event.key !== ' ' && event.key !== 'Enter' && editorKey(event)) {
      event.currentTarget.querySelector<HTMLElement>('.kui-app')?.focus({ preventScroll: true })
    }
    // A checkbox or radio keeps the focus after a click, and the frame takes any input for a
    // text field; single-key shortcuts still answer there, and the editor takes the focus back.
    if (target instanceof HTMLInputElement && (target.type === 'checkbox' || target.type === 'radio') && runPlain(event)) {
      event.preventDefault()
      event.stopPropagation()
      event.currentTarget.querySelector<HTMLElement>('.kui-app')?.focus({ preventScroll: true })
    }
  }

  /** A key during a transform. */
  const modalKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const step = event.ctrlKey || event.metaKey
    if (['Shift', 'Control', 'Meta'].includes(event.key)) {
      modalTransform.modifiers(event.shiftKey, step)
      return
    }
    // Alt lets the view's own keys and buttons through (navigation): Alt with the keypad,
    // Home or `.` navigates.
    if (event.key === 'Alt') return
    if (event.altKey && !step && !event.shiftKey && navigationKey({ ...pick(event), altKey: /^Digit/.test(event.code), preventDefault: () => event.preventDefault(), stopPropagation: () => event.stopPropagation() })) return
    // Cmd/Ctrl shortcuts (Undo, Save) still run: Undo ends the transform first, then undoes.
    if (step && event.code !== 'Tab') return
    event.preventDefault()
    event.stopPropagation()
    if (event.key === 'Escape') modalTransform.cancel()
    else if (event.key === 'Enter') modalTransform.confirm()
    else {
      const key = event.altKey || (step && event.code !== 'Tab') ? null : modalKey(event)
      if (key) modalTransform.key(key, event.shiftKey, step)
    }
  }
  const frameKeyUp = (event: KeyboardEvent<HTMLDivElement>) => {
    if (modalTransform.active && ['Shift', 'Control', 'Meta'].includes(event.key)) modalTransform.modifiers(event.shiftKey, event.ctrlKey || event.metaKey)
    const typing = event.target instanceof HTMLInputElement || event.target instanceof HTMLTextAreaElement || event.target instanceof HTMLSelectElement
    if (event.code === 'Space' && !typing && state?.mode !== 'textEdit') {
      // No click on a focused button. A tap plays or pauses; a hold was the frame's hand tool.
      event.preventDefault()
      if (spaceTap.keyUp(event.timeStamp)) requestPlayback('toggle')
    }
  }
  /**
   * Space and Escape for playback: a short tap of Space (no pointer press while it is down) plays
   * or pauses; the frame still gets the key for its hold-to-pan hand. Escape during playback stops
   * it at the frame it began at. Answers whether the key was taken.
   */
  const playbackKey = (event: KeyboardEvent<HTMLDivElement>) => {
    const plainKey = !event.metaKey && !event.ctrlKey && !event.altKey && !event.shiftKey
    if (event.code === 'Space' && plainKey) {
      // No scrolling and no click on a focused button; the frame's own listener still hears it.
      event.preventDefault()
      spaceTap.keyDown(event.repeat, event.timeStamp)
      return true
    }
    if (event.key === 'Escape' && plainKey && playback.playing) {
      event.preventDefault()
      event.stopPropagation()
      requestPlayback('stop')
      return true
    }
    return false
  }
  /**
   * K in object mode: the keying sets at the pointer (Insert Keyframe with a keying set); in edit
   * mode K stays the knife. Answers whether the key was taken.
   */
  const keyingKey = (event: KeyboardEvent<HTMLDivElement>) => {
    const plainKey = !event.metaKey && !event.ctrlKey && !event.altKey && !event.shiftKey
    if (event.code !== 'KeyK' || !plainKey || host.readOnly || state?.mode !== 'object' || !state.selected.length) return false
    event.preventDefault()
    event.stopPropagation()
    const { builtins, sets } = state.animation.keyingSets
    const key = (name: string) => () => void editor.run('animation.insertKey', { keyingSet: name }).finally(() => focusEditor())
    openMenu(t('keyingMenu'), 'scene-keying-menu', [
      ...builtins.map((name): PointerMenuRow => ({ id: `ks-${name}`, label: t(`ks_${name}`), onSelect: key(name) })),
      ...(sets.length ? ['separator' as const] : []),
      ...sets.map((set, index): PointerMenuRow => ({ id: `set-${index}`, label: set.name, onSelect: key(set.name) })),
    ])
    return true
  }
  /**
   * The keys that start a transform where the pointer is: G, R and S (the tool they pick is
   * still picked), Shift+D (copies, then moves them); and Alt+G, Alt+R, Alt+S clear the
   * location, rotation and scale. Answers whether the key was taken whole.
   */
  const startKey = (event: Pick<KeyboardEvent, 'code' | 'key' | 'metaKey' | 'ctrlKey' | 'altKey' | 'shiftKey' | 'preventDefault' | 'stopPropagation'>) => {
    const mode = state?.mode ?? 'object'
    if (host.readOnly || !TRANSFORM_MODES.includes(mode) || event.metaKey || event.ctrlKey) return false
    const kind = MODAL_START[event.code]
    if (kind && !event.altKey && !event.shiftKey) {
      if (!modalTransform.active) keyTool.current = { before: tools.active, running: false }
      modalTransform.begin(kind)
      return false
    }
    if (event.code === 'KeyD' && event.shiftKey && !event.altKey && (mode === 'object' || mode === 'edit')) {
      event.preventDefault()
      event.stopPropagation()
      if (!modalTransform.active) keyTool.current = { before: tools.active, running: false }
      modalTransform.begin('move', { duplicate: true })
      return true
    }
    if (kind && event.altKey && !event.shiftKey && mode === 'object' && editor.enabled('object.transform') && (state?.selected.length ?? 0) > 0) {
      event.preventDefault()
      event.stopPropagation()
      const cleared = kind === 'move' ? { location: [0, 0, 0] } : kind === 'rotate' ? { rotation: [0, 0, 0] } : { scale: [1, 1, 1] }
      // With auto-keying on, the cleared property is keyed in the same step.
      void runKeyed(editor, state?.transform.autoKey ?? false, 'object.transform', cleared, state?.selected ?? [], Object.keys(cleared))
      return true
    }
    return false
  }
  const latestStart = useRef(startKey)
  latestStart.current = startKey

  /**
   * The view's keys (the keypad, Alt+1 / 3 / 7, Home, `.`, Ctrl/Cmd+= and −) in every mode, and
   * `` ` ``, which opens the View menu at the pointer. Not in the node editor, which has its own.
   */
  const navigationKey = (event: NavKey) => {
    if (event.target instanceof Element && event.target.closest('.scene-nodes')) return false
    const plainKey = !event.metaKey && !event.ctrlKey && !event.altKey && !event.shiftKey
    if (plainKey && event.code === 'Backquote') {
      event.preventDefault()
      event.stopPropagation()
      openMenu(t('menuView'), 'scene-view-menu', viewMenuRows(t))
      return true
    }
    if (!viewNavigator.key(event)) return false
    event.preventDefault()
    event.stopPropagation()
    return true
  }
  const latestNavigation = useRef(navigationKey)
  latestNavigation.current = navigationKey

  /**
   * The 3D cursor's and the transform settings' keys: `.` the pivot point menu, `,` the
   * orientation menu, Shift+Tab snapping on or off, Shift+S the Snap menu (the cursor to the
   * origin, the selection or the active object; the selection to the cursor), Shift+C the cursor
   * back at the origin and everything framed. Answers whether the key was taken.
   */
  const transformKey = (event: Pick<KeyboardEvent, 'code' | 'key' | 'metaKey' | 'ctrlKey' | 'altKey' | 'shiftKey' | 'preventDefault' | 'stopPropagation' | 'target'>) => {
    if (!state || viewer || event.metaKey || event.ctrlKey || event.altKey) return false
    if (event.target instanceof Element && event.target.closest('.scene-nodes')) return false
    const take = () => {
      event.preventDefault()
      event.stopPropagation()
      return true
    }
    const run = (id: string, params: Record<string, unknown>) => editor.run(id, params)
    const transforms = TRANSFORM_MODES.includes(state.mode)
    if (!event.shiftKey && event.code === 'Period' && transforms) {
      openMenu(t('pivotPoint'), 'scene-pivot-menu', pivotMenuRows(state, t, run))
      return take()
    }
    if (!event.shiftKey && event.code === 'Comma' && transforms) {
      openMenu(t('orientation'), 'scene-orientation-menu', orientationMenuRows(state, t, run))
      return take()
    }
    if (event.shiftKey && event.code === 'Tab') {
      void run('transform.set', { snap: !state.transform.snap })
      return take()
    }
    if (event.shiftKey && event.code === 'KeyS' && transforms) {
      openMenu(t('menuSnap'), 'scene-snap-menu', snapMenuRows(state, t, run))
      return take()
    }
    if (event.shiftKey && event.code === 'KeyC') {
      void run('cursor.reset', {}).then(() => viewNavigator.hooks?.command('view.frameAll', true))
      return take()
    }
    return false
  }

  /** When A was last pressed: a second A soon after deselects everything (double A). */
  const lastA = useRef(0)
  /**
   * A selection command, which owes the software picture nothing while the GPU viewport shows
   * (it is drawn when something asks for it).
   */
  const runSelect = (id: string, params: Record<string, unknown> = {}) =>
    editor.session.run(id, params, gpuShown.on ? NO_PICTURE : null).catch((error) => editor.report(phrase('Select'), error))
  /** The viewport's last pointer position (document pixels), for keys that act under it. */
  const pointerNow = () => modalTransform.pointer
  /** B: the next drag is a box whatever the tool, and the tool comes back after it. */
  const boxOnce = () => {
    const now = tools.active
    selectionGestures.boxOnce = { restore: now !== 'select' ? now : null }
    if (now !== 'select') tools.select('select')
  }
  /** C: paint the selection with a circle until the right button, Escape or Enter. */
  const circleOnce = () => {
    selectionGestures.startCircle(window.devicePixelRatio || 1)
    const at = pointerNow()
    if (at && selectionGestures.circle) {
      selectionGestures.circle = { ...selectionGestures.circle, at }
      selectionGestures.emit()
    }
  }
  /** Shift+H: hides every visible object that is not selected (one Hide step). */
  const hideUnselected = () => {
    const shown = latest.current.editor.session.state
    if (!shown || shown.mode !== 'object') return
    const others = shown.objects.filter((object) => !object.hidden && !shown.selected.includes(object.id)).map((object) => object.id)
    if (others.length) void editor.run('object.hide', { objects: others })
  }
  /**
   * The selection's keys in object and edit mode: A (twice quickly: none), Ctrl/Cmd+I inverts,
   * B a box, C a circle, Alt+Z X-ray, Shift+H hides the unselected; edit mode's L the part under
   * the pointer (Shift+L takes it out), Ctrl/Cmd+L the parts the selection touches, Ctrl/Cmd+keypad
   * + and − more and less. Escape and Enter end the circle. Answers whether the key was taken.
   */
  const selectKey = (event: Pick<KeyboardEvent, 'code' | 'key' | 'metaKey' | 'ctrlKey' | 'altKey' | 'shiftKey' | 'repeat' | 'preventDefault' | 'stopPropagation' | 'target'>) => {
    const take = () => {
      event.preventDefault()
      event.stopPropagation()
      return true
    }
    if (selectionGestures.circle && (event.key === 'Escape' || event.key === 'Enter')) {
      selectionGestures.endCircle()
      return take()
    }
    const mode = state?.mode
    if (!state || (mode !== 'object' && mode !== 'edit')) return false
    if (event.target instanceof Element && event.target.closest('.scene-nodes')) return false
    const command = event.metaKey || event.ctrlKey
    const plainKey = !command && !event.altKey && !event.shiftKey
    if (event.code === 'KeyZ' && event.altKey && !command && !event.shiftKey) {
      void runSelect('view.toggleXray')
      return take()
    }
    if (event.code === 'KeyI' && command && !event.altKey && !event.shiftKey) {
      void runSelect('edit.selectAll', { action: 'invert' })
      return take()
    }
    if (event.code === 'KeyA' && plainKey) {
      if (event.repeat) return take()
      const now = performance.now()
      const twice = now - lastA.current < 400
      lastA.current = twice ? 0 : now
      void runSelect('edit.selectAll', { action: twice ? 'deselect' : 'select' })
      return take()
    }
    if (event.code === 'KeyB' && plainKey) {
      boxOnce()
      return take()
    }
    if (event.code === 'KeyC' && plainKey) {
      circleOnce()
      return take()
    }
    if (event.code === 'KeyH' && event.shiftKey && !command && !event.altKey && mode === 'object' && !host.readOnly) {
      hideUnselected()
      return take()
    }
    if (mode !== 'edit') return false
    if (event.code === 'KeyL' && !event.altKey) {
      if (command && !event.shiftKey) {
        void runSelect('select.linked')
        return take()
      }
      if (command) return false
      const at = pointerNow()
      if (at) void runSelect('select.linked', { position: at, ...(event.shiftKey ? { deselect: true } : {}) })
      return take()
    }
    if (command && !event.altKey && (event.code === 'NumpadAdd' || event.code === 'NumpadSubtract')) {
      void runSelect(event.code === 'NumpadAdd' ? 'select.more' : 'select.less')
      return take()
    }
    return false
  }

  // A menu at the pointer (X, Delete, M, P in a mesh's edit mode).
  const [popup, setPopup] = useState<PointerMenuState | null>(null)
  // A number field's right button: Copy, Paste, Reset to Default, Insert Keyframe.
  useEffect(() => {
    const open = (event: Event) => {
      const { at, actions } = (event as CustomEvent<FieldMenuDetail>).detail
      const command = isMac() ? 'Cmd' : 'Ctrl'
      const rows: PointerMenuRow[] = [{ id: 'copy', label: t('fieldCopy'), shortcut: `${command}+C`, onSelect: () => actions.copy() }]
      // A read-only document's field is only copied.
      if (!host.readOnly) {
        rows.push(
          { id: 'paste', label: t('fieldPaste'), shortcut: `${command}+V`, disabled: !actions.paste, onSelect: () => actions.paste?.() },
          { id: 'reset', label: t('fieldReset'), shortcut: 'Backspace', disabled: !actions.reset, onSelect: () => actions.reset?.() },
        )
      }
      if (actions.insertKey && !host.readOnly) rows.push('separator', { id: 'insertKey', label: t('fieldInsertKey'), onSelect: () => actions.insertKey?.() })
      setPopup({ at, title: actions.label, testId: 'scene-field-menu', rows })
    }
    window.addEventListener(FIELD_MENU_EVENT, open)
    return () => window.removeEventListener(FIELD_MENU_EVENT, open)
  }, [t, host])
  const openMenu = (title: string, testId: string, rows: PointerMenuRow[]) => {
    const viewport = document.querySelector('[data-testid="scene-viewport"]')
    setPopup({ at: pointerPoint(viewport), title, testId, rows })
  }
  // Every row is offered: the editor's list of what can run may lag a selection made a moment
  // ago, and a command that cannot run says why.
  const commandRow = (id: string, label: string): PointerMenuRow => ({ id, label, onSelect: () => void editor.run(id, {}).finally(() => focusEditor()) })
  /**
   * Edit mode's keys: E extrudes and moves, I insets, Ctrl/Cmd+B bevels, Ctrl/Cmd+R loop cuts (all
   * sized by the pointer, as modals); X and Delete open the Delete menu, M the Merge menu, P the
   * Separate menu. F9 opens Adjust Last Operation's fields in any mode. Ctrl/Cmd+R never reloads
   * the page. Answers whether the key was taken.
   */
  const editKey = (event: Pick<KeyboardEvent, 'code' | 'key' | 'metaKey' | 'ctrlKey' | 'altKey' | 'shiftKey' | 'preventDefault' | 'stopPropagation'>) => {
    const take = () => {
      event.preventDefault()
      event.stopPropagation()
      return true
    }
    const command = event.metaKey || event.ctrlKey
    if (event.key === 'F9' && !command && !event.altKey && !event.shiftKey) {
      if (!viewer) toggleAdjustLast()
      return take()
    }
    const edit = state?.mode === 'edit' && !host.readOnly
    if (event.code === 'KeyR' && command && !event.altKey && !event.shiftKey) {
      if (edit) modalTransform.begin('loopCut')
      return take()
    }
    if (!edit || event.altKey) return false
    if (command && !event.shiftKey && event.code === 'KeyB') {
      modalTransform.begin('bevel')
      return take()
    }
    if (command || event.shiftKey) return false
    switch (event.code) {
      case 'KeyE':
        modalTransform.begin('extrude')
        return take()
      case 'KeyI':
        modalTransform.begin('inset')
        return take()
      case 'KeyX':
      case 'Delete':
        openMenu(t('menuDelete'), 'scene-delete-menu', [
          commandRow('mesh.deleteVertices', t('deleteVertices')),
          commandRow('mesh.deleteFaces', t('deleteFaces')),
          'separator',
          commandRow('mesh.dissolveVertices', t('dissolveVertices')),
          commandRow('mesh.dissolveEdges', t('dissolveEdges')),
          commandRow('mesh.dissolveFaces', t('dissolveFaces')),
        ])
        return take()
      case 'KeyM':
        openMenu(t('menuMerge'), 'scene-merge-menu', [commandRow('mesh.merge', t('mergeAtCenter'))])
        return take()
      case 'KeyP':
        openMenu(t('menuSeparate'), 'scene-separate-menu', [commandRow('mesh.separate', t('separateSelection'))])
        return take()
      default:
        return false
    }
  }
  // ------------------------------------------------------------ the editor's own menus

  const commandMap = useMemo(() => new Map(commands.map((command: KitCommand) => [command.id, command])), [commands])
  const [railShown, setRailShown] = useState(true)
  const [panelsShown, setPanelsShown] = useState(true)
  const [pie, setPie] = useState<PieState | null>(null)
  const [searching, setSearching] = useState(false)
  const latestSearch = useRef<() => void>(() => {})
  latestSearch.current = () => setSearching(true)
  /** A menu row of the editor's own menus: a modal for the operations sized by the pointer, else the command. */
  const runMenuCommand = (id: string, params?: Record<string, unknown>) => {
    const current = latest.current.editor
    const modal = params ? undefined : ROW_MODALS[id]
    if (modal) {
      modalTransform.begin(modal)
      return
    }
    if (id === 'object.rename' && !params) {
      latestRename.current()
      return
    }
    if (id === 'render.image' && !params) {
      renderImage()
      return
    }
    // Use the frame menu's dialog or picker. An empty parameter object would
    // make F3 and the viewport menu apply a default cut or mirror immediately.
    if (params === undefined && (id === 'file.export' || id === 'file.import' || isMeshDialog(id))) {
      onCommand(id)
      return
    }
    const shown = current.session.state
    const values = addsObject(id) && shown?.mode === 'object' ? { location: shown.transform.cursor, ...params } : (params ?? {})
    void current.run(id, values).finally(() => focusEditor())
  }
  /** The kinds a command needs chosen first, at the pointer (from a frame menu's row). */
  const latestKinds = useRef<(id: string) => void>(() => {})
  latestKinds.current = (id) => {
    const kinds = KIND_SUBMENUS[id]
    if (kinds) openMenu(phrase(kinds.label), 'scene-kind-menu', buildRows(kinds.items, menuContext))
  }
  /** Switches to `to` from the mode the editor is in (through object mode). */
  const switchMode = (to: SceneMode) => {
    const from = latest.current.editor.session.state?.mode ?? 'object'
    void (async () => {
      for (const [id, params] of modeSteps(from, to)) await latest.current.editor.run(id, params)
    })().finally(() => focusEditor())
  }
  /** Link Materials: the active object's material on every other selected object (one Assign Material step). */
  const linkMaterials = () => {
    const shown = latest.current.editor.session.state
    const active = shown?.objects.find((object) => object.id === shown.active)
    const others = shown ? shown.selected.filter((id) => id !== shown.active) : []
    if (!shown || !active || active.material == null || !others.length) {
      setNote({ text: t(active && active.material == null ? 'noMaterialToLink' : 'selectTwo'), serial: Date.now() })
      return
    }
    void editor.run('material.assign', { material: active.material, objects: others })
  }
  /** Ctrl+P's menu (Set Parent To): the active object becomes the parent of the other selected ones. */
  const parentMenu = () => {
    const shown = latest.current.editor.session.state
    if (!shown || shown.mode !== 'object' || shown.selected.filter((id) => id !== shown.active).length === 0 || shown.active == null) {
      setNote({ text: t('selectTwo'), serial: Date.now() })
      return
    }
    openMenu(t('setParentTo'), 'scene-parent-menu', [
      { id: 'parent-object', label: t('parentObject'), onSelect: () => void editor.run('object.parent', {}).finally(() => focusEditor()) },
      { id: 'parent-keep', label: t('parentKeepTransform'), onSelect: () => void editor.run('object.parent', {}).finally(() => focusEditor()) },
    ])
  }
  const runSet = (id: string, params: Record<string, unknown>) => editor.run(id, params)
  const actions: Record<string, () => void> = {
    toggleToolbar: () => setRailShown((shown) => !shown),
    toggleSidebar: () => setPanelsShown((shown) => !shown),
    adjustLast: () => toggleAdjustLast(),
    alignCamera: () => viewNavigator.hooks?.alignCamera(),
    centerCursor: () => void editor.run('cursor.reset', {}).then(() => viewNavigator.hooks?.command('view.frameAll', true)),
    search: () => setSearching(true),
    duplicate: () => modalTransform.begin('move', { duplicate: true }),
    clearLocation: () => void editor.run('object.transform', { location: [0, 0, 0] }),
    clearRotation: () => void editor.run('object.transform', { rotation: [0, 0, 0] }),
    clearScale: () => void editor.run('object.transform', { scale: [1, 1, 1] }),
    parentMenu,
    linkMaterials,
    rename: () => latestRename.current(),
    edgeSlide: () => tools.select('slide'),
    render: () => renderImage(),
    cursorOrigin: () => void editor.run('cursor.reset', {}),
    cursorSelected: () => void editor.run('cursor.moveToSelected', {}),
    cursorActive: () => void editor.run('cursor.moveToActive', {}),
    selectBox: () => boxOnce(),
    selectCircle: () => circleOnce(),
    hideUnselected: () => hideUnselected(),
    selectionToCursor: () => {
      const shown = latest.current.editor.session.state
      const toCursor = shown ? selectionToCursor(shown) : null
      if (toCursor) void editor.run(toCursor.command, toCursor.params)
    },
  }
  const ownContext: MenuContext = { commands: commandMap, phrase, runCommand: runMenuCommand, action: (name) => actions[name]?.() }
  // A read-only document's menus leave out the rows that edit (not disabled: absent).
  const menuContext = viewer ? viewerContext(ownContext) : ownContext
  const headerContext: MenuContext = { ...menuContext, disabled: (id) => !editor.enabled(id) }
  /** Shift+A's menu at the pointer: what object mode adds (edit mode adds nothing into a mesh yet). */
  const openAddMenu = () => {
    const mode = state?.mode ?? 'object'
    if (mode === 'object') openMenu(phrase('Add'), 'scene-add-menu', buildRows(ADD_MENU, menuContext))
    else openMenu(phrase('Add'), 'scene-add-menu', [{ id: 'none', label: t('addNothingHere'), disabled: true, onSelect: () => undefined }])
  }
  /** Ctrl+Tab's menu: the modes the active object can be in. */
  const openModeMenu = () => {
    if (!state) return
    openMenu(t('modeChoice'), 'scene-mode-menu', modesFor(state).map((mode) => ({ id: `mode-${mode}`, label: `${state.mode === mode ? '• ' : ''}${t(MODE_LABELS[mode])}`, onSelect: () => switchMode(mode) })))
  }
  /** Z's pie: the four shadings round the pointer. */
  const openShadingPie = (code: string) => {
    if (!state) return
    const viewport = document.querySelector('[data-testid="scene-viewport"]')
    const items: PieState['items'] = [
      { id: 'wireframe', label: t('wireframe'), side: 'left', active: state.shading === 'wireframe', onSelect: () => void editor.run('view.shading', { mode: 'wireframe' }) },
      { id: 'solid', label: t('solid'), side: 'right', active: state.shading === 'solid', onSelect: () => void editor.run('view.shading', { mode: 'solid' }) },
      { id: 'material', label: t('materialPreview'), side: 'bottom', active: state.shading === 'material', onSelect: () => void editor.run('view.shading', { mode: 'material' }) },
      { id: 'rendered', label: t('rendered'), side: 'top', active: state.shading === 'rendered', onSelect: () => void editor.run('view.shading', { mode: 'rendered' }) },
    ]
    setPie({ at: pointerPoint(viewport), title: t('shadingMode'), items, key: code, testId: 'scene-pie' })
  }
  /**
   * The keys of the editor's menus and areas: Shift+A adds, F3 searches (Mod+Shift+P is the
   * frame's command palette), Z opens the shading pie, Ctrl+Tab the mode menu, T and N show
   * or hide the toolbar and the side panel, Ctrl+P (the Control key: Cmd+P is Kition's) parents and
   * Ctrl/Cmd+L links materials. Answers whether the key was taken.
   */
  const chromeKey = (event: Pick<KeyboardEvent, 'code' | 'key' | 'metaKey' | 'ctrlKey' | 'altKey' | 'shiftKey' | 'repeat' | 'preventDefault' | 'stopPropagation'>) => {
    const take = () => {
      event.preventDefault()
      event.stopPropagation()
      return true
    }
    const command = event.metaKey || event.ctrlKey
    if (event.key === 'F3' && !command && !event.altKey && !event.shiftKey) {
      setSearching(true)
      return take()
    }
    if (event.code === 'Tab' && event.ctrlKey && !event.metaKey && !event.altKey && !event.shiftKey) {
      if (!viewer) openModeMenu()
      return take()
    }
    // A text's edit mode takes letters as typed text.
    if (state?.mode === 'textEdit') return false
    if (event.code === 'KeyP' && event.ctrlKey && !event.metaKey && !event.altKey && !event.shiftKey && isMac() && state?.mode === 'object' && !viewer) {
      parentMenu()
      return take()
    }
    if (event.code === 'KeyL' && command && !event.altKey && !event.shiftKey && state?.mode === 'object' && !viewer) {
      linkMaterials()
      return take()
    }
    if (command || event.altKey) return false
    if (event.shiftKey) {
      if (event.code === 'KeyA' && !host.readOnly) {
        openAddMenu()
        return take()
      }
      return false
    }
    if (event.code === 'KeyZ') {
      if (!event.repeat) openShadingPie(event.code)
      return take()
    }
    if (event.code === 'KeyT') {
      setRailShown((shown) => !shown)
      return take()
    }
    if (event.code === 'KeyN') {
      setPanelsShown((shown) => !shown)
      return take()
    }
    return false
  }
  const contextMenuNow = () => {
    const shown = latest.current.editor.session.state
    if (!shown) return { title: '', kind: 'none', rows: [] }
    const spec = viewer ? viewerContextMenu(shown) : contextMenu(shown)
    const rows = buildRows(spec.items, menuContext)
    // New comment, for whoever may comment (H3, H9): on what the menu acts on (the object the
    // right-click selected, or the object being edited), or on the whole scene from empty space.
    if (canComment) {
      const onScene = shown.mode === 'object' && shown.selected.length === 0
      if (rows.length) rows.push('separator')
      rows.push({ id: 'comment', label: t('commentNew'), onSelect: () => newComment(onScene) })
    }
    return { title: phrase(spec.title), kind: spec.kind, rows }
  }
  const modalActive = useModalActive()

  // The note stays a few seconds, or until the next change.
  useEffect(() => {
    if (!note) return undefined
    const timer = window.setTimeout(() => setNote(null), 4000)
    return () => window.clearTimeout(timer)
  }, [note])
  const noteRevision = useRef(change)
  useEffect(() => {
    if (noteRevision.current === change) return
    noteRevision.current = change
    setNote((current) => (current && Date.now() - current.serial > 300 ? null : current))
  }, [change])

  // The page opens with the keyboard for the editor: its shortcuts answer before any click.
  const focusedDoc = useRef<typeof doc>(null)
  useEffect(() => {
    if (!doc || focusedDoc.current === doc) return
    focusedDoc.current = doc
    if (document.activeElement === document.body || document.activeElement == null) focusEditor()
  }, [doc])

  // F2 renames the active object: in its outliner row, or, with no row shown, in a small box.
  const [renaming, setRenaming] = useState<{ id: number; name: string } | null>(null)
  const latestRename = useRef<() => void>(() => {})
  const renameActive = () => {
    const active = state?.objects.find((object) => object.id === state.active)
    if (!active || host.readOnly) return
    const row = document.querySelector<HTMLElement>(`[data-testid="scene-outliner-item"][data-id="${active.id}"]`)
    if (row && row.offsetParent != null) {
      row.scrollIntoView({ block: 'nearest' })
      window.dispatchEvent(new CustomEvent(RENAME_EVENT, { detail: active.id }))
    } else {
      setRenaming({ id: active.id, name: active.name })
    }
  }
  latestRename.current = renameActive

  const [graph, setGraph] = useState(false)
  const [nlaOpen, setNlaOpen] = useState(false)
  const [nodes, setNodes] = useState(false)
  const mode = state?.mode ?? 'object'
  const status = state ? (
    <span className="scene-status" data-testid="scene-status">
      <span className="scene-mode" data-mode={mode} data-testid="scene-mode">
        {t(mode === 'edit' ? 'editMode' : mode === 'armatureEdit' ? 'armatureEditMode' : mode === 'pose' ? 'poseMode' : mode === 'weightPaint' ? 'weightPaintMode' : mode === 'sculpt' ? 'sculptMode' : mode === 'particleEdit' ? 'particleEditMode' : mode === 'curveEdit' ? 'curveEditMode' : mode === 'textEdit' ? 'textEditMode' : mode === 'latticeEdit' ? 'latticeEditMode' : 'objectMode')}
      </span>
      <span className="tabular-nums" data-testid="scene-counts">
        {mode === 'edit'
          ? t('editCount', { vertices: state.vertices.length, faces: state.faces.length })
          : mode === 'armatureEdit' || mode === 'pose'
            ? t('bonesSelected', { count: state.bones.length })
            : mode === 'weightPaint'
              ? t('paintingGroup', { group: state.paint?.group ?? t('newGroup') })
            : mode === 'sculpt'
              ? t('maskedCount', { count: state.sculpt?.masked ?? 0 })
            : mode === 'particleEdit'
              ? t('groomingWith', { brush: t(`groom_${state.particleEdit?.brush.kind ?? 'comb'}`) })
            : mode === 'curveEdit' || mode === 'latticeEdit'
              ? t('pointsSelected', { count: state.points.length })
            : mode === 'textEdit'
              ? t('caretAt', { caret: state.caret })
            : t('objectsSelected', { selected: state.selected.length, count: state.objects.length })}
      </span>
      {modalActive ? <ModalKeys t={t} /> : tools.status ? <span>{phrase(tools.status)}</span> : null}
      {note ? (
        <span className="scene-status-note" role="status" data-testid="scene-status-note">
          {note.text}
        </span>
      ) : null}
    </span>
  ) : null
  // What the mouse buttons and the main keys do now, beside the counts (not during a transform,
  // whose keys the status shows, nor while a tool says what it does).
  const statusLine = state ? (
    <>
      {status}
      {!modalActive && !tools.status ? <StatusHints info={state} tool={tools.active} t={t} viewer={viewer} /> : null}
    </>
  ) : null
  const statusEnd = state ? (
    <span className="scene-status-end">
      {mode === 'edit' ? <ProportionalControl info={state} /> : null}
      {viewer ? null : <WeightPaintToggle info={state} />}
      {viewer ? null : <SculptToggle info={state} />}
      {mode === 'edit' ? <Checkbox label={t('uvEditor')} checked={uvOpen} onChange={setUvOpen} testId="scene-uv-toggle" /> : null}
      <Checkbox label={t('graphEditor')} checked={graph} onChange={setGraph} testId="scene-graph-toggle" />
      <Checkbox label={t('nlaEditor')} checked={nlaOpen} onChange={setNlaOpen} testId="scene-nla-toggle" />
      <Checkbox label={t('nodeEditor')} checked={nodes} onChange={setNodes} testId="scene-nodes-toggle" />
    </span>
  ) : null

  return (
    <KitEditorProvider editor={frameEditor} tools={tools}>
      <div className="scene-editor-root" onKeyDownCapture={frameKeyDown} onKeyUpCapture={frameKeyUp}>
        <EditorFrame
          // An edit saves itself a moment later (KitCommon CM-S11): the top bar says Saved, and Save
          // shows only while an edit waits. A read-only scene has nothing to save.
          autosave={!host.readOnly}
          tabs={shownTabs}
          defaultTab={DEFAULT_TAB}
          canvas={canvas}
          ownKeys={kitManifest.ui.keys as KitOwnKey[]}
          zoomKeys="none"
          zoomControl={{ fit: false }}
          exportOptions={exportOptions}
          commentOptions={commentOptions}
          onKeyDown={onKeyDown}
          status={statusLine}
          statusEnd={statusEnd}
          rail={
            railShown ? (
              <div className="scene-rail" data-testid="scene-rail">
                <EngineToolRail hidden={mode === 'edit' ? NO_TOOLS : EDIT_TOOLS} />
                {mode === 'edit' && !host.readOnly ? (
                  <div className="scene-rail-operations" role="toolbar" aria-label={t('meshOperations')} data-testid="scene-rail-operations">
                    {RAIL_OPERATIONS.map((operation) => (
                      <IconButton
                        key={operation.id}
                        icon={commandIcon({ id: operation.id })}
                        label={`${phrase(operation.label)} (${operation.shortcut})`}
                        onClick={() => modalTransform.begin(operation.modal)}
                        data-testid={`scene-rail-${operation.modal}`}
                      />
                    ))}
                  </div>
                ) : null}
              </div>
            ) : undefined
          }
          panels={state && panelsShown ? (
            <PeersProvider peers={presence.peers}>
              <SidePanel info={state} />
            </PeersProvider>
          ) : null}
        >
          <div className="scene-stage">
            <div className="scene-split">
              {/* Commands load after the document. Keep the opening message until the viewport
                  and its actions are ready together. The canvas reports any open failure. */}
              {!session.failure && (!doc || !state || editor.commands.length === 0) ? (
                <div className="kui-canvas-region">
                  <div className="kui-message kui-muted" role="status">{t('opening')}</div>
                </div>
              ) : (
                <SceneViewport
                  canvas={canvas}
                  info={state}
                  onRender={() => void renderImage()}
                  presence={presence}
                  t={t}
                  readOnly={host.readOnly}
                  header={state ? <ViewportHeader info={state} context={headerContext} onMode={switchMode} readOnly={host.readOnly === true} /> : null}
                  contextMenu={contextMenuNow}
                  pickForMenu={canComment}
                />
              )}
              {state && uvOpen && mode === 'edit' ? <UvEditor info={state} onClose={() => setUvOpen(false)} /> : null}
            </div>
            {/* The kit's own editors and the timeline. */}
            {state ? (
              <>
                {graph ? <GraphEditor info={state} engine={doc?.info} /> : null}
                {nlaOpen ? <NlaEditor info={state} animation={animationOf(doc?.info)} /> : null}
                {nodes ? <NodeEditor info={state} /> : null}
                <Timeline animation={animationOf(doc?.info)} hasSelection={state.selected.length > 0} info={state} />
              </>
            ) : null}
          </div>
        </EditorFrame>
        <PointerMenu
          menu={popup}
          onClose={() => {
            setPopup(null)
            // After the menu has given the focus back where it was (it may be gone by then).
            window.requestAnimationFrame(() => focusEditor())
          }}
        />
        <PieMenu
          pie={pie}
          onClose={() => {
            setPie(null)
            window.requestAnimationFrame(() => focusEditor())
          }}
        />
        {searching ? (
          <CommandSearch
            entries={searchEntries(viewer ? commands.filter(viewerCommand) : commands, editor.enabled, phrase, (id) => runMenuCommand(id))}
            onClose={() => {
              setSearching(false)
              window.requestAnimationFrame(() => focusEditor())
            }}
          />
        ) : null}
        {rendering ? <RenderDialog
            host={host}
            base={base}
            aspect={state ? `${state.render.width} / ${state.render.height}` : undefined}
            compositing={state && state.render.compositor != null ? state.render.compositing : null}
            onClose={() => setRendering(false)}
          /> : null}
        {renaming ? (
          <Dialog
            title={t('renameTitle')}
            testId="scene-rename-dialog"
            onClose={() => {
              setRenaming(null)
              focusEditor()
            }}
            actions={
              <>
                <Button
                  onClick={() => {
                    setRenaming(null)
                    focusEditor()
                  }}
                >
                  {t('cancel')}
                </Button>
                <Button
                  variant="primary"
                  onClick={() => {
                    const name = renaming.name.trim()
                    setRenaming(null)
                    if (name) void editor.run('object.rename', { object: renaming.id, name })
                    focusEditor()
                  }}
                  data-testid="scene-rename-run"
                >
                  {t('rename')}
                </Button>
              </>
            }
          >
            <TextInput
              className="scene-rename"
              aria-label={t('name')}
              value={renaming.name}
              autoFocus
              onFocus={(event) => event.currentTarget.select()}
              onChange={(event) => setRenaming({ ...renaming, name: event.target.value })}
              onKeyDown={(event) => {
                if (event.key !== 'Enter') return
                event.preventDefault()
                const name = renaming.name.trim()
                setRenaming(null)
                if (name) void editor.run('object.rename', { object: renaming.id, name })
                focusEditor()
              }}
              data-testid="scene-rename-field"
            />
          </Dialog>
        ) : null}
      </div>
    </KitEditorProvider>
  )
}


/** A driver variable as inspect shows it. */
export type DriverVariable = {
  name: string
  kind: 'singleProperty' | 'transform' | 'distance' | 'axisDistance' | 'rotationDifference' | 'bendAngle'
  /** singleProperty: the object's id (the material's for a material's property); transform: the object (and bone) read. bendAngle: the rig and its child bone. */
  target?: number | VariableTarget
  property?: string
  index?: number
  /** singleProperty: the bone or shape key whose property it reads. */
  path?: string
  channel?: 'location' | 'rotation' | 'scale'
  /** transform and axisDistance: 0 (x), 1 (y), 2 (z). For scale 3 is the average. */
  axis?: number
  space?: 'world' | 'transform' | 'local'
  a?: VariableTarget
  b?: VariableTarget
}

/** A variable's object and, for an armature, a bone, as stored. */
export type VariableTarget = { object: number; bone?: string }

/** A driver on a property of an object (or its material), as inspect shows it. */
export type DriverInfo = {
  object?: number
  material?: number
  property: string
  index: number
  path?: string
  kind: 'average' | 'sum' | 'min' | 'max' | 'scripted'
  expression: string
  variables: DriverVariable[]
  value: number | null
  error: string | null
  mapped: boolean
}

export type ActionInfo = { name: string; channels: number; properties: string[]; range: [number, number] | null }

export type KeyingSetInfo = { name: string; paths: { target: number; name: string; property: string; path: string }[] }

/** Drivers, actions, and keying sets from the engine's `inspect()`. */
export type AnimationData = {
  channels: { object?: number; property: string; path?: string }[]
  drivers: DriverInfo[]
  actions: ActionInfo[]
  keyingSets: { sets: KeyingSetInfo[]; active: string | null; builtins: string[] }
}

type Raw = Record<string, any>

export function animationDataOf(raw: Raw | undefined): AnimationData {
  const sets = (raw?.keyingSets ?? {}) as Raw
  return {
    channels: Array.isArray(raw?.channels) ? raw.channels : [],
    drivers: Array.isArray(raw?.drivers) ? (raw.drivers as DriverInfo[]) : [],
    actions: Array.isArray(raw?.actions) ? (raw.actions as ActionInfo[]) : [],
    keyingSets: {
      sets: Array.isArray(sets.sets) ? (sets.sets as KeyingSetInfo[]) : [],
      active: typeof sets.active === 'string' ? sets.active : null,
      builtins: Array.isArray(sets.builtins) ? sets.builtins.map(String) : [],
    },
  }
}

/** An action strip of an object's NLA, as inspect shows it. */
export type NlaStripInfo = {
  kind: 'action' | 'transition' | 'meta'
  children: NlaStripInfo[]
  name: string
  action: string
  start: number
  end: number
  actionStart: number
  actionEnd: number
  scale: number
  repeat: number
  reversed: boolean
  blendIn: number
  blendOut: number
  autoBlend: boolean
  extrapolation: 'hold' | 'holdForward' | 'nothing'
  blend: 'replace' | 'combine' | 'add' | 'subtract' | 'multiply'
  influence: number | null
  muted: boolean
}

export type NlaTrackInfo = { name: string; muted: boolean; solo: boolean; strips: NlaStripInfo[] }

/** The strip being tweaked and how its action's frames map to the scene's. */
export type NlaTweakInfo = { track: number; strip: number; upperStack: boolean; start: number; actionStart: number; actionEnd: number; scale: number; reversed: boolean }

/** An object's NLA: tracks bottom first, how its own keys go on top, and tweak mode. */
export type ObjectNla = {
  tracks: NlaTrackInfo[]
  action: { blend: NlaStripInfo['blend']; influence: number; extrapolation: NlaStripInfo['extrapolation'] }
  tweak: NlaTweakInfo | null
}

export function nlaOf(raw: Raw | undefined): ObjectNla | null {
  if (!raw || typeof raw !== 'object' || !Array.isArray(raw.tracks)) return null
  return {
    tracks: raw.tracks as NlaTrackInfo[],
    action: { blend: raw.action?.blend ?? 'replace', influence: Number(raw.action?.influence ?? 1), extrapolation: raw.action?.extrapolation ?? 'hold' },
    tweak: raw.tweak && typeof raw.tweak === 'object' ? (raw.tweak as NlaTweakInfo) : null,
  }
}

/** The scene frame of a tweaked action's frame, and back. */
export function tweakToScene(tweak: NlaTweakInfo | null, frame: number): number {
  if (!tweak) return frame
  const local = tweak.reversed ? tweak.actionEnd - frame : frame - tweak.actionStart
  return tweak.start + local * (tweak.scale || 1)
}

export function sceneToTweak(tweak: NlaTweakInfo | null, frame: number): number {
  if (!tweak) return frame
  const local = (frame - tweak.start) / (tweak.scale || 1)
  return tweak.reversed ? tweak.actionEnd - local : tweak.actionStart + local
}

/** The whole scene frame a key is dragged to when the pointer goes `moved` scene frames: a key
 * grabbed beside its middle, or dragged straight up, stays on its frame. */
export function graphDragFrame(tweak: NlaTweakInfo | null, picked: number, moved: number) {
  return Math.round(tweakToScene(tweak, picked) + moved)
}

/** The graph editor snaps the pointer to whole scene frames and edits action frames. */
export function graphDrop(tweak: NlaTweakInfo | null, picked: number, frame: number) {
  const retimed = frame !== Math.round(tweakToScene(tweak, picked))
  // A click or a value-only drag must keep the original subframe.
  return { toFrame: retimed ? sceneToTweak(tweak, frame) : picked, retimed }
}

export function sameGraphFrame(a: number, b: number) {
  // The engine stores f32 frames and reports the shortest decimal that round-trips.
  return Math.fround(a) === Math.fround(b)
}

/** An F-curve modifier, as inspect shows it (and the modifier commands take it). */
export type FModifierInfo = {
  kind: 'generator' | 'function' | 'envelope' | 'cycles' | 'noise' | 'stepped' | 'limits'
  muted?: boolean
  influence?: number | null
  range?: { start: number; end: number; blendIn: number; blendOut: number } | null
  [field: string]: unknown
}

/**
 * Playback between the timeline (which plays) and the editor's keys:
 * a short tap of Space plays or pauses, Escape during playback stops it and goes back to
 * the frame it began at.
 *
 * Nothing here imports the editor, so tests can drive it in the kit's page with fake requests.
 */
export const PLAYBACK_EVENT = 'scene-playback'
export type PlaybackRequest = 'toggle' | 'stop'

/** The mounted timeline stops the clock and supplies the origin of a relative jump. */
export const playback = { playing: false, beforeNavigate: null as (() => number | null) | null }

export function requestPlayback(request: PlaybackRequest) {
  window.dispatchEvent(new CustomEvent<PlaybackRequest>(PLAYBACK_EVENT, { detail: request }))
}

/**
 * The frame playback shows `elapsed` milliseconds after it began at `from`, looping over the range.
 * An animation frame's time stamp is when that frame started, which can come a little before
 * playback began (the play button's click is handled within the frame its first tick runs in): time
 * before the start counts as none, so playback never opens on the range's last frame.
 */
export function playbackFrame(range: { start: number; end: number; fps: number }, from: number, elapsed: number) {
  const span = Math.max(1, range.end - range.start + 1)
  const frames = Math.floor((Math.max(0, elapsed) / 1000) * range.fps)
  return range.start + ((((from - range.start + frames) % span) + span) % span)
}

/**
 * The timeline's frame requests: one in flight at a time, and a newer request replaces the one
 * waiting, so playback skips the frames the engine cannot keep up with, as a player does.
 *
 * `shown` is the frame the timeline shows. It catches up with a request only after the request has
 * landed: the editor answers `frame.set` first and draws the new frame on a later render. A pause
 * must leave the scene at the frame shown when it came, so `pause` asks for that frame again when
 * a request is still on its way, and also when the last one has landed but is not shown yet.
 */
export class FrameRequests {
  private readonly run: (frame: number) => Promise<unknown>
  private readonly shown: () => number
  private readonly seeking: (on: boolean) => void
  private inFlight = false
  private wanted: number | null = null
  /** The waiting request runs even when the frame looks like it already is that one (the pause's). */
  private forced = false
  /** The frame the last request set, since playback began (the timeline may not show it yet). */
  private landed: number | null = null

  constructor(options: { run: (frame: number) => Promise<unknown>; shown: () => number; seeking: (on: boolean) => void }) {
    this.run = options.run
    this.shown = options.shown
    this.seeking = options.seeking
  }

  /** Whether a request is on its way. */
  get busy() {
    return this.inFlight
  }

  goTo(frame: number, force = false) {
    this.wanted = Math.round(frame)
    this.forced = force
    if (this.inFlight) return
    this.inFlight = true
    this.seeking(true)
    void (async () => {
      try {
        while (this.wanted != null) {
          const next = this.wanted
          const forced = this.forced
          this.wanted = null
          this.forced = false
          // A late playback draw can still show the requested number after
          // the pause has restored another frame in the engine.
          if (forced || next !== this.shown() || (this.landed != null && this.landed !== next)) {
            await this.run(next)
            this.landed = next
          }
        }
      } finally {
        this.inFlight = false
        this.seeking(false)
      }
    })()
  }

  /**
   * A step or key jump must start at the displayed frame, not a later tick
   * the engine has already received. A queued seek (including a pause)
   * takes precedence. Consume it so it cannot undo the jump afterwards.
   */
  takeOrigin(playing: boolean) {
    const queued = this.wanted
    this.wanted = null
    this.forced = false
    if (queued != null || !playing) return queued
    const shown = this.shown()
    return this.inFlight || (this.landed != null && this.landed !== shown) ? shown : null
  }

  /** Playback begins: what landed before it is shown by now. */
  play() {
    this.landed = null
  }

  /**
   * Playback paused (not Escape's stop, whose own request back to where playback began stands):
   * the frame shown now stays, after a request still on its way and over one that has landed but is
   * not drawn yet. A request already waiting (the frame field's) stands too.
   */
  pause() {
    if (this.wanted != null) return
    const shown = this.shown()
    if (this.inFlight || (this.landed != null && this.landed !== shown)) this.goTo(shown, true)
  }
}

/** A press of Space shorter than this, with no pointer press during it, is a tap (play or pause). */
export const TAP_MS = 250

/**
 * Space as a tap: the frame keeps holding Space for its hand tool (the kit cannot turn that off),
 * so a tap is told from a hold by its length and by no pointer press while it was down.
 */
export class SpaceTap {
  private down: { at: number; pressed: boolean } | null = null

  constructor() {
    if (typeof window !== 'undefined') {
      window.addEventListener(
        'pointerdown',
        () => {
          if (this.down) this.down.pressed = true
        },
        { capture: true, passive: true },
      )
    }
  }

  /** `at` is the event's own time stamp (when the key went down, not when the page got to it). */
  keyDown(repeat: boolean, at: number) {
    if (repeat || this.down) return
    this.down = { at, pressed: false }
  }

  /** Answers whether the press was a tap. */
  keyUp(at: number) {
    const down = this.down
    this.down = null
    return !!down && !down.pressed && at - down.at < TAP_MS
  }

  /** Focus left: the press ends without being a tap. */
  reset() {
    this.down = null
  }
}

/** The editor's one Space tap. */
export const spaceTap = new SpaceTap()

// A tap of Space as the editor measures it, for test:fields and test:space-tap-repeat.
//
// The editor tells a tap of Space (play or pause) from a hold (the frame's hand tool) by the key
// events' own time stamps: a press shorter than TAP_MS (web/src/playback.ts) is a tap. A real
// keyboard stamps the key's up when it goes up. Playwright sends the up only once the page has
// handled the down, so while playback keeps the page's thread busy (on the CI runner, the GPU
// viewport's read-backs of each frame) its press can last longer than TAP_MS: the editor then
// rightly takes it for a hold, and the press must change nothing. `tapSpace` reads each press's
// length from the same time stamps the editor reads and presses again until one is a tap (at most
// MAX_PRESSES); the playback state is checked after the tap only.

/** web/src/playback.ts's TAP_MS. */
export const TAP_MS = 250
const MAX_PRESSES = 10

/** Records every press of Space the frame receives, with its events' time stamps. */
export async function recordSpace(frame) {
  await frame.evaluate(() => {
    if (window.__spacePresses) return
    const presses = []
    window.__spacePresses = presses
    window.addEventListener(
      'keydown',
      (event) => {
        if (event.code === 'Space' && !event.repeat) presses.push({ down: event.timeStamp, up: null })
      },
      true,
    )
    window.addEventListener(
      'keyup',
      (event) => {
        const last = presses.at(-1)
        if (event.code === 'Space' && last && last.up == null) last.up = event.timeStamp
      },
      true,
    )
  })
}

/**
 * Taps Space until a press is a tap by its time stamps, then waits for `playing` (whether the play
 * button says it plays). Answers the lengths of the presses, in milliseconds.
 */
export async function tapSpace({ page, frame, play, until, playing, message }) {
  const lengths = []
  for (let press = 0; press < MAX_PRESSES; press += 1) {
    const index = await frame.evaluate(() => window.__spacePresses.length)
    await page.keyboard.press('Space')
    await until(async () => frame.evaluate((index) => window.__spacePresses[index]?.up != null, index), `${message}: the press of Space reached the editor`)
    const length = await frame.evaluate((index) => window.__spacePresses[index].up - window.__spacePresses[index].down, index)
    lengths.push(Math.round(length))
    if (length < TAP_MS) {
      const says = async () => ((await play.getAttribute('data-playing')) === 'true') === playing
      await until(says, `${message} (presses of Space of ${lengths.join(', ')} ms, a tap under ${TAP_MS} ms)`)
      return lengths
    }
  }
  throw new Error(`${message}: no press of Space was a tap (${lengths.join(', ')} ms; a tap is under ${TAP_MS} ms)`)
}

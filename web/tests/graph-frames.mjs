// A click or a vertical drag keeps the picked action frame, even between whole scene frames.
import assert from 'node:assert/strict'
import { graphDragFrame, graphDrop, sameGraphFrame } from '../src/AnimationData.ts'

const hit = graphDrop(null, 10.0005, 10)
assert.equal(hit.toFrame, 10.0005, 'click moved the selected key')
assert.equal(hit.retimed, false)
assert.equal(sameGraphFrame(10, 10.0005), false)
assert.equal(sameGraphFrame(10.0005, Math.fround(10.0005)), true)
const strip = { start: 101, actionStart: 1, actionEnd: 21, scale: 3, reversed: true }
assert.deepEqual(graphDrop(strip, 20.5, 103), { toFrame: 20.5, retimed: false })
assert.deepEqual(graphDrop(strip, 20.5, 104), { toFrame: 20, retimed: true })
// At two pixels a frame the edge of a key's dot is two frames from its middle: grabbed there and
// dragged straight up, the key keeps its time.
assert.deepEqual(graphDrop(null, 10.0005, graphDragFrame(null, 10.0005, 0)), { toFrame: 10.0005, retimed: false })
assert.equal(graphDragFrame(null, 10.0005, 2.1), 12)
assert.equal(graphDragFrame(strip, 20.5, 0), Math.round(102.5))
assert.deepEqual(graphDrop(strip, 20.5, graphDragFrame(strip, 20.5, 0)), { toFrame: 20.5, retimed: false })

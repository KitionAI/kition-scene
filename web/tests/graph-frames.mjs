// A click or a vertical drag keeps the picked action frame, even between whole scene frames.
import assert from 'node:assert/strict'
import { graphDrop, sameGraphFrame } from '../src/AnimationData.ts'

const hit = graphDrop(null, 10.0005, 10)
assert.equal(hit.toFrame, 10.0005, 'click moved the selected key')
assert.equal(hit.retimed, false)
assert.equal(sameGraphFrame(10, 10.0005), false)
assert.equal(sameGraphFrame(10.0005, Math.fround(10.0005)), true)
const strip = { start: 101, actionStart: 1, actionEnd: 21, scale: 3, reversed: true }
assert.deepEqual(graphDrop(strip, 20.5, 103), { toFrame: 20.5, retimed: false })
assert.deepEqual(graphDrop(strip, 20.5, 104), { toFrame: 20, retimed: true })

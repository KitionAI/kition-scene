// What does not depend on a surface's nodes: which triangle each sample sees.

@fragment
fn whole(seen: Seen) -> @location(0) vec2u { return vec2u(seen.record, seen.triangle); }

// How much of a surface is there where that follows from the side alone.
fn there(p: Point) -> f32 { return select(records[p.record].sides.x, records[p.record].sides.y, p.backfacing); }

// Which triangle a sample sees, for a surface that leaves parts of itself out: `there` says how much
// of it is there.
@fragment
fn partly(seen: Seen) -> @location(0) vec2u {
    let share = there(sheet_of(point_at(seen.record, seen.triangle, vec2u(seen.place.xy) + frame.corner)));
    if (!(share >= records[seen.record].least)) { discard; }
    return vec2u(seen.record, seen.triangle);
}

// A point as the nodes see it that say how much of the surface is there.
fn sheet_of(point: Point) -> Point {
    var p = point;
    p.constants = records[p.record].sheet;
    return p;
}

// Which triangle a sample sees, for a surface that leaves parts of itself out: `there` says how much
// of it is there.
@fragment
fn partly(seen: Seen) -> @location(0) vec2u {
    let share = there(point_at(seen.record, seen.triangle, vec2u(seen.place.xy) + frame.corner));
    if (share <= 0.0 || share < records[seen.record].least) { discard; }
    return vec2u(seen.record, seen.triangle);
}

//! A balanced k-d tree of parent roots, built once per interpolation pass.
//! Break equal distances in strand order, just like a stable distance sort.

use glam::{Vec3, Vec3Swizzles};

use super::Strand;

type Root = (Vec3, usize);

pub(super) struct Roots(Vec<Root>);

fn build(roots: &mut [Root], axis: Vec3) {
    if roots.len() < 2 {
        return;
    }
    let (left, _, right) = roots.select_nth_unstable_by(roots.len() / 2, |a, b| a.0.dot(axis).total_cmp(&b.0.dot(axis)).then(a.1.cmp(&b.1)));
    build(left, axis.zxy());
    build(right, axis.zxy());
}

fn query(roots: &[Root], point: Vec3, axis: Vec3, best: &mut Vec<(f32, usize)>) {
    let (left, rest) = roots.split_at(roots.len() / 2);
    let Some((&(root, index), right)) = rest.split_first() else { return };
    let distance = root.distance_squared(point);
    let rank = best.partition_point(|&(d, i)| d.total_cmp(&distance).then(i.cmp(&index)).is_lt());
    if rank < 3 {
        if best.len() == 3 {
            best.pop();
        }
        best.insert(rank, (distance, index));
    }
    let delta = (point - root).dot(axis);
    let (near, far) = if delta < 0. { (left, right) } else { (right, left) };
    query(near, point, axis.zxy(), best);
    if best.len() < 3 || best.last().is_some_and(|&(d, _)| delta * delta <= d) {
        query(far, point, axis.zxy(), best);
    }
}

impl Roots {
    pub(super) fn new(parents: &[Strand]) -> Self {
        let mut roots: Vec<_> = parents.iter().enumerate().filter_map(|(index, parent)| parent.first().map(|p| (*p, index))).collect();
        build(&mut roots, Vec3::X);
        Self(roots)
    }

    pub(super) fn from_starts(starts: &[crate::Start]) -> Self {
        let mut roots: Vec<_> = starts.iter().enumerate().map(|(i, start)| (start.position, i)).collect();
        build(&mut roots, Vec3::X);
        Self(roots)
    }

    pub(super) fn nearest(&self, point: Vec3) -> Vec<(f32, usize)> {
        let mut best = Vec::with_capacity(3);
        query(&self.0, point, Vec3::X, &mut best);
        best
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_roots_as_a_stable_sort_including_ties() {
        let parents: Vec<_> = (0..128).map(|i| vec![Vec3::new((i % 7) as f32, (i % 3) as f32, (i % 5) as f32)]).collect();
        for count in [0, 1, 2, 3, 6, 32, 128] {
            let group = parents.get(..count).unwrap_or_default();
            assert_eq!(group.len(), count);
            let tree = Roots::new(group);
            for n in 0..80 {
                let point = Vec3::new(n as f32 / 9., 0.5, (n % 6) as f32);
                let mut direct: Vec<_> =
                    group.iter().enumerate().map(|(i, p)| (p.first().map_or(f32::NAN, |root| root.distance_squared(point)), i)).collect();
                direct.sort_by(|a, b| a.0.total_cmp(&b.0));
                direct.truncate(3);
                assert_eq!(tree.nearest(point), direct);
            }
        }
    }
}

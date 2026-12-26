//! Work shared out between the machine's cores, for every crate of the kit. There is one pool of threads in the process, so
//! renders that run side by side share the cores instead of each starting its own threads. The
//! web engine has one thread and does the same work in turn. Every loop here gives the same
//! result however many threads there are.

#[cfg(not(target_arch = "wasm32"))]
use rayon::prelude::*;

/// Points, triangles or texels a thread takes at a time: enough that handing them out costs
/// nothing beside working on them.
pub const GRAIN: usize = 4096;

/// How many threads share the work.
pub fn threads() -> usize {
    #[cfg(not(target_arch = "wasm32"))]
    return rayon::current_num_threads();
    #[cfg(target_arch = "wasm32")]
    1
}

/// What `work` makes of each item, in the items' order. A thread takes at least `grain` at once.
pub fn map<T: Sync, R: Send>(items: &[T], grain: usize, work: impl Fn(&T) -> R + Sync + Send) -> Vec<R> {
    #[cfg(not(target_arch = "wasm32"))]
    if items.len() > grain && threads() > 1 {
        return items.par_iter().with_min_len(grain.max(1)).map(work).collect();
    }
    let _ = grain;
    items.iter().map(work).collect()
}

/// What `work` makes of each run of `size` items and the number of its first, in order.
pub fn runs<T: Sync, R: Send>(items: &[T], size: usize, work: impl Fn(usize, &[T]) -> R + Sync + Send) -> Vec<R> {
    let size = size.max(1);
    #[cfg(not(target_arch = "wasm32"))]
    if items.len() > size && threads() > 1 {
        return items.par_chunks(size).enumerate().map(|(run, items)| work(run * size, items)).collect();
    }
    items.chunks(size).enumerate().map(|(run, items)| work(run * size, items)).collect()
}

/// Does `work` on each item, which it may change.
pub fn each<T: Send>(items: &mut [T], work: impl Fn(usize, &mut T) + Sync + Send) {
    #[cfg(not(target_arch = "wasm32"))]
    if items.len() > 1 && threads() > 1 {
        return items.par_iter_mut().with_max_len(1).enumerate().for_each(|(index, item)| work(index, item));
    }
    items.iter_mut().enumerate().for_each(|(index, item)| work(index, item));
}

/// Does `work` on each row of a picture `width` wide.
pub fn rows<T: Send>(picture: &mut [T], width: usize, work: impl Fn(usize, &mut [T]) + Sync + Send) {
    let width = width.max(1);
    #[cfg(not(target_arch = "wasm32"))]
    if picture.len() > GRAIN && threads() > 1 {
        return picture.par_chunks_mut(width).with_min_len(GRAIN.div_ceil(width)).enumerate().for_each(|(y, row)| work(y, row));
    }
    picture.chunks_mut(width).enumerate().for_each(|(y, row)| work(y, row));
}

/// Does two pieces of work side by side.
pub fn join<A: Send, B: Send>(first: impl FnOnce() -> A + Send, second: impl FnOnce() -> B + Send) -> (A, B) {
    #[cfg(not(target_arch = "wasm32"))]
    return rayon::join(first, second);
    #[cfg(target_arch = "wasm32")]
    (first(), second())
}

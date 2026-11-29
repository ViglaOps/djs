//! Container growth out of line (D2521).
//!
//! `Vec::push` inlines its capacity check and a call to the grow path at every site,
//! and the call takes the `Vec` by reference, so the vector is spilled to the shadow
//! stack around it even where it could live in locals. At ~370 sites that was ~13 KB of
//! wasm. `push_out` is one small function per element type instead: use it wherever a
//! push is not in a loop that the benchmarks show, and of values up to 16 words (D2521
//! lists the measurements).

use alloc::string::String;
use alloc::vec::Vec;

use crate::heap::HeapError;

/// `Vec::with_capacity`, out of line: the allocation call and its error path are one
/// function per element type instead of being inlined at each site (D2521).
#[inline(never)]
pub(crate) fn vec_with_capacity<T>(n: usize) -> Vec<T> {
    Vec::with_capacity(n)
}

/// `v.push(x)` for a buffer that grows with script data, failing instead of aborting:
/// `OutOfMemory` (the cap's error) once `v` would take more than `room` bytes (the heap's
/// `room()`: what the buffer holds ends up in the arena, so it could not be made
/// anyway), `HostOutOfMemory` when the host refuses the memory or the size passes
/// `isize::MAX` (on wasm32 at 2 GiB, where `push` panicked with a capacity overflow, 0318).
#[inline(always)]
pub(crate) fn try_push<T>(v: &mut Vec<T>, x: T, room: usize) -> Result<(), HeapError>
where
    Vec<T>: PushOut<T>,
{
    if v.len() == v.capacity() {
        let n = grow_by(v.len(), size_of::<T>(), room)?;
        v.try_reserve_exact(n)
            .map_err(|_| HeapError::HostOutOfMemory)?;
    }
    v.push_out(x);
    Ok(())
}

/// How many elements of `size` bytes a full buffer of `len` grows by: doubling, but never
/// past `room` bytes. (Apart: one copy for every element type.)
#[inline(never)]
pub(crate) fn grow_by(len: usize, size: usize, room: usize) -> Result<usize, HeapError> {
    let most = room / size.max(1);
    if len >= most {
        return Err(HeapError::OutOfMemory);
    }
    Ok(len.saturating_mul(2).max(8).min(most) - len)
}

pub(crate) trait PushOut<T> {
    /// `push`, out of line.
    fn push_out(&mut self, x: T);
}

impl<T> PushOut<T> for Vec<T> {
    #[inline(never)]
    fn push_out(&mut self, x: T) {
        // Large values are better built in place by an inline `push`: passed to a call
        // they are first built in the caller's frame and then copied, and the frame
        // grows by their size (a 832-byte `FuncState` pushed this way overflowed the
        // parser's stack budget in the debug wasm build, D1941).
        const {
            assert!(
                size_of::<T>() <= 16 * size_of::<usize>(),
                "push_out is for small values"
            )
        };
        self.push(x)
    }
}

impl PushOut<char> for String {
    #[inline(never)]
    fn push_out(&mut self, c: char) {
        self.push(c)
    }
}

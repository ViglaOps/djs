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

/// A Rust buffer of script-sized work or output (0322), grown fallibly and only up to
/// `max` elements (from the heap's `room()`: its contents become a heap value at least as
/// large, so past that the result could not be made anyway). Once it cannot grow it
/// drops what is pushed and remembers why, and `finish` reports it: `OutOfMemory` (the
/// cap's error), or `HostOutOfMemory` when the host refuses the memory or the size passes
/// `isize::MAX`. So the loops that fill it need no error path, and nothing a script makes
/// can overflow a `Vec`'s capacity (on wasm32 at 2 GiB) or abort on a failed allocation.
pub(crate) struct Grow<T> {
    v: Vec<T>,
    max: usize,
    err: Option<HeapError>,
}

impl<T> Grow<T> {
    pub(crate) fn new(max: usize) -> Grow<T> {
        Grow::within(Vec::new(), max)
    }

    /// [`Grow::new`] with room for `n` elements already (if the host has it).
    pub(crate) fn with_hint(max: usize, n: usize) -> Grow<T> {
        let mut v = Vec::new();
        let _ = v.try_reserve_exact(n.min(max));
        Grow::within(v, max)
    }

    /// `v` to grow on.
    pub(crate) fn within(v: Vec<T>, max: usize) -> Grow<T> {
        Grow { v, max, err: None }
    }

    /// `x` at the end, if there is room.
    #[inline(never)]
    pub(crate) fn push(&mut self, x: T) {
        if self.v.len() < self.v.capacity() || self.reserve_more() {
            self.v.push(x);
        }
    }

    /// More capacity (doubling, but not past `max`); false, and the buffer full, if
    /// there is none.
    pub(crate) fn reserve_more(&mut self) -> bool {
        if self.err.is_some() {
            return false;
        }
        let n = match grow_by(self.v.len(), 1, self.max) {
            Ok(n) => n,
            Err(e) => {
                self.err = Some(e);
                return false;
            }
        };
        if self.v.try_reserve_exact(n).is_err() {
            self.err = Some(HeapError::HostOutOfMemory);
            return false;
        }
        true
    }

    /// Why pushes are being dropped, if they are (a loop can stop early).
    pub(crate) fn error(&self) -> Option<HeapError> {
        self.err
    }

    /// The contents, or why they are incomplete.
    pub(crate) fn finish(self) -> Result<Vec<T>, HeapError> {
        match self.err {
            Some(e) => Err(e),
            None => Ok(self.v),
        }
    }
}

impl<T: Copy> Grow<T> {
    pub(crate) fn extend_from_slice(&mut self, xs: &[T]) {
        if self.err.is_some() {
            return;
        }
        if self.v.len() + xs.len() > self.max {
            self.err = Some(HeapError::OutOfMemory);
        } else if self.v.try_reserve(xs.len()).is_err() {
            self.err = Some(HeapError::HostOutOfMemory);
        } else if xs.len() <= 16 {
            // (Short pieces, the usual: a loop beats a memmove call.)
            self.v.extend(xs.iter().copied());
        } else {
            self.v.extend_from_slice(xs);
        }
    }
}

impl<T> core::ops::Deref for Grow<T> {
    type Target = [T];
    fn deref(&self) -> &[T] {
        &self.v
    }
}

impl<T> core::ops::DerefMut for Grow<T> {
    fn deref_mut(&mut self) -> &mut [T] {
        &mut self.v
    }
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

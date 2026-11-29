//! Strings built where they end up (0325): a flat string cell at the arena's top that
//! grows as units are appended, one byte per unit until a unit above 0xFF comes, then
//! two (the units so far widened in place).
//!
//! The builtins that make a string out of script data without pausing (the URI
//! functions, case mapping, toWellFormed, normalize, join) write their output here. The
//! arena's cap bounds it and the arena's out of memory is its only error (no Rust buffer
//! to bound and refuse, D3890), and the result needs no copy or narrowing pass at the
//! end. Their input is read in place, as a [`Flat`]: offsets stay valid while the arena
//! grows, and a leaf does not collect.
//!
//! The cell is valid all along (a flat one-byte string of length 0 whose size covers
//! the units written so far), so a builder dropped on an error leaves garbage, not a
//! hole. Allocating something else meanwhile is allowed: the next growth moves the
//! units to a new cell at the top (as a `Vec` reallocates), leaving the old one as
//! garbage. Builtins that pause keep their output out of the heap between slices
//! (D3890): the heap's size must not depend on where the slices end.

use super::cells::{Header, Str8};
use super::string::MAX_LEN;
use super::{CellKind, Heap, HeapError};
use crate::value::Str;

/// Where a flat cell's units start.
const DATA: u32 = Str8::DATA.offset;

/// A contiguous string's units where they lie ([`Heap::flat`]).
#[derive(Clone, Copy)]
pub(crate) struct Flat {
    data: u32,
    pub(crate) len: usize,
    two: bool,
}

impl Heap {
    /// The units of `s` in place (a rope is flattened first).
    pub(crate) fn flat(&mut self, s: Str) -> Result<Flat, HeapError> {
        let s = self.contiguous(s)?;
        let (data, two) = self.contiguous_data(s);
        let len = self.str_len(s) as usize;
        Ok(Flat { data, len, two })
    }

    /// The unit at `i` of `f`, if there is one.
    #[inline]
    pub(crate) fn unit(&self, f: Flat, i: usize) -> Option<u16> {
        if i >= f.len {
            return None;
        }
        let i = i as u32;
        Some(if f.two {
            self.arena.read::<u16>(f.data + 2 * i)
        } else {
            u16::from(self.arena.read::<u8>(f.data + i))
        })
    }

    /// A string builder (module docs).
    pub(crate) fn build(&mut self) -> Build<'_> {
        Build {
            cell: self.arena.len(),
            heap: self,
            size: 0,
            len: 0,
            cap: 0,
            shift: 0,
            err: None,
        }
    }
}

/// A string being built at the arena's top (module docs).
pub(crate) struct Build<'h> {
    /// For reading the input meanwhile.
    pub(crate) heap: &'h mut Heap,
    /// The cell and its size (0 until the first unit).
    cell: u32,
    size: u32,
    /// The units written and the units that fit (0 once it cannot grow, so every push
    /// goes to `grow`, which stops at `err`).
    len: u32,
    cap: u32,
    /// 1 once the units are two bytes each.
    shift: u32,
    err: Option<HeapError>,
}

impl Build<'_> {
    /// Why pushes are being dropped, if they are (a long loop can stop early).
    pub(crate) fn error(&self) -> Option<HeapError> {
        self.err
    }

    /// Where unit `i` goes.
    fn at(&self, i: u32) -> u32 {
        self.cell + DATA + (i << self.shift)
    }

    /// Appends `u`.
    #[inline(never)]
    pub(crate) fn push(&mut self, u: u16) {
        if u > 0xFF && self.shift == 0 && !self.widen() {
            return;
        }
        if self.len >= self.cap && !self.grow(1) {
            return;
        }
        let (at, a) = (self.at(self.len), &mut self.heap.arena);
        if self.shift == 1 {
            a.write::<u16>(at, u);
        } else {
            a.write::<u8>(at, u as u8);
        }
        self.len += 1;
    }

    /// Appends one-byte units.
    #[inline(never)]
    pub(crate) fn push_latin1(&mut self, units: &[u8]) {
        if self.shift == 1 {
            for &c in units {
                self.push(u16::from(c));
            }
            return;
        }
        let n = units.len() as u32;
        if self.len + n <= self.cap || self.grow(n) {
            let at = self.at(self.len);
            self.heap.arena.slice_mut(at, n).copy_from_slice(units);
            self.len += n;
        }
    }

    /// Appends the units `a .. b` of `f`.
    #[inline(never)]
    pub(crate) fn push_flat(&mut self, f: Flat, a: usize, b: usize) {
        let (a, n) = (a as u32, (b - a) as u32);
        if f.two != (self.shift == 1) {
            for i in a..a + n {
                self.push(self.heap.unit(f, i as usize).unwrap_or(0));
            }
        } else if self.len + n <= self.cap || self.grow(n) {
            let s = self.shift;
            let at = self.at(self.len);
            self.heap.arena.copy_within(f.data + (a << s), n << s, at);
            self.len += n;
        }
    }

    /// Switches to two bytes per unit.
    #[cold]
    fn widen(&mut self) -> bool {
        if self.err.is_some() {
            return false;
        }
        // (The room is counted in two-byte units from here on; `grow` copies bytes.)
        let n = self.len;
        self.shift = 1;
        self.cap = self.size.saturating_sub(DATA) / 2;
        if n > self.cap && !self.grow(0) {
            return false;
        }
        let (a, data) = (&mut self.heap.arena, self.cell + DATA);
        for i in (0..n).rev() {
            let c = a.read::<u8>(data + i);
            a.write::<u16>(data + 2 * i, u16::from(c));
        }
        true
    }

    /// Room for `more` units, preferably twice the room there is (but not past the
    /// arena's cap); the units move to a new cell when this one is no longer the arena's
    /// last. False, and the cell given back if it is the last, when the arena has no room
    /// or the string would pass the length limit.
    #[cold]
    #[inline(never)]
    fn grow(&mut self, more: u32) -> bool {
        if self.err.is_some() {
            return false;
        }
        let a = &mut self.heap.arena;
        let top = self.cell + self.size == a.len();
        let have = if top { self.size } else { 0 };
        let room = (a.limit() - a.len() + have).saturating_sub(DATA) >> self.shift;
        let need = self.len.saturating_add(more);
        let want = need
            .max(2 * self.cap)
            .max(64)
            .min(room)
            .min(MAX_LEN)
            .max(need);
        let r = if need > MAX_LEN {
            Err(HeapError::StringTooLong)
        } else {
            a.alloc(DATA + (want << self.shift) - have)
        };
        let Ok(at) = r.inspect_err(|&e| self.err = Some(e)) else {
            if top {
                a.truncate(self.cell);
            }
            self.cap = 0;
            return false;
        };
        let cell = if top { self.cell } else { at };
        if !top {
            // (Bytes as they are: `widen` spreads them afterwards.)
            a.copy_within(self.cell + DATA, self.len << self.shift, cell + DATA);
        }
        (self.cell, self.size) = (cell, a.len() - cell);
        self.cap = (self.size - DATA) >> self.shift;
        a.set(cell, Header::KIND, CellKind::Str8 as u8);
        a.set(cell, Header::SIZE, self.size);
        true
    }

    /// The string, or why it could not be made.
    pub(crate) fn finish(mut self) -> Result<Str, HeapError> {
        if let Some(e) = self.err {
            return Err(e);
        }
        if self.size == 0 && !self.grow(0) {
            return Err(self.err.unwrap_or(HeapError::OutOfMemory));
        }
        let h = self.heap;
        let (cell, len) = (self.cell, self.len);
        let size = (DATA + (len << self.shift) + 7) & !7;
        let a = &mut h.arena;
        if cell + self.size == a.len() {
            // The last cell: the room it does not need goes back (still zeros).
            a.give_back(cell + size);
            a.set(cell, Header::SIZE, size);
        }
        let kind = [CellKind::Str8, CellKind::Str16][self.shift as usize];
        a.set(cell, Header::KIND, kind as u8);
        a.set(cell, Str8::LEN, len);
        h.charge_alloc(size)?;
        if h.arena.len() >= h.gc_threshold {
            h.gc_pending = true;
        }
        Ok(Str(cell))
    }
}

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

impl Heap {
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
    pub(crate) fn push_latin1(&mut self, units: &[u8]) {
        for &c in units {
            self.push(u16::from(c));
        }
    }

    /// Appends units.
    pub(crate) fn push_units(&mut self, units: &[u16]) {
        for &c in units {
            self.push(c);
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

#[cfg(test)]
mod tests {
    use crate::heap::{Heap, HeapError};

    fn units(h: &Heap, s: crate::value::Str) -> alloc::vec::Vec<u16> {
        h.str_to_utf16(s).unwrap()
    }

    #[test]
    fn builds_one_byte_then_widens_in_place() {
        let mut h = Heap::new().unwrap();
        let mut b = h.build();
        for i in 0..300u16 {
            b.push(b'a' as u16 + i % 26);
        }
        b.push(0x20AC);
        b.push_latin1(b"xyz");
        let s = b.finish().unwrap();
        assert!(h.str_is_two_byte(s));
        let u = units(&h, s);
        assert_eq!(u.len(), 304);
        assert_eq!(
            (u[0], u[299], u[300], u[303]),
            (b'a' as u16, b'a' as u16 + 299 % 26, 0x20AC, b'z' as u16)
        );
        // The last cell, no larger than it needs.
        assert_eq!(s.0 + h.cell_size(s.0), h.arena().len());
        h.verify().unwrap();
        // One-byte units stay one byte.
        let mut b = h.build();
        b.push_latin1(b"\xe9t\xe9");
        let s = b.finish().unwrap();
        assert!(!h.str_is_two_byte(s));
        assert_eq!(h.str_to_string(s), "été");
    }

    #[test]
    fn an_empty_build_is_the_empty_string() {
        let mut h = Heap::new().unwrap();
        let s = h.build().finish().unwrap();
        assert_eq!(h.str_len(s), 0);
        h.verify().unwrap();
    }

    /// Something allocated meanwhile: the units move to the top at the next growth, the
    /// old cell is garbage, the heap stays valid.
    #[test]
    fn moves_when_no_longer_the_last_cell() {
        let mut h = Heap::new().unwrap();
        let mut b = h.build();
        b.push_latin1(b"abc");
        let other = b.heap.alloc_latin1(b"other").unwrap();
        for _ in 0..200 {
            b.push(b'x' as u16);
        }
        b.push(0x3A3);
        let s = b.finish().unwrap();
        assert!(s.0 > other.0);
        let u = units(&h, s);
        assert_eq!(u.len(), 204);
        assert_eq!(
            &u[..4],
            &[b'a' as u16, b'b' as u16, b'c' as u16, b'x' as u16]
        );
        assert_eq!(u[203], 0x3A3);
        assert_eq!(h.str_to_string(other), "other");
        h.verify().unwrap();
        // A builder dropped half way leaves a valid heap too.
        let mut b = h.build();
        b.push_latin1(b"left behind");
        drop(b);
        h.alloc_latin1(b"next").unwrap();
        h.verify().unwrap();
    }

    #[test]
    fn past_the_cap_is_out_of_memory_and_gives_the_cell_back() {
        let mut h = Heap::with_limit(1 << 20).unwrap();
        let before = h.arena().len();
        let mut b = h.build();
        for _ in 0..(1 << 20) {
            b.push(b'x' as u16);
        }
        assert_eq!(b.error(), Some(HeapError::OutOfMemory));
        assert_eq!(b.finish(), Err(HeapError::OutOfMemory));
        assert_eq!(h.arena().len(), before);
        h.verify().unwrap();
    }
}

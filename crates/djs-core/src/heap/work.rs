//! The work counter (0289): fuel owed for what leaf primitives did.
//!
//! Fuel bounds a run's CPU time, so every native operation must pay for its work, not a
//! flat amount per call: `a.join()` of a million elements, `s.indexOf(c)` over a million
//! code units or `new Set(a)` cost what they do. The primitives that do work in
//! proportion to their input (allocation, string search and comparison, element and key
//! loops, moves of element ranges) add to the counter; they have only the heap, not the
//! interpreter's fuel. The interpreter takes the counter into its fuel after every leaf
//! call and before every fuel check ([`Heap::take_work`]), so the charge is
//! deterministic: where it is taken depends only on the program, never on where a fuel
//! slice ends, on a collection or on an image.
//!
//! The counter is in sixteenths of a unit of fuel, so that a primitive that handles one
//! element or a few code units can charge for them, and a loop of them adds up. The
//! interpreter takes whole units; the fraction stays in the counter, and a run that
//! stops carries it in its fuel debt, so the total does not depend on where the
//! counter was taken or where a slice ended.
//!
//! A fast path that declines charges nothing (the general path does the work again and
//! pays for it), and a comparison or hash of a few units is free (the tier-0 loop
//! compares short strings itself): so the loop and the general path charge the same.
//!
//! Collections charge nothing (the counter is saved around them), and neither do
//! suspension records (allocated between `begin_unbudgeted` and `end_unbudgeted`): both
//! depend on the schedule. Atom interning compares strings uncharged too: whether an atom
//! is still there to compare with depends on the collections.

use super::{Heap, HeapError};

/// Sixteenths of a unit of fuel: the counter's unit.
const SHIFT: u32 = 4;
/// An allocation's first bytes are free: the instruction or call that allocates pays
/// for a small cell.
pub(crate) const ALLOC_FREE: u32 = 64;
/// Bytes allocated (written or zeroed) per unit of fuel, beyond [`ALLOC_FREE`].
pub(crate) const ALLOC_BYTES: u32 = 32;
/// Code units scanned or compared per unit of fuel (D1561's rate for string work).
pub(crate) const UNITS: u32 = 16;
/// Elements or keys visited or moved per unit of fuel (the dense loops' rate, D1801;
/// one since 0319: a copy into a new buffer takes 1-10 ns an element in wasm).
pub(crate) const ELEMENTS: u32 = 1;
/// The units of two strings a comparison or a hash reads for free: [`equal_blocks`]'
/// block.
pub(crate) const FREE_COMPARE: u32 = 256;
/// Small work is free, as a small allocation is: the call that does it pays (4 units of
/// fuel at least), and a charge of a fraction of a unit per call would only make the
/// tier-0 loop leave for a safepoint every few calls to take it. A scan of up to this
/// many code units...
pub(crate) const FREE_UNITS: usize = 64;
/// ... and a loop over up to this many elements.
pub(crate) const FREE_ELEMENTS: usize = 16;
/// The host's interrupt is polled every `1 << POLL_SHIFT` units of a leaf's work and of
/// a run's fuel (0320: 64K units, about 0.1 ms).
pub(crate) const POLL_SHIFT: u32 = 16;
pub(crate) const POLL: i64 = 1 << POLL_SHIFT;
/// The steps a long loop pays for at once ([`Heap::charge_ahead`]).
pub(crate) const CHUNK: usize = 4096;
/// An element's sixteenths at [`ELEMENTS`].
pub(crate) const ELEMENT: u64 = 16 / ELEMENTS as u64;

/// What the long loops of leaf builtins charge per step, in sixteenths of a unit
/// (0319): calibrated in the shipped wasm module against the tight loop (about 1.5 ns
/// per unit of fuel, warm), where the primitives' rates above would leave them far
/// cheaper than they run. A loop charges as it goes, so that a budget's end stops it
/// within a step.
pub(crate) mod per {
    /// A sort's step: a comparison of two strings' units and the move of an element
    /// (the default sort, ~20 ns).
    pub(crate) const SORT_STEP: u64 = 16 * 12;
    /// A step of a numeric sort (a typed array's, ~4 ns).
    pub(crate) const SORT_STEP_NUMBER: u64 = 16 * 3;
    /// A Number made into a string by a loop over many (a sort's keys, a join's
    /// elements, ~25 ns).
    pub(crate) const NUMBER_TO_STRING: u64 = 16 * 16;
    /// A string a loop makes and stores (a split's piece, ~20-50 ns).
    pub(crate) const PIECE: u64 = 16 * 16;
    /// A one-unit piece (`split('')`'s, the strings shared, ~5 ns).
    pub(crate) const UNIT_PIECE: u64 = 16 * 4;
    /// A string a join copies (~10 ns).
    pub(crate) const JOIN_PIECE: u64 = 16 * 6;
    /// A value `JSON.parse` makes and stores (~20 ns), a property key it reads (~40 ns),
    /// an object or array it builds (more).
    pub(crate) const JSON_VALUE: u64 = 16 * 12;
    pub(crate) const JSON_KEY: u64 = 16 * 24;
    pub(crate) const JSON_CONTAINER: u64 = 16 * 48;
    /// A value `JSON.stringify` writes (~15 ns).
    pub(crate) const JSON_WRITE: u64 = 16 * 12;
    /// An element a `Set` or `Map` constructor hashes and adds (~100 ns).
    pub(crate) const COLLECTION_ADD: u64 = 16 * 64;
    /// A property key made a value and stored (`Object.keys`, ~40 ns).
    pub(crate) const KEY: u64 = 16 * 24;
    /// A match `replace` or `replaceAll` replaces (~90 ns).
    pub(crate) const REPLACE: u64 = 16 * 48;
    /// An element stored into a new array one at a time (a slice's, ~20 ns).
    pub(crate) const STORE: u64 = 16 * 12;
    /// An element `fill` stores (~6 ns; more where it fills holes).
    pub(crate) const FILL: u64 = 16 * 4;
}

// The wasm host's interrupt poll, the module's one import (0320, D3880): nonzero to stop
// the run.
#[cfg(import_interrupt)]
#[allow(unsafe_code)]
#[link(wasm_import_module = "env")]
unsafe extern "C" {
    fn djs_interrupt() -> i32;
}

#[cfg(import_interrupt)]
#[allow(unsafe_code)]
fn host_interrupt() -> bool {
    // SAFETY: the import takes no arguments and returns an integer.
    unsafe { djs_interrupt() != 0 }
}

/// The sixteenths an allocation of `size` bytes costs, past [`ALLOC_FREE`].
#[inline(always)]
fn alloc16(size: u32) -> u64 {
    u64::from(size - ALLOC_FREE) * 16 / u64::from(ALLOC_BYTES)
}

/// The work counter and the budget's limit as [`Heap::pause_work`] saved them.
pub(crate) type WorkPause = (u64, u64);

impl Heap {
    /// Adds `n` sixteenths of a unit of fuel; `Err(OutOfFuel)` once the counter passes
    /// the armed limit ([`Heap::arm_budget`]). The one check of the budget's end in the
    /// heap: a host interrupt poll belongs here too. (Out of line, as the charges below
    /// but the allocation's and a loop's chunk: the charges are many and small, the code
    /// size counts.)
    #[inline(never)]
    fn charge16(&self, n: u64) -> Result<(), HeapError> {
        // (Saturating: 2^60 units of fuel is beyond any budget.)
        let old = u64::from_le_bytes(self.work.get());
        let w = old.saturating_add(n);
        self.work.set(w.to_le_bytes());
        if w > u64::from_le_bytes(self.work_limit.get()) {
            return Err(HeapError::OutOfFuel);
        }
        // Every POLL units of work, the host's interrupt poll (0320).
        if (old ^ w) >> (POLL_SHIFT + SHIFT) != 0 && self.interrupt_requested() {
            return Err(HeapError::Interrupted);
        }
        Ok(())
    }

    /// Whether the host's interrupt poll says stop.
    #[cold]
    #[inline(never)]
    pub(crate) fn interrupt_requested(&self) -> bool {
        #[cfg(import_interrupt)]
        {
            host_interrupt()
        }
        #[cfg(not(import_interrupt))]
        {
            self.interrupt.is_some_and(|f| f())
        }
    }

    /// Charges a scan, comparison or copy of `n` code units.
    #[inline(never)]
    pub(crate) fn charge_units(&self, n: usize) -> Result<(), HeapError> {
        if n > FREE_UNITS {
            return self.charge16((n as u64) * u64::from(16 / UNITS));
        }
        Ok(())
    }

    /// Charges a loop over `n` elements or keys, or a move of `n` elements.
    #[inline(never)]
    pub(crate) fn charge_elements(&self, n: usize) -> Result<(), HeapError> {
        if n > FREE_ELEMENTS {
            return self.charge16((n as u64) * u64::from(16 / ELEMENTS));
        }
        Ok(())
    }

    /// Charges `n` sixteenths of a unit of fuel, however small: the steps of a long loop
    /// that charges as it goes (a sort's comparisons), whose single steps are below the
    /// free amounts.
    #[inline(always)]
    pub(crate) fn charge_sixteenths(&self, n: u64) -> Result<(), HeapError> {
        self.charge16(n)
    }

    /// Charges step `i` of a loop `cost` sixteenths ([`per`]); its first
    /// [`FREE_ELEMENTS`] steps are free, as a short loop is (the call pays).
    #[inline(never)]
    pub(crate) fn charge_step(&self, i: usize, cost: u64) -> Result<(), HeapError> {
        if i >= FREE_ELEMENTS {
            return self.charge16(cost);
        }
        Ok(())
    }

    /// For step `i` of a loop of `n` cheap steps (an element moved): pays `cost`
    /// sixteenths for each of the next [`CHUNK`] steps ahead of them, every [`CHUNK`]
    /// steps (0319: a long loop stops within a chunk, and one charge per chunk keeps the
    /// steps cheap). A loop of [`FREE_ELEMENTS`] steps or fewer is free; one that ends
    /// early has paid for the rest of its chunk.
    #[inline(always)]
    pub(crate) fn charge_ahead(&self, i: usize, n: usize, cost: u64) -> Result<(), HeapError> {
        if n > FREE_ELEMENTS && i.is_multiple_of(CHUNK) {
            return self.charge_chunk(n - i, cost);
        }
        Ok(())
    }

    #[inline(never)]
    fn charge_chunk(&self, rest: usize, cost: u64) -> Result<(), HeapError> {
        self.charge16(rest.min(CHUNK) as u64 * cost)
    }

    /// Charges `n` steps of `cost` sixteenths, the first [`FREE_ELEMENTS`] free.
    #[inline(never)]
    pub(crate) fn charge_steps(&self, n: usize, cost: u64) -> Result<(), HeapError> {
        if n > FREE_ELEMENTS {
            return self.charge16((n - FREE_ELEMENTS) as u64 * cost);
        }
        Ok(())
    }

    /// Charges an allocation of `size` bytes (a small one, the most, costs a compare),
    /// before it is made: one past the budget's end is never zeroed or written (0319).
    #[inline(always)]
    pub(crate) fn charge_alloc(&self, size: u32) -> Result<(), HeapError> {
        if size > ALLOC_FREE {
            return self.charge16(alloc16(size));
        }
        Ok(())
    }

    /// Gives back [`Heap::charge_alloc`]'s charge of an allocation that failed: one at
    /// the cap charges nothing, and the instruction's retry after a collection pays once.
    #[cold]
    pub(crate) fn refund_alloc(&self, size: u32) {
        if size > ALLOC_FREE {
            let w = u64::from_le_bytes(self.work.get()).saturating_sub(alloc16(size));
            self.work.set(w.to_le_bytes());
        }
    }

    /// The whole units of fuel owed, taken from the counter; the fraction of a unit
    /// stays, so that the sum does not depend on where the interpreter takes it. Out of
    /// line: the tier-0 loop takes it after every call into the heap.
    #[inline(never)]
    pub(crate) fn take_work(&self) -> i64 {
        let w = u64::from_le_bytes(self.work.get());
        self.work.set((w & ((1 << SHIFT) - 1)).to_le_bytes());
        // (Within i64: the counter saturates far below 2^63 sixteenths in practice.)
        (w >> SHIFT).min(i64::MAX as u64) as i64
    }

    /// Whether a whole unit of fuel is owed: [`Heap::take_work`] would take some.
    #[inline(always)]
    pub(crate) fn work_owed(&self) -> bool {
        u64::from_le_bytes(self.work.get()) >> SHIFT != 0
    }

    /// The fraction of a unit left after [`Heap::take_work`], in sixteenths; clears the
    /// counter. A run that stops carries it in its debt (D1740).
    pub(crate) fn take_fraction(&self) -> u32 {
        (u64::from_le_bytes(self.work.replace([0; 8])) & ((1 << SHIFT) - 1)) as u32
    }

    /// The counter as it is: saved around work that must charge nothing.
    #[inline(always)]
    pub(crate) fn work_mark(&self) -> u64 {
        u64::from_le_bytes(self.work.get())
    }

    /// Puts back a [`Heap::work_mark`].
    #[inline(always)]
    pub(crate) fn work_reset(&self, mark: u64) {
        self.work.set(mark.to_le_bytes());
    }

    /// Arms the budget's end for a leaf call (0319): its work may come to `allowance`
    /// units of fuel (what the run has left, the work owed so far included), and a charge
    /// past that fails with `OutOfFuel`. False, and nothing changed, inside another leaf
    /// call that armed it: the outermost one has the exact fuel. [`Heap::disarm_budget`]
    /// ends it.
    #[inline(always)]
    pub(crate) fn arm_budget(&self, allowance: i64) -> bool {
        if self.work_limit.get() != [0xFF; 8] {
            return false;
        }
        let limit = (allowance.max(0) as u64).saturating_mul(1 << SHIFT);
        self.work_limit.set(limit.to_le_bytes());
        true
    }

    /// Ends [`Heap::arm_budget`]: whether the work passed the limit (so that a leaf that
    /// dropped the error stops too).
    #[inline(always)]
    pub(crate) fn disarm_budget(&self) -> bool {
        let limit = u64::from_le_bytes(self.work_limit.replace([0xFF; 8]));
        u64::from_le_bytes(self.work.get()) > limit
    }

    /// Saves the counter and the limit and lifts the limit: work that charges nothing
    /// (a collection, a suspension record) and must not fail for the budget either.
    #[inline(always)]
    pub(crate) fn pause_work(&self) -> WorkPause {
        (
            self.work_mark(),
            u64::from_le_bytes(self.work_limit.replace([0xFF; 8])),
        )
    }

    /// Ends [`Heap::pause_work`].
    #[inline(always)]
    pub(crate) fn resume_work(&self, (work, limit): WorkPause) {
        self.work_reset(work);
        self.work_limit.set(limit.to_le_bytes());
    }
}

/// The length of the equal prefix of `x` and `y` in whole blocks: what a comparison of
/// the two is charged for. The caller compares the rest, where a difference is within
/// the first block (or the shorter string ends), so it costs a constant at most.
#[inline]
pub(crate) fn equal_blocks(x: &[u8], y: &[u8]) -> usize {
    const BLOCK: usize = FREE_COMPARE as usize;
    let n = x.len().min(y.len());
    let mut i = 0;
    while i + BLOCK <= n && x[i..i + BLOCK] == y[i..i + BLOCK] {
        i += BLOCK;
    }
    i
}

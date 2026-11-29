//! The heap: all VM state in one position-independent arena (ARCH "The Core Idea").
//!
//! - [`arena`]: the byte buffer, bounds-checked access, the memory cap.
//! - [`layout`] and [`cells`]: the layout description. Every cell kind and its fields are
//!   declared once in `cells.rs`; accessors, the layout table and the trace description
//!   are generated from it.
//! - [`string`], [`atom`], [`object`]: strings (Latin-1, UTF-16, ropes), atoms and symbols,
//!   objects with properties and dense elements.
//! - [`walk`]: the cell walker, tracing and heap verification.
//!
//! # Conventions
//!
//! - References are `u32` arena offsets of a cell start; 0 is null. Cells are 8-aligned.
//! - The arena is little-endian, contains no host pointers, and can be copied byte for byte
//!   into a fresh [`Heap`] ([`Heap::from_bytes`]): that is an image.
//! - Allocation never collects. It bumps, may fail with [`HeapError::OutOfMemory`], and
//!   sets [`Heap::gc_pending`] once the heap has grown past its threshold. Rust locals
//!   holding references stay valid until the next [`Heap::collect`], which the owner calls
//!   only at safepoints (ARCH "Generated state machines"). Across a collection, only
//!   [`Handle`]s and the arena's own roots survive.
//! - Allocated memory is zeroed, and zero is a valid non-reference state for every traced
//!   field, so a cell can be traced at any point after allocation.
//!
//! # Roots
//!
//! The [`Roots`] cell lives at offset 0 and holds everything the GC starts
//! from: the atom table, the realm, the [`handle`] table, and (once they exist) the value
//! stack, the job queue and the pending host call table. Rust code holds no roots: the
//! interpreter (0006) keeps live values on the arena value stack, and the embedder holds
//! values through the handle table. A copying GC copies the roots cell first and then
//! scans the to-space linearly from 0 (Cheney), so the roots cell is traced like any
//! other cell.

pub mod arena;
mod arrays;
pub mod atom;
pub mod bigint;
pub(crate) mod build;
pub mod cells;
pub mod collection;
mod compact;
pub(crate) use compact::IMAGE_STACK;
mod compactor;
mod fail;
mod frozen;
pub mod gc;
pub mod handle;
pub mod layout;
pub mod object;
pub mod proxy;
pub mod shape;
pub mod string;
pub mod typed;
pub mod walk;
pub mod weakref;
pub(crate) mod work;

use core::fmt;

pub use arena::Arena;
pub use atom::{Atom, atoms};
pub use cells::CellKind;
pub use gc::GcStats;
pub use handle::Handle;
pub use layout::Ref;
pub use object::{
    CLASSES, ClassSlots, ConstSet, Lookup, ObjectClass, PropFlags, Property, PropertyDescriptor,
    RecordSchema, SlotKind, record_schema,
};
pub use string::StrView;

use cells::{Header, Roots};

use crate::value::Value;

/// Size of the cell header in bytes.
pub const HEADER_SIZE: u32 = 8;

/// Rounds up to a multiple of 8.
#[inline]
pub const fn align8(n: u32) -> u32 {
    (n + 7) & !7
}

/// Errors from heap operations that the caller turns into JS exceptions or a VM status.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum HeapError {
    /// The arena hit its memory cap: a JS `InternalError: out of memory`, a function of
    /// the program and the cap (D1600).
    OutOfMemory,
    /// The host could not provide memory below the cap (arena growth, the collector's
    /// to-space): not the program's doing, so not catchable (D1690). The run ends with
    /// `Status::HostOutOfMemory`.
    HostOutOfMemory,
    /// A string would exceed [`string::MAX_LEN`] code units (a RangeError in JS).
    StringTooLong,
    /// An array length that is not a valid `u32` Number (a RangeError in JS).
    InvalidArrayLength,
    /// A leaf call's work passed the end of the run's fuel budget (0319): not
    /// catchable, the run ends out of fuel.
    OutOfFuel,
    /// The host's interrupt poll said stop (0320): not catchable, the run ends and the
    /// call is abandoned.
    Interrupted,
}

impl HeapError {
    /// The Display form.
    pub fn as_str(self) -> &'static str {
        match self {
            HeapError::OutOfMemory => "out of memory",
            HeapError::HostOutOfMemory => "out of host memory",
            HeapError::StringTooLong => "invalid string length",
            HeapError::InvalidArrayLength => "invalid array length",
            HeapError::OutOfFuel => "out of fuel",
            HeapError::Interrupted => "interrupted",
        }
    }
}

impl fmt::Display for HeapError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Why a heap image was rejected by [`Heap::from_bytes`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LoadError {
    /// Bad magic, wrong layout version, or a malformed root cell.
    BadHeader,
    /// The image is larger than the memory cap.
    TooLarge,
    /// The cell structure is broken (see [`walk::VerifyError`]).
    Corrupt(walk::VerifyError),
    /// A VM image of another djs build (`Roots::BUILD`, D3641): its build hash.
    OtherBuild(u32),
}

impl LoadError {
    /// The Display form, built without core::fmt (D2339).
    pub fn text(&self) -> alloc::string::String {
        match self {
            LoadError::BadHeader => "not a djs heap image of this layout".into(),
            LoadError::TooLarge => "the image is larger than the memory limit".into(),
            LoadError::Corrupt(e) => crate::detail::detail("corrupt heap image", e),
            LoadError::OtherBuild(found) => crate::text::cat!(
                "the image is from another djs build (",
                crate::text::hex(*found, 8),
                "; this build: ",
                crate::text::hex(crate::vm::BUILD_HASH, 8),
                ")"
            ),
        }
    }
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text())
    }
}

/// The out-of-memory reserve for a cap (D1600): 1/32 of it, at most 1 MiB.
fn reserve_for(limit: u32) -> u32 {
    (limit / 32).min(1 << 20) & !7
}

/// The default memory cap: the whole `u32` offset space.
pub const DEFAULT_LIMIT: usize = arena::MAX_ARENA as usize;

/// The VM heap. All state is in the arena; this struct only adds methods.
pub struct Heap {
    arena: Arena,
    /// Allocation sets `gc_pending` once the arena reaches this size. A copy of
    /// `Roots::GC_THRESHOLD` (D1601), kept here for the allocation fast path.
    gc_threshold: u32,
    gc_pending: bool,
    /// The memory cap. The arena's own limit is `hard_limit - reserve` while the
    /// out-of-memory reserve is closed, and `hard_limit` while it is open (D1600).
    hard_limit: u32,
    reserve: u32,
    /// The frozen-builtins mode's boundary (D2304): `Roots::BASE_END` while the mode is
    /// on, else 0. A copy kept current by `refresh_frozen`, so that the check on every
    /// property write is one compare.
    frozen_end: u32,
    /// The write gate's boundary (D3290): `Roots::BASE_END` while a write below it must be
    /// refused (frozen builtins) or must set the [`cells::ROOT_PREFIX_WRITTEN`] latch (not
    /// set yet), else 0. Kept by `refresh_frozen`; one compare on every property write.
    gate_end: u32,
    /// The primary composites of Unicode normalization, derived on first use and kept
    /// for the VM's lifetime (D2338). Not part of the image.
    #[cfg(feature = "unicode-normalization")]
    pub(crate) compositions: crate::unicode::normalize::Compositions,
    /// The prefix as it was when the barrier was armed (debug builds, D2065): what
    /// [`Heap::check_prefix`] compares against, for writes that bypass `Arena::write`.
    #[cfg(debug_assertions)]
    prefix_copy: Option<alloc::vec::Vec<u8>>,
    /// The barrier is armed without frozen builtins (`VmOptions::prefix_barrier`).
    barrier_forced: bool,
    /// The elastic stack (D3280, `compiler::elastic`). `stack_deep`: compiles may nest
    /// to the full limits (the parser's and the regexp parser's), else only to the small
    /// stack's; `stack_need`: a compile went past those; `stack_elastic`: the host runs
    /// such a compile again on a larger stack, instead of the compile running again at
    /// once on the same one (native builds).
    pub(crate) stack_deep: bool,
    pub(crate) stack_need: bool,
    pub(crate) stack_elastic: bool,
    /// The Unicode property and normalization tables (D3350): built in, or what the host
    /// handed over (`Vm::set_tables`). `tables_need`: the families (`unicode::PROPS`,
    /// `unicode::NORM`) a compile or instruction stopped for.
    #[cfg(feature = "regexp-unicode-props")]
    pub(crate) props: Option<&'static [u8]>,
    #[cfg(feature = "unicode-normalization")]
    pub(crate) norm: Option<&'static [u8]>,
    pub(crate) tables_need: u8,
    /// How the last run ended where it abandoned the call: 1 at its fuel budget inside a
    /// leaf call (0319, `Vm::ended_at_budget`), 2 on the host's interrupt (0320,
    /// `Vm::interrupted`), else 0.
    pub(crate) ended: u8,
    /// Fuel owed for the work of leaf primitives, which the interpreter takes into its
    /// fuel (`work.rs`, 0289): a little-endian u64, saturating. Zero between runs: not
    /// part of the image. A `Cell`, so that the primitives that only read the heap
    /// (comparisons, searches) charge too; bytes, and the last fields, so that they go
    /// after the others and move none of them (the code addresses every field).
    work: core::cell::Cell<[u8; 8]>,
    /// The counter's limit while a leaf call runs under a budget (0319,
    /// [`Heap::arm_budget`]); all ones otherwise.
    work_limit: core::cell::Cell<[u8; 8]>,
    /// The host's interrupt poll (`Vm::set_interrupt`, 0320): asked every [`work::POLL`]
    /// units of a leaf's work and every [`work::POLL`] units of a run's fuel. (Not
    /// sticky here: the host's poll stays true until it has seen the run end.)
    #[cfg(not(import_interrupt))]
    pub(crate) interrupt: Option<fn() -> bool>,
    /// Test hook: make the next collection fail to reserve its to-space.
    #[cfg(test)]
    pub(crate) fail_next_gc_reserve: bool,
    /// Test statistics (0083): conversions to dictionary mode by reason (`object::Dict`).
    #[cfg(test)]
    pub(crate) dict_reasons: [u32; 6],
}

impl Heap {
    /// The Unicode property tables, if built in or handed over (D3350).
    pub(crate) fn unicode_props(&self) -> Option<&'static [u8]> {
        #[cfg(feature = "regexp-unicode-props")]
        return self.props;
        #[cfg(not(feature = "regexp-unicode-props"))]
        None
    }

    /// Stops the current compile or instruction for the tables of `family` (D3350), if
    /// the host hands them over (with the elastic stack): the fault the caller returns,
    /// before any effect. `None`: it cannot stop; the caller goes on without them.
    pub(crate) fn need_tables(&mut self, family: u8) -> Option<crate::interp::conv::Fault> {
        self.stack_elastic.then(|| {
            self.tables_need |= family;
            crate::interp::conv::Fault::need_stack()
        })
    }

    /// A fresh heap with the default memory cap.
    pub fn new() -> Result<Heap, HeapError> {
        Heap::with_limit(DEFAULT_LIMIT)
    }

    /// A fresh heap: the roots cell, the atom table with the well-known atoms and the
    /// well-known symbols.
    pub fn with_limit(limit: usize) -> Result<Heap, HeapError> {
        let mut heap = Heap::over(Arena::new(limit));
        let roots = heap.alloc_cell(CellKind::Roots, Roots::LAYOUT.min_size)?;
        debug_assert_eq!(roots, 0);
        heap.arena.set(0, Roots::MAGIC, cells::MAGIC);
        heap.arena.set(0, Roots::VERSION, cells::LAYOUT_HASH);
        heap.arena.set(0, Roots::REALM, Value::UNDEFINED);
        let t = heap.gc_threshold;
        heap.set_gc_threshold(t);
        heap.init_atoms()?;
        Ok(heap)
    }

    /// Restores a heap from an image produced by [`Heap::bytes`] of the same build. The
    /// whole image is verified (cell structure and every reference).
    pub fn from_bytes(bytes: alloc::vec::Vec<u8>, limit: usize) -> Result<Heap, LoadError> {
        let heap = Heap::from_bytes_trusted(bytes, limit)?;
        heap.verify().map_err(LoadError::Corrupt)?;
        Ok(heap)
    }

    /// Like [`Heap::from_bytes`] but checks only the header, not every cell: for images
    /// that cannot be corrupt, such as the base image embedded at build time (verified
    /// when it was built). Restoring the 36 KB base takes 8 µs with verification and
    /// 1 µs without (D1321). Still memory safe: a bad cell is a panic, not UB.
    pub fn from_bytes_trusted(bytes: alloc::vec::Vec<u8>, limit: usize) -> Result<Heap, LoadError> {
        let heap = Heap::over(Arena::from_bytes(bytes, limit));
        let a = &heap.arena;
        if a.len() > heap.hard_limit {
            return Err(LoadError::TooLarge);
        }
        if (a.len() as usize) < Roots::LAYOUT.min_size as usize
            || !a.len().is_multiple_of(8)
            || a.get(0, Header::KIND) != CellKind::Roots as u8
            || a.get(0, Roots::MAGIC) != cells::MAGIC
            || a.get(0, Roots::VERSION) != cells::LAYOUT_HASH
        {
            return Err(LoadError::BadHeader);
        }
        Ok(heap)
    }

    /// The arena capacity a heap restored from an image of `image_len` bytes reserves
    /// (D1942, D2541, D3141): the image, rounded up to whole wasm pages. A host can stage
    /// the image in a buffer of this capacity, which becomes the arena without growing
    /// again (`djs_image_staging`). The arena grows from there on demand; in wasm it stays
    /// at the end of memory and grows in place, so any room reserved up front only held
    /// pages an idle VM never touches.
    pub fn image_capacity(image_len: usize, limit: usize) -> usize {
        const PAGE: usize = 64 << 10;
        let hard = (limit.min(arena::MAX_ARENA as usize) & !7).max(image_len);
        image_len.next_multiple_of(PAGE).min(hard)
    }

    /// The builtin prefix (`Roots::BASE_END`) of a heap image: 0 without one.
    pub fn image_base_end(image: &[u8]) -> u32 {
        let at = Roots::BASE_END.offset as usize;
        image
            .get(at..at + 4)
            .map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn over(arena: Arena) -> Heap {
        let hard_limit = arena.limit();
        let mut heap = Heap {
            arena,
            gc_threshold: 0,
            gc_pending: false,
            hard_limit,
            reserve: reserve_for(hard_limit),
            frozen_end: 0,
            gate_end: 0,
            #[cfg(feature = "unicode-normalization")]
            compositions: Default::default(),
            #[cfg(debug_assertions)]
            prefix_copy: None,
            barrier_forced: false,
            stack_deep: false,
            stack_need: false,
            stack_elastic: false,
            #[cfg(feature = "regexp-unicode-props")]
            props: crate::unicode::builtin_props(),
            #[cfg(feature = "unicode-normalization")]
            norm: crate::unicode::builtin_norm(),
            tables_need: 0,
            ended: 0,
            work: core::cell::Cell::new([0; 8]),
            work_limit: core::cell::Cell::new([0xFF; 8]),
            #[cfg(not(import_interrupt))]
            interrupt: None,
            #[cfg(test)]
            fail_next_gc_reserve: false,
            #[cfg(test)]
            dict_reasons: [0; 6],
        };
        heap.apply_reserve();
        if heap.arena.len() >= Roots::LAYOUT.min_size {
            let len = heap.arena.len() as usize;
            heap.arena
                .reserve_total(Heap::image_capacity(len, hard_limit as usize) as u32);
        }
        heap.refresh_frozen();
        heap
    }

    /// Whether the out-of-memory reserve is open (`Roots::FLAGS`, so an image keeps
    /// it).
    pub fn memory_reserve_open(&self) -> bool {
        self.arena.len() >= Roots::LAYOUT.min_size
            && self.arena.get(0, Roots::FLAGS) & cells::ROOT_RESERVE_OPEN != 0
    }

    /// Sets the arena's cap and the GC threshold from the reserve state.
    fn apply_reserve(&mut self) {
        let limit = if self.memory_reserve_open() {
            self.hard_limit
        } else {
            self.hard_limit - self.reserve
        };
        self.arena.set_limit(limit);
        // A restored image keeps the threshold it had (the same collection points as
        // without the restore), unless it is beyond what this cap allows.
        let fresh = gc::next_threshold(self.arena.len(), self.base_end(), self.arena.limit());
        let stored = self.stored_gc_threshold();
        let t = if stored == 0 {
            fresh
        } else {
            stored.min(fresh)
        };
        self.set_gc_threshold(t);
        self.gc_pending = self.arena.len() >= self.gc_threshold;
    }

    fn stored_gc_threshold(&self) -> u32 {
        if self.arena.len() >= Roots::LAYOUT.min_size {
            self.arena.get(0, Roots::GC_THRESHOLD)
        } else {
            0
        }
    }

    /// Sets the GC threshold from the live size as a collection would (`next_threshold`).
    pub fn reset_gc_threshold(&mut self) {
        let t = gc::next_threshold(self.arena.len(), self.base_end(), self.arena.limit());
        self.set_gc_threshold(t);
    }

    /// Sets the GC threshold, in the roots cell too (D1601).
    pub(crate) fn set_gc_threshold(&mut self, t: u32) {
        self.gc_threshold = t;
        // The threshold's pages count from the prefix's end (D2544); the arena's growth
        // stops at whole wasm pages counted from offset 0, where its memory is.
        self.arena.set_target(t.saturating_add(0xFFFF) & !0xFFFF);
        if self.arena.len() >= Roots::LAYOUT.min_size {
            self.arena.set(0, Roots::GC_THRESHOLD, t);
        }
    }

    /// Opens the out-of-memory reserve (D1600): the interpreter calls this when it turns
    /// an allocation failure into an exception, so that the handlers have room to run.
    /// It closes again in the first collection that leaves twice the reserve free.
    /// Whether weak references are strong (D1680, [`cells::ROOT_WEAK_STRONG`]).
    pub fn weak_refs_strong(&self) -> bool {
        self.arena.get(0, Roots::FLAGS) & cells::ROOT_WEAK_STRONG != 0
    }

    /// Makes the WeakRefs and FinalizationRegistry cells created from now on strong (or
    /// weak again). Part of the image.
    pub fn set_weak_refs_strong(&mut self, strong: bool) {
        let f = self.arena.get(0, Roots::FLAGS);
        let f = if strong {
            f | cells::ROOT_WEAK_STRONG
        } else {
            f & !cells::ROOT_WEAK_STRONG
        };
        self.arena.set(0, Roots::FLAGS, f);
    }

    pub fn open_memory_reserve(&mut self) {
        if !self.memory_reserve_open() {
            let f = self.arena.get(0, Roots::FLAGS);
            self.arena
                .set(0, Roots::FLAGS, f | cells::ROOT_RESERVE_OPEN);
            self.apply_reserve();
        }
    }

    /// After a collection: closes the reserve if the live data left room for it.
    fn maybe_close_reserve(&mut self) {
        if self.memory_reserve_open()
            && self.arena.len() <= self.hard_limit.saturating_sub(2 * self.reserve)
        {
            let f = self.arena.get(0, Roots::FLAGS);
            self.arena
                .set(0, Roots::FLAGS, f & !cells::ROOT_RESERVE_OPEN);
            self.arena.set_limit(self.hard_limit - self.reserve);
            let t = gc::next_threshold(self.arena.len(), self.base_end(), self.arena.limit());
            self.set_gc_threshold(t);
        }
    }

    /// Starts allocating a suspension record (D1710): until [`Heap::end_unbudgeted`],
    /// allocations ignore the memory cap and do not make a collection pending. A record
    /// exists only when a fuel slice ends inside an intrinsic, so if it counted, the GC
    /// and out-of-memory points would depend on the slice size. Returns what `end`
    /// restores.
    /// It charges no fuel either (`work.rs`).
    pub(crate) fn begin_unbudgeted(&mut self) -> (u32, bool, work::WorkPause) {
        let saved = (self.arena.limit(), self.gc_pending, self.pause_work());
        self.arena.set_limit(arena::MAX_ARENA);
        saved
    }

    /// Ends [`Heap::begin_unbudgeted`].
    pub(crate) fn end_unbudgeted(&mut self, (limit, pending, work): (u32, bool, work::WorkPause)) {
        self.arena.set_limit(limit);
        self.gc_pending = pending;
        self.resume_work(work);
    }

    /// Frees the cells from `start` to `end` if they are the last ones in the arena: a
    /// suspension record that its intrinsic has read back on resuming (D1710). Then the
    /// arena is exactly as if the slice had not ended there. If anything was allocated
    /// after them (the host, between two `run`s), they stay as garbage.
    pub(crate) fn release_top(&mut self, start: u32, end: u32) {
        if self.arena.len() == end && start <= end {
            self.arena.truncate(start);
            // A full collection between the two runs made the record old: the old region
            // must not end past the arena.
            for f in [Roots::OLD_END, Roots::BASE_END] {
                if self.arena.get(0, f) > start {
                    self.arena.set(0, f, start);
                }
            }
            self.refresh_frozen();
            self.gc_pending = self.arena.len() >= self.gc_threshold;
        }
    }

    /// Arms the prefix write barrier (D2065) for a VM without frozen builtins, whose
    /// scripts are known not to change builtins (test suites); with frozen builtins it is
    /// always armed. In debug builds an armed barrier makes any write into the builtin
    /// prefix (the cells below `Roots::BASE_END`, past the roots cell) panic: `Arena::write`
    /// and its siblings check each write, and [`Heap::check_prefix`] compares the whole
    /// prefix for the paths that write through raw slices (the interpreter's hot loop).
    /// Release builds have no barrier.
    pub fn force_prefix_barrier(&mut self, on: bool) {
        self.barrier_forced = on;
        self.refresh_barrier();
    }

    /// Arms or disarms the barrier as the mode asks: on with frozen builtins or when forced,
    /// if there is a prefix. Arming takes the copy `check_prefix` compares against.
    pub(crate) fn refresh_barrier(&mut self) {
        if self.arena.len() < Roots::LAYOUT.min_size {
            return;
        }
        let end = self.base_end();
        let want = if (self.frozen_builtins() || self.barrier_forced) && end > 0 {
            end
        } else {
            0
        };
        if want == self.arena.trap_end() {
            return;
        }
        self.arena.set_trap_end(want);
        #[cfg(debug_assertions)]
        {
            self.prefix_copy = (want > 0).then(|| self.arena.bytes()[..want as usize].to_vec());
        }
    }

    /// Whether the prefix write barrier is armed.
    pub fn prefix_barrier_armed(&self) -> bool {
        self.arena.trap_end() != 0
    }

    /// Debug builds with the barrier armed: panics if any byte of the prefix (past the
    /// roots cell) differs from what it was when the barrier was armed (D2065).
    pub fn check_prefix(&self) {
        #[cfg(debug_assertions)]
        if let Some(copy) = &self.prefix_copy {
            let from = cells::Roots::LAYOUT.min_size as usize;
            let now = &self.arena.bytes()[from..copy.len()];
            if let Some(i) = now.iter().zip(&copy[from..]).position(|(a, b)| a != b) {
                panic!("the builtin prefix changed at {} (D2065)", from + i);
            }
        }
    }

    /// Runs `f` (a collection) with the barrier suspended: collections set and clear mark
    /// bits in the prefix's headers. The prefix must be as it was afterwards.
    pub(crate) fn without_barrier<T>(&mut self, f: impl FnOnce(&mut Heap) -> T) -> T {
        let end = self.arena.trap_end();
        self.arena.set_trap_end(0);
        let r = f(self);
        self.arena.set_trap_end(end);
        self.check_prefix();
        r
    }

    /// The arena bytes: a complete, position-independent image of the heap.
    #[inline]
    pub fn bytes(&self) -> &[u8] {
        self.arena.bytes()
    }

    #[inline]
    pub fn arena(&self) -> &Arena {
        &self.arena
    }

    #[inline]
    pub fn arena_mut(&mut self) -> &mut Arena {
        &mut self.arena
    }

    /// Bytes the arena can still grow by before the cap. A Rust buffer of a builtin that
    /// grows with script data stays below this (`buf::try_push`): its contents end up in
    /// the arena, at least as large, so past it the result could not be made anyway, and
    /// the buffer does not escape the cap (0318).
    #[inline]
    pub(crate) fn room(&self) -> usize {
        self.arena.limit().saturating_sub(self.arena.len()) as usize
    }

    /// Allocates a zeroed cell of at least `size` bytes and writes its header.
    pub fn alloc_cell(&mut self, kind: CellKind, size: u32) -> Result<u32, HeapError> {
        let size = align8(size.max(kind.min_size()));
        self.charge_alloc(size)?;
        let off = self
            .arena
            .alloc(size)
            .inspect_err(|_| self.refund_alloc(size))?;
        if self.arena.len() >= self.gc_threshold {
            self.gc_pending = true;
        }
        self.arena.set(off, Header::KIND, kind as u8);
        self.arena.set(off, Header::SIZE, size);
        Ok(off)
    }

    /// Like [`Heap::alloc_cell`], with `data` written at offset `at` of the cell instead
    /// of zeros (written once; see [`Arena::alloc_init`]).
    pub fn alloc_cell_init(
        &mut self,
        kind: CellKind,
        size: u32,
        at: u32,
        data: &[u8],
    ) -> Result<u32, HeapError> {
        let size = align8(size.max(kind.min_size()));
        self.charge_alloc(size)?;
        let off = self
            .arena
            .alloc_init(size, at, data)
            .inspect_err(|_| self.refund_alloc(size))?;
        if self.arena.len() >= self.gc_threshold {
            self.gc_pending = true;
        }
        self.arena.set(off, Header::KIND, kind as u8);
        self.arena.set(off, Header::SIZE, size);
        Ok(off)
    }

    /// Like [`Heap::alloc_cell_init`] with `n` bytes of data from an iterator (see
    /// [`Arena::alloc_from_iter`]).
    pub fn alloc_cell_from_iter(
        &mut self,
        kind: CellKind,
        size: u32,
        at: u32,
        n: u32,
        data: impl Iterator<Item = u8>,
    ) -> Result<u32, HeapError> {
        let size = align8(size.max(kind.min_size()));
        self.charge_alloc(size)?;
        let off = self
            .arena
            .alloc_from_iter(size, at, n, data)
            .inspect_err(|_| self.refund_alloc(size))?;
        if self.arena.len() >= self.gc_threshold {
            self.gc_pending = true;
        }
        self.arena.set(off, Header::KIND, kind as u8);
        self.arena.set(off, Header::SIZE, size);
        Ok(off)
    }

    /// The kind of the cell at `off`. Panics if the header is invalid.
    #[inline]
    pub fn cell_kind(&self, off: u32) -> CellKind {
        let k = self.arena.get(off, Header::KIND);
        CellKind::from_u8(k).unwrap_or_else(|| fail::bad_cell_kind(k, off))
    }

    #[inline]
    pub fn cell_size(&self, off: u32) -> u32 {
        self.arena.get(off, Header::SIZE)
    }

    #[inline]
    pub fn cell_flags(&self, off: u32) -> u16 {
        self.arena.get(off, Header::FLAGS)
    }

    #[inline]
    pub fn set_cell_flags(&mut self, off: u32, flags: u16) {
        self.arena.set(off, Header::FLAGS, flags)
    }

    /// The realm root value (`undefined` until a realm is created).
    pub fn realm(&self) -> Value {
        self.arena.get(0, Roots::REALM)
    }

    pub fn set_realm(&mut self, v: Value) {
        self.arena.set(0, Roots::REALM, v)
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod gc_tests;

#[cfg(test)]
mod append_tests;
#[cfg(test)]
mod hash_tests;
#[cfg(test)]
mod shape_tests;
#[cfg(test)]
mod slice_tests;

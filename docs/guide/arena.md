# The arena

Most engines spread a running program over the process: objects on a garbage-collected
heap, frames on the native stack, bytecode and job queues in the engine's own data
structures, all held together by pointers. djs keeps all of it in one contiguous array
of bytes, the **arena**. [Values](values.md) are the 64-bit words stored in it, and
[the heap](heap.md) describes the cells that make up strings and objects.

> **In short.** Everything a VM knows lives in one growable `Vec<u8>` addressed by `u32`
> offsets. Allocation bumps an offset and never collects. With no pointers in the bytes,
> a copy of the arena is a complete image of the VM, the host can read it in place, and a
> bad offset cannot reach memory outside the VM.

## Everything, in one place

The arena holds everything a suspended VM needs to resume:

- objects, strings, symbols, BigInts, shapes and property tables;
- compiled code: function templates, bytecode, constant pools, line tables;
- the **value stack** with every call frame, and the interpreter's registers, flushed
  into a cell whenever `run` returns;
- the promise job queue, the table of pending host calls and the inbox of their results;
- atoms (interned property keys), the realm with its intrinsics, and the handle table
  through which the embedder holds values.

Rust data structures (`Vec`, `Box`) hold only transient state: the compiler's working
state while it compiles, and scratch space inside one native operation. Neither survives
past a point where the VM could suspend. Native code is never referenced by pointer
either: a native builtin is an index into a static table, and a host function is a `u32`
id that the host assigned.

The arena starts with the **`Roots`** cell at offset 0. Everything live is reachable
from it:

<!-- gen:cell Roots -->
![The Roots cell](gen/cell-Roots.svg)

<!-- /gen -->

Most of its fields are references. The others are VM state that must survive an image
so that a restored VM behaves like the saved one: the GC threshold and the collector's
schedule (`OLD_END`, `MINORS`), the inline cache epoch, the shape count, the end of the
builtin prefix (`BASE_END`), the string hash key and a few flags. `VERSION` (the layout
hash) and `BUILD` (the engine build hash) keep an image out of an engine that would read
it differently ([what an image depends on](images.md#what-an-image-depends-on)).

## Cells, back to back

The arena is a sequence of **cells**. Each starts at an 8-aligned offset with an 8-byte
header, and the cells sit back to back with no gaps:

![The arena: cells back to back from offset 0, the zeroed frontier, the GC threshold and the memory cap](img/arena.svg)

The header's `size` is the size of the whole cell, so `offset + size` is the next cell,
and anyone holding the bytes can walk the heap from 0 without knowing any cell kind. The
garbage collector, the image verifier and the host all do. On the docs site, the *Heap*
tab of a live example walks the wasm VM's arena this way and counts the cells by kind,
apart from the few thousand cells of the base realm that every VM starts with:

```js live
const rows = [];
for (let i = 0; i < 1000; i++) rows.push({ id: i, name: "row " + i });
let text = "";
for (const r of rows) text += r.name + "\n";
console.log(rows.length, "rows,", text.length, "characters");
```
<!-- gen:run -->
```text
1000 rows, 7890 characters
```
<!-- /gen -->

The base cells come in two parts. The **builtin prefix** holds the builtin objects,
their code and their names: nothing writes, moves or frees it, and every VM of a build
has the same bytes there ([the base image](images.md#the-base-image)). A short **tail**
holds the cells every VM writes: the realm record, the global object, the atom table,
the value stack.

Offset 0 doubles as null, because nothing refers to the roots cell. The all-zero word is
a valid "nothing" for every traced field (the number `+0` as a value, null as a
reference), so zeroed memory is always safe for the collector to scan, and allocation
can hand out zeroed bytes that the caller fills in afterwards.

## Allocation is a bump

Allocating a cell rounds the size up to 8, checks it against the cap, moves the end of
the used region (`len`) and writes the header:

<!-- gen:excerpt crates/djs-core/src/heap/mod.rs "impl Heap" "pub fn alloc_cell(" 10 -->
[`crates/djs-core/src/heap/mod.rs`](../../crates/djs-core/src/heap/mod.rs#L563-L572), lines 563–572:

```rust
pub fn alloc_cell(&mut self, kind: CellKind, size: u32) -> Result<u32, HeapError> {
    let size = align8(size.max(kind.min_size()));
    let off = self.arena.alloc(size)?;
    self.charge_alloc(size);
    if self.arena.len() >= self.gc_threshold {
        self.gc_pending = true;
    }
    self.arena.set(off, Header::KIND, kind as u8);
    self.arena.set(off, Header::SIZE, size);
    Ok(off)
```
<!-- /gen -->

The arena keeps a **zeroed frontier** up to 16 KiB beyond `len`, so most allocations are
a compare and an add and never touch the `Vec`. Data that arrives with the allocation (a
string's bytes, a cell the collector copies) is appended at the frontier, so it is
written once.

**Allocation never collects.** Crossing the GC threshold only sets `gc_pending`, and the
collection runs at the next [safepoint](suspension.md#safepoints). Between safepoints,
Rust code can keep raw offsets in local variables without rooting them, because nothing
moves them ([the garbage collector](gc.md)).

> **Trade-off.** Collect only at safepoints. Otherwise every Rust function that
> allocates twice would have to root its first result, at hundreds of call sites. The
> cost: the arena can overshoot the threshold between safepoints, and an operation that
> hits the memory cap cannot collect and continue: it fails, and the interpreter
> collects and runs the whole instruction again.

## Growing, and the cap

The arena grows like a `Vec`, by reallocating. Wasm linear memory never shrinks, so the
peak is what a run costs, and growth is tuned to keep it low:

- **It starts small.** A VM made from an image reserves the image rounded up to whole
  64 KiB pages; a running one grows from there.
- **It grows by an eighth, up to the GC threshold.** Below the threshold each growth
  adds an eighth in whole pages instead of doubling, and never reserves past the
  threshold. Past it a collection is pending, and a growth adds half of the overshoot,
  so that little reserved memory is left unused after the collection.
- **In wasm it grows in place.** The module's allocator keeps big blocks, the arena
  among them, as runs of whole pages, and works to keep the arena at the end of memory.
  A growth then adds pages instead of copying the arena, which would hold two copies at
  once.
- **It has a cap.** The arena may grow to the embedder's memory limit minus a reserve of
  `min(cap / 32, 1 MiB)`. Reaching that point throws the catchable
  `InternalError: out of memory` and opens the reserve, so that the script's handler has
  room to run ([limits](limits.md#memory)).

When the *host* refuses memory below the cap, that is not the program's doing: the run
stops with `Status::HostOutOfMemory`, and the VM stays valid. Keeping the two apart makes
the out-of-memory point depend only on the program and the cap, which [deterministic
runs](determinism.md) rely on.

Because the arena can be reallocated, nothing outside it keeps a pointer into it across
a VM call; the host's reader takes a fresh view of wasm memory after every call.

## Offsets, not pointers

Every reference in the arena is a `u32` offset from its start: in a [value](values.md)
the payload, in a `Ref` field the whole word. That rule buys four things:

1. **An image is a copy.** The arena bytes *are* the VM. Creating a VM from the base
   image or copying one within a process needs no serializer: a restore is a check and
   a copy, with nothing to fix up ([images](images.md)).
2. **The host reads values in place**, by walking cells in wasm memory with a reader
   generated from the same layout table ([the reader](host.md#values-out-the-reader)).
3. **A bug stays inside the VM.** An offset can only name a byte of the arena. Native
   builds bounds-check every access, so a bad offset is a panic. The shipped wasm module
   skips the check, because wasm already confines every access to the instance's memory:
   a bad offset can corrupt that VM, never the host.
4. **The heap can move.** The collector slides live cells down and the arena can be
   reallocated without any outside reference going stale: the embedder holds values
   through handles, slot numbers in a table inside the arena.

> **Trade-off.** One arena of offsets over Rust-managed objects. piccolo, the model for
> djs's execution side, keeps JavaScript objects as Rust allocations behind `Gc`
> pointers, guarded by the borrow checker. That is type-safe, but the host cannot read
> such a heap, and copying a VM needs a graph serializer, against [cheap data
> passing](goals.md#cheap-data-passing) and [suspending anywhere](goals.md#suspend-anywhere).
> The cost: references are untyped, and reading the wrong field of the wrong cell is a
> bug for the verifier and the stress tests to catch, not the compiler.

> **Trade-off.** No arena bounds checks in the shipped wasm module. Wasm already
> confines every access to the instance, so the check would only turn a corrupt VM into
> a clean trap. It costs about <!--n bounds/gzip kb-->9 KB<!--/n--> of the gzipped module and <!--n bounds/instructions-median-pct .0-->24<!--/n-->% of the executed
> instructions on a typical workload, up to <!--n bounds/instructions-max-pct .0-->31<!--/n-->%, so the shipped module builds with
> the `unsafe-heap` feature. That is sound only for heaps the engine laid out itself,
> and those are the only ones it sees: it loads only its own base image and images made
> in its own process, and a [snapshot](snapshots.md) is decoded, not copied in.
> Every other build keeps the check: native builds, the docs site's module and every
> test build. All of the `unsafe` sits in one small module.

> **Trade-off.** `u32` offsets limit an arena to 4 GiB, the whole wasm32 address space
> ([wasm32 first](goals.md#wasm32-first)); a codemode VM is capped far below it.

## Where to look

- [`crates/djs-core/src/heap/arena.rs`](../../crates/djs-core/src/heap/arena.rs): the
  byte buffer, the zeroed frontier, growth and the cap.
- [`crates/djs-core/src/heap/layout/access.rs`](../../crates/djs-core/src/heap/layout/access.rs):
  the one place every field read and write goes through, checked or (with
  `unsafe-heap`) not.
- [`crates/djs-core/src/heap/mod.rs`](../../crates/djs-core/src/heap/mod.rs): `Heap`,
  allocation, the out-of-memory reserve, the conventions every heap function follows.
- [`crates/djs-core/src/heap/cells.rs`](../../crates/djs-core/src/heap/cells.rs): the
  header, the `Roots` cell and every other cell kind.
- [`crates/djs-core/src/heap/walk.rs`](../../crates/djs-core/src/heap/walk.rs): the cell
  walker and the verifier.
- [`crates/djs-wasm/src/allocator.rs`](../../crates/djs-wasm/src/allocator.rs): the wasm
  module's page allocator, which lets the arena grow in place.

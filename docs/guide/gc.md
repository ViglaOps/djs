# Garbage collector

Everything a djs VM keeps is in the arena, and the arena only grows by bumping
([the arena](arena.md)). The collector gives the memory of dead objects back, and in doing
so decides what an image contains and whether two runs of a program leave identical
heaps.

> **In short.** Collections mark what is reachable and slide the survivors down in
> allocation order, in place. Most are **minor**: the heap's prefix that holds the base
> image and whatever the host sealed is taken as live. Collections run only at
> safepoints, at a threshold stored in the heap, so where they happen depends on the
> program alone. A separate copying collector gives canonical layouts.

## Roots, handles and what is traced

All roots are in the `Roots` cell at offset 0. Its fields point at the atom table, the
realm, the value stack, the interpreter's registers, the job queue, the host call table
and the **handle table**. A handle is how Rust code or an embedder holds a value across a
collection: an index into that table, whose slots the collector traces and rewrites when
cells move. A raw value held outside the heap is an arena offset and is stale after a
collection, which is why collections happen only where no Rust code holds one
([safepoints](suspension.md#safepoints)).

The traced fields come from the layout table alone: a field declared as `Value` or `Ref`
in the cell declarations is traced, nothing else is ([one declaration for every
kind](heap.md#one-declaration-for-every-kind)). There is no per-kind tracing code to forget when a cell kind is
added, and both collectors use the same description. Frames are plain values on the value
stack, so the collector traces the stack without knowing about frames. A few kinds get
extra treatment:

- a reference to a **flattened rope** is redirected to its flat string, so the rope
  dies;
- **Map and Set** tables, whose object keys hash by offset, are rehashed after the cells
  have moved;
- **ephemeron tables**, the storage of the weak collections, are not traced like other
  cells ([below](#weak-references-and-finalization));
- inline cache slots that hold arena offsets are emptied.

## Sliding in place

A full collection makes three passes over the arena:

1. **Mark.** Starting at the `Roots` cell, every reachable cell gets a mark bit in its
   header, and its words are set in a **live bitmap**, one bit per 8 bytes. If the mark
   stack cannot grow, a cell stays marked but unscanned, and a walk over the marked cells
   finds it later. Only the set of marked cells reaches the result, so the order of
   marking cannot change it.
2. **Count.** A table with one entry per 512 bytes of arena records how many live bytes
   lie before that block. A live cell's new address is that entry plus the live words
   before it in its block, one population count of a bitmap word.
3. **Update and slide.** One walk over the marked cells in address order rewrites every
   traced field with its target's new address and moves each run of adjacent live cells
   down. Map and Set tables are rehashed last.

The bitmap and the table take about 2.3% of the arena, plus the mark stack. They live
behind the arena's last cell, in the arena's own buffer, so a collection asks the host's
allocator for nothing: in wasm, a block placed behind the arena would keep it from
growing in place. They are reserved before anything is touched, so a host that cannot
provide the room gets an error with the heap unchanged.

Because cells keep their order, the heap after a collection is the live cells in the
order they were allocated. Collecting along the way and collecting once at the end leave
the same bytes, and collecting a collected heap changes nothing. The [determinism
checks](determinism.md#the-same-program-the-same-heap) build on this.

> **Trade-off.** In-place over copying for a VM's own collections. A copying collector
> needs the old and the new arena at once, about twice the live data. Wasm memory never
> shrinks, so that peak is what every run costs. The cost of sliding: two traversals
> instead of one plus the bitmap work, and the engine carries two collectors.

## The old region

Most of a fresh VM's heap is the base image, the realm and the compiled builtins, nearly
all of it live for the VM's whole life ([the base image](images.md#the-base-image)). A
program that allocates a lot of short-lived data collects every few hundred kilobytes,
and a full collection would trace that whole base every time.

So the arena has an **old region**, a prefix `[0, B)` with B stored in the `Roots`
cell. A **minor** collection treats every old cell as live: it neither marks nor moves
them, and marks and slides only the **young** cells above B. Old cells are mutable
(scripts add globals, patch prototypes, grow the realm's tables), so the collector must
find the young cells they reference. Rather than track every write, a minor collection
reads the whole old region once:

1. **Walk.** It visits the old cells in address order. Every traced field that points at
   or above B is a root for the young cells, and its address goes on a short list.
2. **Mark, count, update, slide** as before, only over the young cells. Of the old cells,
   only the fields on the list are rewritten; if the list fills up, the update walks the
   old region again.

Old WeakMaps with young keys join the ephemeron rounds, old Maps and Sets with young
object keys are rehashed, and old function templates get their offset caches emptied.
The walk uses a table per cell kind, worked out at compile time from the layouts, of
where its `Value` and `Ref` fields are. It loads each field and compares it with B, which
is several times cheaper than tracing it.

**Where B comes from.** A VM made from the base image starts with B at the image's end.
An embedder can **seal** a heap with `Vm::seal`, a full collection after which
everything live is old. A host that runs a prelude of its own (a lockdown, helpers its
scripts use) seals after it. Before collecting, `seal` copies the cells a session
replaces first (Map and Set tables, the root shape's transitions, the global object's
property table, the atom table) to the end of the heap, so that their dead copies drop
out at the end of the old region instead of shifting it. Nothing else moves B up.

**Full collections** run every 16th collection, after a minor one that left more than
half the memory cap in use, when the embedder asks (`Vm::collect`), and when there is no
old region. The first collection of a VM made from the base image is full too, because
setting up the VM kills some base cells right away. A full collection drops the old
region's dead cells, so B shrinks to the live bytes below it. Between full collections,
an old cell that died still holds its fields, so the young cells only it reaches survive
until the next full one.

Whether a collection is minor or full is decided from the heap alone (B and the count of
minor collections are in the `Roots` cell), so a restored VM collects the same way as the
original.

> **Trade-off.** A walk over the old region over a write barrier. A barrier that records
> stores into old cells would let a minor collection read only the cells written since
> the last one. But it costs a compare on every traced store in the interpreter's hottest
> paths, and it has to be complete: a forgotten store frees a live cell. The walk has
> nothing to forget.

> **Trade-off.** A sealed setup phase over promotion. A generational collector moves
> long-lived young cells into the old region. In codemode, cells that survive one or two
> collections still tend to die soon (per-task data, a growing string's buffer).
> Promoted, they would stay until the next full collection and raise peak memory. The
> cost: a program with a large long-lived young heap traces it again at every minor
> collection.

## The builtin prefix

The **builtin prefix** is the part of the base image that holds the builtins, below B
and below anything an embedder seals. No collection moves or frees it, so every VM keeps
the builtins at the offsets the base gave them, and its images share those bytes with
the base. A full collection walks the prefix the way a minor one walks the old region:
its fields that point at newer cells are roots.

In the base image the prefix points at nothing above itself. Only a script that changes
a builtin can make it do so: the first property operation that changes an object in the
prefix sets a latch bit in the `Roots` cell, which is never cleared. Until then, every
collection skips the prefix entirely. The interpreter's fast paths never write a builtin,
and with [frozen builtins](builtins.md#frozen-builtins) such writes are refused, so the
latch stays clear.

> **Trade-off.** Never freeing the prefix. A script that reshapes a builtin (adds a
> property to `Array.prototype`, say) gives it new storage, and the old storage stays in
> the prefix, dead, for the VM's life; a lockdown that redefines hundreds of builtins
> leaves some kilobytes that way. In return a full collection neither marks nor slides
> the base. With frozen builtins nothing is left behind.

## Weak references and finalization

WeakMap, WeakSet, WeakRef and FinalizationRegistry keep their weak entries in
**ephemeron tables**: arrays of key–value pairs that the marker does not trace. Once
everything else reachable is found, every pair whose key is reachable gets its value
traced, which may make more keys reachable, until nothing changes. Pairs whose keys
stayed unreachable are cleared.

- A **WeakRef** holds its target as the key of a one-pair table; `deref` finds the
  cleared key once the target died. A target that `deref` returned is kept until the
  current job ends, as the language requires.
- A **FinalizationRegistry** keeps its targets in such a table and its held values in an
  ordinary array. After a collection, the interpreter queues a cleanup job for every
  registry with a target that died; an embedder can schedule these itself instead.

The tables are processed in a fixed order, so which pairs die depends only on the object
graph. But WeakRef and FinalizationRegistry make the timing of collections observable to
a script, so a host can make them strong: their tables become ordinary arrays, and
nothing they hold ever dies ([determinism](determinism.md)).

## Slices and the strings they keep

A [slice](heap.md#strings) reads its units from its parent string, so it keeps the parent
alive. That makes it cheap, but 100 snippets of 60 characters cut from a 5 MB log would
keep the 5 MB. A full collection therefore treats a slice's reference to its parent as
weak:

1. Marking does not follow a slice to its parent.
2. After the mark, a walk over the marked slices sums, for each parent nothing else
   reached, the units its slices cover.
3. A parent of at least 4,096 units that its slices cover less than a quarter of is kept
   for this collection, and its slices are flagged. Every other parent is marked.
4. Right after the collection, each flagged slice gets a copy of its units and becomes a
   flattened rope, and a second pass drops the parents.

Minor collections keep every parent.

> **Trade-off.** Up to three quarters of a parent stay alive for the slices that cover
> the rest. A higher share would keep less, but the copies are made all at once while the
> parents still exist, so it would raise the peak during the copy.

## Copying, for canonical layouts

The copying collector copies the `Roots` cell to offset 0 of a new arena, then scans the
new arena from the start, cell by cell:

![A Cheney collection: live cells are copied from the old arena into a new one, which is scanned from offset 0 until the scan catches up with the copy point](img/cheney.svg)

For every traced field of a scanned cell, the target is copied to the end of the new
arena unless it already was, and the field is rewritten with the new offset. A copied
cell gets the `FORWARDED` bit in its old header and its new offset in its old first
payload word, which is why every cell kind has at least one. When the scan catches up
with the copy point, everything reachable has been copied. The builtin prefix is copied
as it is, with its fields rewritten.

The order is breadth-first from the roots, in field order, so the layout depends only on
the object graph and not on the order of allocation. djs uses it for:

- the **canonical hash**, which hashes such a copy, so two VMs with the same graph have
  the same hash whatever their history. A slice comes out as the flat string it reads
  ([canonical hashes](determinism.md#canonical-hashes-and-journals));
- the **base image**, so it doesn't depend on how the prelude allocated.

## When it runs

Allocation never collects. It sets `gc_pending` once the arena crosses the **GC
threshold**, and the collection runs at the next [safepoint](suspension.md#safepoints).
After a collection, `next_threshold` sets the next threshold from the live size:

- let the heap grow by as much as is live, at least 256 KiB; past the first MiB only half
  counts, so a heap with megabytes of live data grows by about half its size between
  collections. Strings and byte buffers of 16 KiB and up count for two fifths of their
  size, because the collector traces nothing inside them;
- round the threshold up to whole 64 KiB wasm pages, counted from the end of the builtin
  prefix;
- never grow by more than half of what is left below the cap, so that collections come
  more often as memory gets tight.

The builtin prefix counts toward the live size as a fixed allowance instead of its real
size, so a slightly larger or smaller base does not move collection points. The arena's
backing store stops growing at the threshold
([growing, and the cap](arena.md#growing-and-the-cap)).

> **Trade-off.** At most twice the live size, about one and a half for big heaps. A
> larger growth factor would mean fewer collections and a few percent fewer instructions
> in collection-heavy runs. In wasm the peak is what a run costs, so djs takes the
> smaller peak.

Collection points are a function of the program alone: the threshold is stored in the
`Roots` cell, it is computed from the live size and the cap only, and `run` does not
collect when it starts. So a program run in one go, in slices of 97 fuel, or with an
image saved and restored at every slice collects at the same instructions and leaves the
same bytes.

```js live
let kept = [];
for (let round = 0; round < 50; round++) {
  const batch = [];
  for (let i = 0; i < 200; i++) batch.push({ round, i, label: "item " + i });
  kept.push(batch[0]);            // keep one object per round, drop the rest
}
console.log(kept.length, kept[49].label, kept[49].round);
```
<!-- gen:run -->
```text
50 item 0 49
```
<!-- /gen -->

On the docs site, the *Memory* tab shows the cells this example allocated, by kind, apart
from the base realm, and its *Collect now* button runs a collection in the page: most of
the ten thousand objects disappear.

## Out of memory

The embedder gives each VM a memory cap, and running into it is a JavaScript error the
script can catch, at the same point in every run ([limits](limits.md#memory)). Since
allocation never collects, the heap at the moment of failure may be mostly garbage, so
djs does three things:

1. **Collect and retry.** Instructions that allocate before they change anything
   (`put_field`, `add`, `object`, a few intrinsic calls) have their operands put back,
   the heap collects, and the instruction runs again. Native builtins do the same at the
   points where their generated code holds no heap value outside the frame.
2. **A preallocated error.** If the retry fails too, the realm's one
   `InternalError: out of memory` object is thrown, so the throw allocates nothing.
3. **A reserve.** The arena's limit is the cap minus `min(cap / 32, 1 MiB)`. Throwing
   the error opens the reserve, so a handler that formats and reports the error has room
   to run.

A refusal by the host allocator below the cap is not a function of the program, so it is
not catchable: the run stops with `HostOutOfMemory`, and the VM stays usable.

> **Trade-off.** Retry at instruction granularity over collecting inside allocation.
> Collecting on an allocation failure would rescue every allocation site, but it needs
> the rooting that [collecting only at safepoints](arena.md#allocation-is-a-bump)
> avoids. The cost: anywhere else, an allocation that hits the cap throws even when a
> collection would have made room. The threshold, which never takes more than half the
> room left below the cap, makes that rare.

## What is never collected

**Shapes** live as long as the VM, because weak transitions would make the shape tree
depend on collection points ([shapes](heap.md#shapes)), and so do **atoms**, the interned
property keys ([atoms](heap.md#atoms-property-keys-as-integers)). A script that makes
millions of distinct keys keeps their atoms until the VM is dropped.

## Where to look

- [`crates/djs-core/src/heap/compactor.rs`](../../crates/djs-core/src/heap/compactor.rs):
  the in-place collector, full and minor, the per-kind field tables and the slice rule.
- [`crates/djs-core/src/heap/gc.rs`](../../crates/djs-core/src/heap/gc.rs): the copying
  collector, the collection schedule (`collect_auto`), `seal` and `next_threshold`;
  [`crates/djs-core/src/heap/gc_tests.rs`](../../crates/djs-core/src/heap/gc_tests.rs):
  its tests, among them that collecting a collected heap changes nothing.
- [`crates/djs-core/src/heap/walk.rs`](../../crates/djs-core/src/heap/walk.rs): tracing
  from the layout table, and the verifier.
- [`crates/djs-core/src/heap/handle.rs`](../../crates/djs-core/src/heap/handle.rs): the
  handle table.
- [`crates/djs-core/src/heap/weakref.rs`](../../crates/djs-core/src/heap/weakref.rs):
  WeakRef and FinalizationRegistry on ephemeron tables.
- [`crates/djs-core/src/heap/compact.rs`](../../crates/djs-core/src/heap/compact.rs):
  the cells `seal` moves to the end of the heap.
- [`crates/djs-core/src/interp/run.rs`](../../crates/djs-core/src/interp/run.rs):
  safepoints and the collect-and-retry of a failing allocation.

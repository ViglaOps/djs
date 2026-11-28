# Images

A VM's whole state is its [arena](arena.md), so the engine saves and restores a VM by
copying those bytes: the **image**. Every VM starts from one, the base image of a ready
realm; a native host keeps its own setup as one; and the stress tests stop runs every few
instructions and continue them from their images.

> **In short.** An image is the arena from offset 0 to its end. Taking one is a copy;
> restoring one is a header check and a copy, with no fixups. An image loads only into
> the build that made it, which its **build hash** says. Every VM starts as a copy of
> the **base image**, the initialized realm made at build time. A run that must outlive
> the process is saved as a [snapshot](snapshots.md) instead.

## An image is the arena

`Vm::image()` returns the arena from offset 0 to its end. It can be taken whenever `run`
has returned: after `Done`, out of fuel in the middle of a loop, parked on a host call,
idle with ten tools pending. Nothing needs to be serialized:

- every reference is an offset into the same bytes ([the arena](arena.md));
- the interpreter's registers, the value stack and the frames are cells ([the
  interpreter](interpreter.md));
- pending host calls, queued jobs, tool results and the fuel debt are heap state
  ([suspension](suspension.md));
- native code is referred to by index (builtins) or by a host-assigned id (host
  functions), and the embedder's handles are slots in a table in the arena;
- the collector's state (the next threshold, where the [old region](gc.md#the-old-region)
  ends) is in the roots cell, so a restored VM collects as the original would have.

`Vm::from_bytes` restores an image: it checks the header and the build hash, verifies
every cell (below), takes the bytes as the new arena, and continues. The host registers
its host functions again under the same ids, and its handles stay valid, because they
are slot numbers. `Vm::from_bytes_trusted` skips the verification, for images the same
process made.

```js live
// At every stop of this example (every 50 fuel), the VM below was saved to an image and
// restored into a fresh one: the generator, the closure, the Map, the pending promise
// jobs and the frames in the middle of `map` all travelled through the bytes.
function* ids() { let i = 100; while (true) yield i++; }
const gen = ids();
const seen = new Map();
const tag = (name) => { const id = gen.next().value; seen.set(id, name); return id; };
const tagged = await Promise.all(["a", "b", "c"].map(async (n) => tag(n)));
console.log(tagged.join(" "), [...seen.values()].join(""));
```
<!-- gen:run -->
```text
100 101 102 abc
```
<!-- /gen -->

An image holds nothing a run merely left behind. The interpreter leaves popped values in
the value stack above the stack pointer; `Vm::image()` zeroes those slots, as every
collection does before it traces the stack. So two runs with the same history give the
same image bytes wherever they were stopped and restored, and the stress tests compare
images byte for byte ([determinism](determinism.md)). An image taken right after a full
collection is also small: no garbage, the live cells packed ([the garbage
collector](gc.md)).

## What an image depends on

An image contains bytecode, intrinsic ids, object class numbers and cell layouts. A build
that numbers any of those differently would misread it. Images never leave the process
that made them, so the key is the whole build: the roots cell carries the engine's
**build hash** (`djs_build_hash` in wasm), and an image loads only into the build with
that hash. The hash covers the cell layouts and well-known atoms, the opcode and
intrinsic tables, djs-core's sources and generated prelude, the math library's sources
and the cargo features enabled. A run journal replays only on the same hash too
([determinism](determinism.md)).

Loading checks the magic and the layout hash first, then the build hash. An image of
another build fails with `LoadError::OtherBuild`: "the image is from another djs build
(1a2b3c4d; this build: 5e6f7a8b)".

`from_bytes` then **verifies** the image: it walks every cell and checks every traced
field (a valid value pointing at the start of a cell of a fitting kind), the invariants
of each kind, and that prototype chains and ropes are acyclic. The stress tests and the
REPL's heap report load images that way, so every restore there checks the heap. The
wasm module loads no image but its own base, which was verified when it was built.

> **Trade-off.** Raw images over a serialization format. Images cost no code to write or
> read, restore in a copy, and capture everything, including frames in the middle of a
> builtin. Keyed on the build, they need no rule for which engine change alters what an
> image means. The cost: they are useless outside the build, so persistence needs a
> second format ([snapshots](snapshots.md)).

## The base image

Creating a realm builds a few thousand objects: the global object, every constructor and
prototype, about a thousand functions compiled from the prelude. That would cost
milliseconds per VM, and a codemode host creates a VM per script. So it is done once, at
build time. [`crates/djs-prelude/build.rs`](../../crates/djs-prelude/build.rs) creates a
VM with a native build of djs-core, which runs the generated prelude
([builtins](builtins.md)), makes its heap the base image (`Vm::prepare_base_image`),
verifies it by loading it with `from_bytes`, and writes it out. The library embeds it,
and the wasm module carries it compressed in a custom section ([the wasm
boundary](host.md#the-base-in-the-module)).

`Vm::from_base` makes a new VM from it: it checks the header and the build hash, copies
the bytes into an arena with room to grow, and sets what each VM has of its own (the
`Math.random` seed, the weak-reference mode, frozen builtins). That copy is all of
startup: once a wasm instance has its base, `vm_new` takes a few microseconds
([fast startup in wasm](goals.md#fast-startup-in-wasm)). The whole base is the new VM's
old region, so the collections while a script runs don't trace it again.

The base ends with a **tail**: the cells every VM writes, put last on purpose. They are
the realm record and `Math.random`'s state, the global object, the global lexical scope,
`Symbol.for`'s registry, the atom table with room for 32 atoms of the VM's own, the host
call table, the job queues, the interpreter state and the value stack, and the VM's own
shape tree, already holding the shapes of the objects builtins create:
<!--n base/tail kb.1-->10.4 KB<!--/n--> in all. Everything before the tail is the
[builtin prefix](gc.md#the-builtin-prefix), which no VM writes to while builtins are
merely used, and no collection moves. The base prepares it for that: every builtin
object is already marked as a prototype, and the prefix's strings cache their hashes
under a fixed key that no VM changes. So the same bytes stay at the same offsets in every
VM of the build.

Every VM's memory holds the base, so it is built to be small:

- property tables, the atom table and the value stack are shrunk to their used size;
  only the global object's table keeps room for 16 more entries, since nearly every host
  adds a few globals and a full table would be copied at twice its size in every VM;
- equal strings are stored once, the atom table's copy;
- the prelude keeps no source text, line tables or local names, its internal helpers
  get no `length`, `name` or `prototype`, and the installed builtins keep `length` and
  `name` in their templates rather than as properties;
- small objects share shapes, and the prelude's functions share one constant pool;
- atoms only the prelude's set-up code used are dropped and the rest renumbered;
- the final collection is a copying one, so the layout depends only on the object
  graph, and the cells are then ordered by kind so that the compressed base is smaller.

The base is <!--n base/bytes kb-->191 KB<!--/n-->. Building it twice gives the same bytes,
and a test checks that the realm djs-wasm builds inside wasm32 is byte for byte the base
built natively, so nothing in it depends on the platform.

> **Trade-off.** A prebuilt realm over initializing at startup. Startup becomes a copy,
> and the builtins are never compiled at run time. The cost: every VM carries the whole
> base in memory, so every builtin, prototype and helper adds to every VM, which is why
> the prelude is written to be small and the base is compacted.

## Images in use

- **The base** is copied into every new VM (above).
- **A native host's setup.** A Rust host that runs setup code before every script
  (helpers, its own modules) seals the heap after it (`Vm::seal`: a full collection
  that makes everything live old) and keeps that image. Each later script starts from a
  copy, or from a VM reset to it ([the Rust API](rust-api.md)).
- **The stress tests and determinism checks** stop a run every few instructions,
  restore it from its image and compare images byte for byte.

A run that waits minutes for a tool or a person must survive a restart of the host
([persistence](goals.md#persistence)), and an image cannot cross builds. Such runs are
saved as [snapshots](snapshots.md): the heap written as records by kind and field name,
builtins by their paths, code by its place in the script. A loaded snapshot is again an
ordinary heap, from which images are taken as before.

## Inspecting a heap

The REPL's `.heap` ([the heap report](cli.md#the-heap-report)) reads the live VM's image
through the engine's own heap code: the image is verified as a restore would, the walker
and the layout table say which fields are references and what they are called, and
liveness follows the collector's rules. Every cell gets a path from the roots that reads
like JavaScript where it can (`globalThis.cache[3].body`, `handle[1]~pending`), and
retained sizes come from the dominator tree of the object graph.

The report compares the image with the base to say what a session added. Cells have no
identity but their offset, and a collection moves them, so the two images are matched
structurally: a breadth-first walk from both roots pairs the targets of the same field.
Immutable cells (strings, bytecode) pair only with the same content, and a shape's
transitions pair by the key they add. Each cell is then unchanged (in place or moved),
changed, or new, and new cells are grouped into the subtrees that keep them alive.

> **Trade-off.** Structural matching over comparing offsets. Offset by offset, every
> cell after the first one that moved would count as changed. Matching through the graph
> names what moved and what it cost; it can pair the wrong cells where two siblings are
> equally plausible, which shows as a changed cell where there was a new one.

## Where to look

- [`crates/djs-core/src/vm/mod.rs`](../../crates/djs-core/src/vm/mod.rs): `image`,
  `from_bytes`, `from_bytes_trusted`, `from_base`, `seal`, `prepare_base_image`, the
  build hash and the check of an image's header.
- [`crates/djs-core/src/heap/walk.rs`](../../crates/djs-core/src/heap/walk.rs): the
  verifier; [`crates/djs-core/src/heap/compact.rs`](../../crates/djs-core/src/heap/compact.rs):
  compaction for the base image; [`crates/djs-core/src/vm/image.rs`](../../crates/djs-core/src/vm/image.rs):
  what the base keeps and drops.
- [`crates/djs-prelude/build.rs`](../../crates/djs-prelude/build.rs): how the base
  image is made; [`crates/djs-prelude/src/lib.rs`](../../crates/djs-prelude/src/lib.rs):
  how a VM is made from it.
- [`crates/djs-cli/src/heap/`](../../crates/djs-cli/src/heap/): the heap report behind
  the REPL's `.heap`.

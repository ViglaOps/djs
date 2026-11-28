# The heap

The [arena](arena.md) is a row of cells, and [values](values.md) point at them. A string
may be a tree of pieces or a window into another string, an object's keys may live in a
structure shared by thousands of objects, and an array's elements sit apart from its
named properties. Each representation saves memory or time on what codemode scripts do
most, and none is visible to the script.

> **In short.** Strings are one-byte or two-byte flat cells, ropes, append buffers and
> slices. Property keys are **atoms**, integers that stay valid across collections.
> Objects keep named properties in a values block described by a shared **shape**, or in
> a private **dictionary**, and array elements in a separate dense store. Map and Set are
> ordered hash tables.

## One declaration for every kind

Every cell kind is declared once, with explicit byte offsets, in the `cells!` macro of
[`heap/cells.rs`](../../crates/djs-core/src/heap/cells.rs). The declaration generates the
typed field accessors (`arena.get(cell, Str8::LEN)`), compile-time layout checks and the
`LAYOUTS` table, which everything else reads:

- the garbage collector and the image verifier trace every field declared as `Value` or
  `Ref`, so a new cell kind is collected correctly the moment it is declared;
- the layout hash, which every image carries, so that an image of another layout
  refuses to load;
- the host's reader, through the generated `js/src/layout.generated.ts`;
- the diagrams here and in the [cell layouts reference](ref-cells.md).

There are <!--n cell-kinds-->26<!--/n--> kinds. JavaScript objects of every class (arrays,
functions, promises, maps, errors, typed arrays) are one kind, `Object`, with the class
as a field and class-specific state in a tail of slots. The others are strings, symbols,
BigInts and the internal structures objects and code are built from: property tables,
shapes, value arrays, function templates.

## Strings

JavaScript strings are sequences of UTF-16 code units, lone surrogates allowed. djs
stores them as V8 does, in one of two flat kinds:

- **`Str8`**: one byte per code unit, for strings whose units all fit in Latin-1: most
  JSON keys, identifiers and ASCII text.
- **`Str16`**: two bytes per unit (UTF-16LE). Constructors narrow, so a `Str16` always
  holds a unit above 0xFF. Equal flat strings therefore have equal bytes, and comparing
  them is a `memcmp`.

<!-- gen:cell Str8 -->
![The Str8 cell](gen/cell-Str8.svg)

<!-- /gen -->

`HASH` caches the string's hash once it is computed (zero until then).

### Ropes and append buffers

A **`Rope`** is the concatenation of two strings, made when the result has at least 32
units; shorter results are copied right away. A rope is flattened when something needs
its units in one piece: the flat copy is written once and the rope redirected to it.
Operations that only copy units out (`slice`, `substring`, `join`, template pieces) walk
its leaves instead and copy only the units in range.

<!-- gen:cell Rope -->
![The Rope cell](gen/cell-Rope.svg)

<!-- /gen -->

Codemode scripts build output with `+=` in a loop, and plain ropes would make that a
chain of one node per append, a million-deep tree to flatten. So once a string built by
appending is 256 units long, the chain switches to an **append rope**: "the first `LEN`
units of this buffer", over a flat cell with spare capacity. `s += piece` writes the
piece into the buffer in place and makes a new 24-byte append rope with the longer
length. The old string is still the shorter rope over the same buffer and reads the same
units. Only the rope at the end of the buffer may write into it; any other append copies
first. Ten million single-character appends leave a sandbox with <!--n heap/append-10m-memory mb-->34.1 MB<!--/n--> of wasm
memory this way; a rope node per append would add 240 MB.

```js live
const ascii = "codemode";
const wide = "naïve → done";   // '→' is above 0xFF: a two-byte string
let out = "";
for (let i = 0; i < 2000; i++) out += `line ${i}\n`;   // one append buffer
console.log(ascii.length, wide.length, out.length, out.slice(-10).trim());
```
<!-- gen:run -->
```text
8 12 18890 line 1999
```
<!-- /gen -->

### Slices

Scripts often cut a text up: `text.split("\n")`, `line.slice(a, b)`,
`JSON.parse(text)`. If every piece were a copy, a 5 MB log split into lines would hold
10 MB. A **`Slice`** is the units `[OFF, OFF + LEN)` of a flat one-byte string, in a
24-byte cell:

<!-- gen:cell Slice -->
![The Slice cell](gen/cell-Slice.svg)

<!-- /gen -->

- Substrings, `split`'s pieces, regular expression matches and `JSON.parse`'s string
  values become slices when they have at least 32 units and the string they come from
  has at least 256. Shorter ones are copied, which is cheap and keeps nothing alive. A
  slice of a slice reads the same parent.
- Readers that only need the units read them in place. Flattening a slice, which an
  atom or a Map key needs, copies the units once and turns the cell into a flattened
  rope in place.
- Only one-byte parents are sliced: a slice of a two-byte string could hold only narrow
  units, and equal strings must have equal widths.

A slice keeps its whole parent alive, so a short piece could pin a huge text; [the
collector](gc.md#slices-and-the-strings-they-keep) copies such slices out.

One-character ASCII strings are shared: `s[i]`, `charAt`, a one-character slice,
`split("")` and string iteration return the VM's one string for that character, from a
table the realm keeps. Every collection drops the table, so it leaves nothing behind in
an image.

> **Trade-off.** Two widths, ropes and slices over one UTF-16 representation. Latin-1
> halves the memory of almost every string a codemode script sees, ropes make `+=`
> cheap, and slices make cutting a text up free. The cost is code: every string
> operation handles every kind, and the hash is computed over code units so that it
> does not depend on the representation.

### Symbols and BigInts

A `Symbol` cell holds its description and its atom (below); private names (`#x`) are
symbols too, flagged so that no reflection sees them. A `BigInt` cell holds a sign flag
and the magnitude as 32-bit limbs.

## Atoms: property keys as integers

A property key is an **atom**, a `u32`:

- with bit 31 set, it is an array index (0 to 2³¹−1) stored in the atom itself, never
  interned, so element access never touches the atom table;
- otherwise it indexes the heap's atom table, with bit 30 telling symbols from strings.

Every symbol gets an atom too, so comparing keys is a `u32` compare. Atoms are table
indexes, so they stay valid when the collector moves the strings they stand for, and
bytecode and property tables hold them without rewriting. Well-known names (`length`,
`prototype`, `Symbol.iterator`) have fixed ids generated from a list in
[`heap/atom.rs`](../../crates/djs-core/src/heap/atom.rs). The table has two levels: the
base image's atoms with their hash index in the builtin prefix, never written, and the
VM's own after them, with an index of their own.

Both levels use one string hash under different keys: the code units, four to a 64-bit
word, each word mixed in by a 64-bit multiply with its high half folded into the low.
The base's index uses a fixed key, the same in every VM of the build. The VM's own index
and its Maps and Sets use a key derived from the VM's random seed (the host's entropy,
or the run's seed in [deterministic mode](determinism.md)) and kept in the image.
Without a key, anyone could build thousands of colliding strings, and a script that
reads them as keys would spend quadratic time on them. Reseeding a VM rehashes its own
atoms and tables.

> **Trade-off.** A fast keyed hash over a cryptographic one. A keyed pseudo-random
> function would also stop an attacker who watches timings and adapts; this hash only
> stops keys built in advance. Runs are bounded by a timeout, so the worst a flood can
> do is end one run early, and every interned name, JSON key and Map key gets cheaper.

> **Trade-off.** Atoms are never freed. A script that creates millions of distinct keys
> (`obj["k" + i]`) grows the atom table for the life of the VM. A codemode VM usually
> lives for one script, and djs saves the bookkeeping of finding which atoms are still
> used.

## Objects

An `Object` cell has a class, a prototype, a reference to its named properties, a
reference to its dense elements, and a tail of class-specific slots:

<!-- gen:cell Object -->
![The Object cell](gen/cell-Object.svg)

<!-- /gen -->

### Shapes

Codemode scripts make many objects with the same keys: the rows of a tool result, the
records a `map` callback returns, instances of one class. So an ordinary object starts
in **shape mode**: it holds only a `PropValues` block, which points to a **shape** that
lists the keys and their attributes in insertion order. A property's slot is its index
in the shape, and objects with the same key sequence share the shape:

![Two objects with the same keys share one shape chain; each has only its own values block](img/shapes.svg)

<!-- gen:cell PropValues Shape -->
![The PropValues cell](gen/cell-PropValues.svg)

![The Shape cell](gen/cell-Shape.svg)

<!-- /gen -->

Shapes form a tree rooted in the `Roots` cell's `ROOT_SHAPE`. Adding a key moves an
object to the child shape for that key and its attributes, found by binary search in the
parent's sorted `TRANSITIONS` or created there. A chain's descriptors are one shared
array that each extending child appends to, so a chain of n shapes costs O(n) bytes.
`JSON.parse`, the host's value decoder and object literals allocate the values block at
its exact size, so every record of a JSON array shares one chain. A literal that starts
with a spread, `{ ...row, extra: 1 }`, takes the source's shape and a copy of its values
when every property is a plain data property.

A `{a, b, c, d}` literal costs <!--n heap/literal4/shape .0-->72<!--/n--> bytes of heap per object with a shape against
<!--n heap/literal4/dictionary .0-->112<!--/n--> with a private table, and a five-key `JSON.parse` record <!--n heap/json5/shape .0-->104<!--/n--> against <!--n heap/json5/dictionary .0-->152<!--/n-->.
[Inline caches](interpreter.md) compare shapes, so property reads and additions on such
objects hit the caches.

### Dictionary mode

Shapes pay off only while they are shared. An object switches to **dictionary mode**,
one way, when sharing is unlikely or the shape tree would grow without bound:

- it gets more than 32 named properties;
- an existing property changes its attributes (`defineProperty` on it, `Object.freeze`);
- it gets an array-index key in its table;
- a key is deleted, unless the object can go back to its parent shape or reach the
  remaining key sequence with at most one new shape;
- it is a builtin prototype or namespace (`Array.prototype`, `Math`) or the global
  object: one-off objects, for which a private table is smaller than a chain of unshared
  shapes;
- the heap's **shape budget** of 4096 shapes is spent and its key sequence has no shape
  yet.

A dictionary is a `PropTable` of 16-byte entries (key, flags, value) in insertion order,
searched linearly up to 8 entries and through a hash index above that. An accessor's
entry points to an `AccessorPair` cell with the getter and the setter, which keeps data
entries at 16 bytes.

<!-- gen:cell PropTable -->
![The PropTable cell](gen/cell-PropTable.svg)

<!-- /gen -->

> **Trade-off.** Strong transitions and a budget over a collectable shape tree. V8 lets
> unused shapes die. In djs shapes never die, and the tree is capped at 4096 shapes per
> heap instead (about 160 KB typically, 2.3 MB at worst). Weak transitions would make
> the image depend on when collections ran, and [deterministic runs](determinism.md)
> need it to depend on the program alone. The cost: a script that creates thousands of
> distinct key sequences gets dictionaries once the budget is spent.

> **Trade-off.** The prototype stays in the object, not in the shape. Changing a
> prototype touches no shape, and objects with the same keys share a shape whatever
> their prototype. The cost: the inline caches check the prototype separately.

### Elements

An object's `ELEMENTS` is a `ValueArray` holding the dense part of its index keys, with
a hole marker for missing ones. A dense slot always means a plain writable, enumerable,
configurable data property, so the element fast paths read and write it directly.
Anything else lives in the property table:

- an index key with other attributes, or an accessor, goes to the table and sets the
  object's `OBJ_INDEXED_PROPS` flag;
- a write more than 64 slots past the end of the dense part goes to the table instead of
  creating 64 holes.

The fast paths check the flag once and can then trust the dense store. An array's
`length` is slot 0 of its tail, a Number, and a read-only length is a header flag. Typed
arrays and ArrayBuffers keep their bytes in an untraced `Bytes` cell.

### Functions

A closure's `length` and `name` are not stored. Almost no function ever changes them,
so two header flags say "this function still has the `length` and `name` its template
records", and property lookup, key listing and deletion answer from the template.
Creating a closure then defines no properties: an arrow function passed to `map` costs
one allocation and no shape search. Deleting one clears its flag; any other change first
stores both as ordinary properties in front of the others, which keeps the spec's key
order. Inline caches cannot see the two keys in a shape, so for functions they look
`length` and `name` up.

Only arrays ever get dense elements, so a closure keeps its function template in the
`ELEMENTS` field, and its slots are just its captured variables. A template's first
word, where an elements array keeps its length, is always zero, so the element paths
need no class check: a closure read as an array has no elements.

## Map, Set and the weak collections

Map and Set are ordered hash tables: an entries array in insertion order, a
linear-probing index of entry numbers, and a live count. Keys follow SameValueZero:
numbers are normalized (−0 to +0, one NaN, the `INT` form where it fits) and strings
hash by content under the VM's keyed hash. Objects and symbols hash by their offset,
which the collector changes, so after a collection it rehashes, in place, every table it
moved.

WeakMap and WeakSet keep their pairs in an `EphemeronArray`, which the collector does not
trace normally: a pair survives only if its key is reachable some other way. WeakRef
and FinalizationRegistry build on the same tables. Weak references make collection
timing observable, so a host can make them strong or absent
([determinism](determinism.md)).

```js live
const m = new Map([["b", 1], ["a", 2]]);
m.set(-0, "zero");
console.log([...m.keys()].join(","), m.get(0), m.size);
const s = new Set("hello");
console.log([...s].join(""));
```
<!-- gen:run -->
```text
b,a,0 zero 3
helo
```
<!-- /gen -->

> **Trade-off.** Rehashing after a collection over hashing by a stable id. A hash field
> would cost 4 to 8 bytes in every object for the few used as Map keys. The cost: every
> collection is linear in the entries of the tables whose keys moved.

## Where to look

- [`crates/djs-core/src/heap/cells.rs`](../../crates/djs-core/src/heap/cells.rs): every
  cell kind and header flag ([all layouts](ref-cells.md)).
- [`crates/djs-core/src/heap/string.rs`](../../crates/djs-core/src/heap/string.rs):
  strings, ropes, append buffers, slices and the string hash.
- [`crates/djs-core/src/heap/atom.rs`](../../crates/djs-core/src/heap/atom.rs): atoms, the
  two-level atom table and the well-known names.
- [`crates/djs-core/src/heap/object.rs`](../../crates/djs-core/src/heap/object.rs):
  object classes, properties, dictionaries and elements.
- [`crates/djs-core/src/heap/shape.rs`](../../crates/djs-core/src/heap/shape.rs): shapes,
  transitions and the shape budget.
- [`crates/djs-core/src/heap/collection.rs`](../../crates/djs-core/src/heap/collection.rs):
  Map, Set, WeakMap and WeakSet.
- [`crates/djs-core/src/heap/weakref.rs`](../../crates/djs-core/src/heap/weakref.rs):
  WeakRef and FinalizationRegistry.
- [`crates/djs-core/src/heap/bigint.rs`](../../crates/djs-core/src/heap/bigint.rs):
  BigInt arithmetic on its cells.

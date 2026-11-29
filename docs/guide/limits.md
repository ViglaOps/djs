# Limits

A script may loop forever, allocate without end or recurse without a base case, by
mistake or on purpose. The host decides how much a run may take, and djs enforces it
without trusting the script: work is measured in **fuel**, the heap has a **cap**, the
call stack has a **depth limit**, and the compiler bounds how deeply code may nest.

> **In short.** Every instruction and every builtin's work costs fuel. A run goes in
> slices of fuel, between which the host gets control back, and a budget ends it. The
> heap cap is a catchable `InternalError: out of memory`, deep recursion a `RangeError`,
> deep nesting in source a `SyntaxError`. Each ends the run, never the host, and the
> sandbox stays usable.

## Fuel

Every instruction costs fuel before it runs, by its class:

| class | fuel | instructions |
| --- | ---: | --- |
| `Free` | 0 | pseudo-instructions that never execute |
| `Basic` | 1 | stack shuffles, locals, constants, arithmetic |
| `Access` | 2 | property, global and iterator access |
| `Alloc` | 3 | instructions that allocate a cell |
| `Call` | 5 | calls and constructs |

Builtins pay for their work, not a flat amount per call. A builtin compiled to native
code pays 4 per loop iteration and 2 per call it makes, and every builtin pays for the
heap operations it is built on:

| work | fuel |
| --- | ---: |
| allocating a cell, past its first 64 bytes | 1 per 32 bytes |
| scanning, comparing or hashing a string, scanning for case or normalization | 1 per 16 code units |
| parsing a number from a string | 1 per 4 digits |
| visiting, moving or clearing array elements, enumerating keys | 1 each |

The long loops of builtins pay per step on top, at what the step takes in wasm against
a tight loop: a comparison of the default sort 12, of a typed array's sort 3, a piece
of a split 16 (a one-character piece 4), a value of `JSON.parse` 12 and a key 24, a
value `JSON.stringify` writes 12, a key of `Object.keys` 24, an element added by
`new Set(array)` 64, a match `replaceAll` replaces 48, a number a join or sort turns
into a string 16.

Small work is free, as a small allocation is: a scan of up to 64 code units, a loop over
up to 16 elements or steps, a comparison or hash of up to 256 units. So `s.indexOf(c)`
over a million characters, `a.join()` of 30,000 elements and `new Set(a)` cost what
they do, and one instruction that parses a large tool result costs as much as the
parsing. As a rough scale, a tight loop in wasm runs about a million units per
millisecond ([time](#time)), and builtin work runs within a few times of that per unit.

The heap operations add their charge to a counter in sixteenths of a unit, which the
interpreter takes into the run's fuel before its next fuel check. A run that is out of
fuel stops only where nothing is owed, so its fuel is exact. A fast path that gives up
charges nothing, since the general path does the same work again, and garbage
collections charge nothing either.

An expensive instruction can take a slice below zero. The overshoot, and the fraction of
a unit the counter still holds, are a debt the next slice pays first, so a budget stops
at the same instruction however it is sliced ([suspension](suspension.md)).

A builtin never passes the end of the budget, though. The host gives every slice the
fuel the budget has left in all, and a builtin whose work would pass it stops inside,
wherever its slice began: `a.sort()` of millions of numbers, a split of a 100 MB string
or `JSON.parse` of 50 MB end within a few milliseconds of the budget's end. The run is
then out of fuel with exactly its budget used, and the call is abandoned, since a
builtin cannot resume halfway. What it did so far stays: `fill` or `splice` may leave
the array partly done (a sort works on a copy and leaves it as it was). Where it stops
depends only on the fuel, so every slicing of the same budget stops at the same point.
Instructions of the interpreter's fastest path that do one bounded piece of work, such
as a string comparison, still overshoot into the debt. A garbage collection is not
interrupted either: on a large heap one can take tens of milliseconds.

> **Trade-off.** Fuel over wall-clock time. A time limit makes the stopping point depend
> on the machine and its load; fuel makes it a function of the program, which
> [determinism](determinism.md) needs. The cost: fuel only approximates time, and every
> native operation must charge for its work, or it becomes a way to stall the host.

## Slices and budgets

The VM runs a **slice** of fuel and returns to the host. In the [JavaScript
API](js-api.md#limits), `fuelSlice` sets the slice (1,000,000 units by default)
and `maxFuel` the budget of one run, which fails with a `fuel` error when it is used up:
`out of fuel after 10000000 units`. The run is abandoned and the sandbox stays usable.
Fuel is counted over the whole run, across host calls, promise jobs and the steps of a
host-driven run, and the last slice is cut to what is left, so the budget is exact. A
[snapshot](snapshots.md) carries the count, so the budget holds across snapshots and
loads. A run uses no fuel while it waits on async host calls.

## Time

djs has no clock of its own, so a wall-clock limit is the host's: between two slices it
looks at the time and decides whether to go on. A step of a host-driven `Sandbox` run
takes an abort `signal`, a `fuel` budget and `yieldMs`, which lets the host's event loop
run between slices ([bounded steps](js-api.md#runs-the-host-drives)). The
[Rust API](rust-api.md#limits) has a deadline per call.

A host whose thread stays inside one long slice, or that cannot run anything else
meanwhile, has the **interrupt**: a function the VM itself calls about every 64K units of
fuel and of a builtin's work, about every tenth of a millisecond, and before a garbage
collection. Once it says stop, the run ends where it is, inside a long sort or split too,
and fails `aborted`; the sandbox stays usable. Another thread can set the flag it reads
in a `SharedArrayBuffer`, or it can compare the time with a deadline. Where an interrupt
stops a run is not deterministic, so nothing of the run is kept. A host that polls often
keeps its latency low: a slice of 10,000 fuel is about <!--n fuel/slice-us .0-->9<!--/n-->
microseconds of work in a tight loop in wasm.

## Memory

A sandbox's heap has a **cap**, `memoryLimit` (4 GiB, the whole wasm32 address space,
by default). A script that reaches it gets an exception it can catch:

```js
const chunks = [];
try {
  for (;;) chunks.push("x".repeat(1 << 20));
} catch (e) {
  chunks.length = 0;          // drop what filled the heap
  console.log(String(e));     // InternalError: out of memory
}
```

A reserve, 1/32 of the cap and at most 1 MiB, is held back from the script so that the
handler can run. Before the error reaches the script, the failed step collects garbage
and tries once more, so the error means that live data fills the cap. The cap is checked
against the heap's own size, so where it is reached is a function of the program. An
uncaught out-of-memory error ends the run as an ordinary exception (kind `threw`).

A builtin whose result grows with its input, such as `split`, `replace`, `join`,
`JSON.stringify`, `encodeURIComponent`, `toUpperCase`, `normalize` or spreading a string
into an array, makes that result in the heap, so the cap bounds it. `split("")` allocates
the array at its final size before it makes any piece, so `"x".repeat(1e8).split("")`
under a 256 MiB cap throws out of memory within milliseconds instead of cutting a hundred
million pieces first. An escaped, case-mapped or normalized string, or a join of
integers, is written straight into the heap where it ends up, so the cap stops it as it
grows; a global `replace` moves its output into the heap a few thousand units at a time.
Where a builtin works in a buffer outside the heap (a copy of its input's units, the
pieces still to be joined, the positions of the matches, the instructions of a function that `eval` compiles), that buffer stops growing at the
point where its contents would not fit in the room the cap leaves, and the builtin fails
with the same out-of-memory error. Such buffers are also allocated so that a
refusal from the host is an `out of host memory` (below) rather than a crash: a script
cannot make the engine trap however large a result it asks for.

A host can also make the cap final, as the [Rust API](rust-api.md#limits) does for
every VM. Reaching the cap then stops the run at once: no `catch` or `finally` block
runs, the call is abandoned, and the VM is idle and usable. A policy script cannot then
swallow its own exhaustion and answer from its error handler.

The host's own memory is a different matter. If wasm memory cannot grow below the cap
(the machine is out of memory, or the cap is larger than the host can back), the run
stops with a `memory` error, `out of host memory`. It is not a JavaScript error and not
deterministic; the sandbox stays usable. A host that wants deterministic out-of-memory
chooses a cap it can always back. In wasm32 that is about 1 GiB at most: a collection
copies the live heap into a to-space as large as the heap, and the heap's buffer grows by
doubling, so the address space needs about three times the cap.

A run stopped out of fuel inside a regular-expression match may hold the match's
progress record beyond the cap. A collection the host asks for at that point can fail for
lack of to-space, so a host collects when the VM is idle or done.

## Stack depth

JavaScript calls do not use the native stack: their frames live in the heap, on a value
stack of at most 2^20 slots (8 MiB). A recursion that fills it throws a catchable
`RangeError: Maximum call stack size exceeded`; with a small heap cap, the heap may run
out first. `JSON.stringify` limits nesting to 5,000 levels the same way, and
`JSON.parse` rejects deeper input as a `SyntaxError`:

```js live
let deep = [];
for (let i = 0; i < 6000; i++) deep = [deep];
try {
  JSON.stringify(deep);
} catch (e) {
  console.log(String(e));
}
```
<!-- gen:run -->
```text
RangeError: Maximum call stack size exceeded
```
<!-- /gen -->

## Nesting in source

The compiler recurses on the native stack. To keep any input within it, the parser
limits how deeply code nests (brackets, blocks, expressions, patterns), weighting each
construct by the stack it takes, and the regular expression parser limits how deeply
groups and classes nest. Deeper code is a `SyntaxError: stack overflow` with its
position, before anything runs. Code that people or models write is far from the limit;
it exists for generated or hostile input.

The wasm modules link a 128 KiB stack, enough for the deepest nesting the parser
accepts. The `Sandbox` first compiles with a shallower limit, a few times deeper than
real scripts nest; a compile that goes deeper (in the script, or at run time in `eval`,
`Function` or `new RegExp`) stops before it has any effect and runs again on a separate
128 KiB block. What compiles, the errors, the heap and the fuel are the same either way.

## When the engine itself fails

The limits above end a run with an error, and the sandbox goes on. What remains is a bug
in djs. Every access the engine makes stays inside its own wasm instance, so a bug
cannot corrupt the host's memory. Most stop the engine with a wasm trap, which the
`Sandbox` reports as a `trap` error with the engine's message. The shipped module does
not bounds-check heap accesses itself (wasm confines them to the instance), so a bug can
also leave that VM's state wrong instead of trapping; native and test builds check every
access. After a trap the sandbox is unusable and should be discarded; every sandbox has
its own instance, so no other is affected. An exhausted wasm stack is reported as
`stack overflow: the engine's wasm stack is exhausted`.

## Where to look

- [Runaway scripts](benchmarks.md#runaway-scripts) on the benchmarks page: endless
  loops, exhausted heaps and deep recursions on djs and other engines under one budget.
- [`crates/djs-core/src/bytecode/ops.rs`](../../crates/djs-core/src/bytecode/ops.rs): the
  fuel classes.
- [`crates/djs-core/src/heap/work.rs`](../../crates/djs-core/src/heap/work.rs): what
  builtins' heap operations charge.
- [`crates/djs-core/src/interp/run.rs`](../../crates/djs-core/src/interp/run.rs): the
  run loop, fuel and its debt, the stack limit.
- [`crates/djs-core/src/heap/mod.rs`](../../crates/djs-core/src/heap/mod.rs): the cap
  and its reserve.
- [`crates/djs-core/src/compiler/parser.rs`](../../crates/djs-core/src/compiler/parser.rs):
  the nesting limit.
- [`js/src/sandbox.ts`](../../js/src/sandbox.ts): `fuelSlice`, `maxFuel`,
  `memoryLimit`, the step options, and how traps are reported.
- [`js/src/trap.ts`](../../js/src/trap.ts): the trap's text, and the move to the
  larger stack.

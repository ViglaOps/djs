# Determinism

A djs run is a function of its inputs, which is the [determinism](goals.md#determinism)
goal. A host that runs a script again with the same inputs gets the same run.

> **In short.** The VM reads nothing from its environment: the clock, the time zone, the
> random seed and weak references are inputs the host sets, and host results take effect
> one at a time in the order they were settled. The same inputs give the same run and
> byte-identical heaps, however the run is sliced. The `Sandbox` passes in the host's
> clock and entropy unless it is made with the `deterministic` option.

## Why it matters

- **Durability.** A [snapshot](snapshots.md) loads only into a build that compiles the
  run's waiting functions the same way. When a newer build refuses one, the host begins
  the run again from its script with the results its calls had, in the same order, and
  the run comes back to the state it was in, in the new build
  ([below](#when-a-snapshot-is-refused)).
- **Debugging.** A model's script that misbehaved can be run again with the recorded
  tool results, and it does what it did.
- **Testing.** The tests run every case in one go and again stopped and restored every
  few units of fuel, natively and in wasm, and demand the same results and the same heap
  ([testing](testing.md#stress-modes-the-same-answer-under-any-schedule)).

## Every source of nondeterminism is a host input

An engine meets the outside world in a few places: the clock, the local time zone,
`Math.random`, and the garbage collector, whose timing weak references expose. In djs
each of them is a value the host sets, stored in the heap like any other state, so an
image carries it along:

| Source | In djs |
| --- | --- |
| `Date.now()`, `new Date()` | Reads a time the host sets with `vm_set_now` (0 until then). A host that wants time to pass sets it again between fuel slices, or with each async result. The clock may carry a fraction of a ms; `Date` truncates it to whole ms, as the spec's time values are. |
| `performance.now()`, `performance.timeOrigin` | The same clock, minus the run's time origin, which the host sets with `vm_set_time_origin` when a run begins. Both are in the heap, so a loaded snapshot's run goes on timing from its own start. |
| The local time zone | A fixed offset the host sets (`vm_set_time_zone_offset`), UTC by default, no daylight-saving rules. |
| `Math.random()` | xorshift64*, as in QuickJS, seeded by the host (`vm_set_random_seed`). The state is in the heap, so a restored VM continues the sequence. |
| The string hash's key | Derived from the same seed (one-way) and kept in the image. It decides where atoms and Map and Set keys sit in their tables, never what a script sees: iteration follows insertion order. |
| `WeakRef`, `FinalizationRegistry` | By default they work as specified, and collection timing is observable. Deterministic mode makes them strong (nothing ever dies). |
| Tool results | Applied one at a time in the order they were settled, as macrotasks (below). |

The examples in this guide run with the clock at 0 and the default seed, so their output
is fixed:

```js
console.log(Date.now(), new Date().toISOString());
console.log(Math.random(), Math.random());
```
<!-- gen:run -->
```text
0 1970-01-01T00:00:00.000Z
0.05279087335850807 0.3311202810018534
```
<!-- /gen -->

## Results in the order they were settled

A result can reach the host at any moment. If the VM applied it at once, the order of
promise callbacks would depend on the fuel slice that happened to be running. So results
are macrotasks: they wait in an inbox in the heap, and the VM applies the oldest one only
when its job queue is empty ([the wasm boundary](host.md)). Two results settled before
one step are applied as if each had come alone, so a run given the same results one per
step reaches the same states.

A sync host function cannot leak timing: it parks the VM at a fixed instruction, and the
script continues only with the value the host returns.

## The same program, the same heap

Two runs with the same inputs leave the same heap, byte for byte, not only the same
output. Several parts of the engine are designed to keep that:

- **Fuel** stops a run at the same instruction however the budget was sliced, and the
  work builtins charge does not depend on the slicing either ([fuel](limits.md#fuel)).
- **Collections** happen at the same instructions under any slicing and restore: the
  threshold, and the state that chooses between a minor and a full collection, live in
  the heap, and nothing about a stop allocates or collects ([garbage collector](gc.md)).
- **The collector's layout** is a function of what the program did: a collection slides
  the live cells down in their allocation order, so the same allocations give the same
  bytes whenever the collections came.
- **Builtins leave no trace.** Calling a builtin never writes into the builtin prefix,
  the part of the heap every VM of a build starts with: no cached hash, no flag set on
  first use, no shape transition added. The shapes of objects builtins create (iterator
  results, match results, descriptors, errors) are in each VM's shape tree from the
  start, so two runs that use builtins in different orders and keep nothing leave the
  same image.
- **Nothing depends on addresses.** Map and Set rehash after every collection instead
  of hashing by address, and shape transitions are strong, so the shape tree does not
  depend on when collections ran ([heap](heap.md)).
- **Out of memory** at the heap cap is a JavaScript error at a point the program
  determines; the host failing to provide memory is kept separate ([memory](limits.md#memory)).

> **Trade-off.** Byte-identical heaps over equal outputs only. Equal images make
> suspension bugs visible before they change any output, and make "did these two runs
> agree?" one hash comparison. The cost: every heap design choice must keep the layout
> independent of timing, which rules out weak shape transitions, address-based hashing
> and opportunistic collections, and makes Map and Set rehash after every collection.

## Deterministic mode

By default the `Sandbox` behaves like an ordinary engine: the clock and time zone follow
the host's, `Math.random` is seeded from the host's entropy, and weak references are
collected. With `deterministic: { startedAt, seed }` ([JavaScript
API](js-api.md#deterministic-runs)):

- `Math.random` and the string hash's key are seeded from `seed`; the time zone is UTC;
- weak references are strong;
- the clock starts at `startedAt` and moves only when an async result is applied: to the
  host's clock when the result was settled, never backwards. The run records each
  result it applied with that clock, its **deliveries** (`run.deliveries`).
  `performance.now()` follows it: 0 when a run begins (`performance.timeOrigin` is the
  clock then, `startedAt` for the sandbox's first run), 1000 after a result settled a
  second later.

The same code, parameters, sync results and async results in the same order then do the
same thing on every run, with any fuel slice. A snapshot keeps the clock,
`Math.random`'s state and the ids of the run's host calls, so a loaded run makes the
calls an uninterrupted run makes, under the same ids. It loads only into a sandbox that
is deterministic too.

## When a snapshot is refused

A host that keeps a deterministic run's snapshots keeps its deliveries beside them: per
result, the call (id, function, arguments), the outcome and the clock. It can take them
from the run as it saves (`run.takeDeliveries()`, which drops them from the run), so that
a long run does not hold every result in memory; all the takes, in order, are the
deliveries of the whole run. When a newer
build refuses a snapshot, the host makes a sandbox with the same options and passes
those deliveries to `begin` (`deliveries`). The sandbox applies each one once its call
is open, checks that the call is the one recorded, and hands the run back idle where the
original was after its last result, waiting on the same calls. If the new build or a
changed script makes another call, or the same call with other arguments, the re-run
stops with a `diverged` error that names the first difference.

No async host function runs during a re-run: every result comes from the deliveries.
Sync host functions are called as the script calls them, and the host stubs those whose
effects it already has, such as output it showed or data it stored. A re-run costs the
whole computation again, and its fuel may differ slightly where builtins changed. What
the re-run checks is that the script makes the same calls.

> **Trade-off.** Re-running from the results over keeping the old build alive. The
> results are small and the host has them anyway, and a re-run lands the run in the new
> build. The cost: it executes everything again, and it works only for runs that were
> deterministic from their start.

## Canonical hashes and journals

To check that two runs agree, a host compares **canonical hashes**: `vm_canonical_hash`
is a 64-bit FNV-1a hash of the image a copying collection would leave, computed on a
copy. That collection lays the heap out breadth-first from the roots, so garbage, the
order of allocation and the moment of the last collection do not affect it: it
identifies the object graph. A re-run from its deliveries reaches the canonical hash,
and the snapshot bytes, of the original at every idle point.

A deterministic `Sandbox` can also record a run as a **journal** (`journal` in the run
options): the start (engine build, code, parameters, hash), every sync call and its
outcome, every async result with its clock, a hash at every idle point, and the end.
`sandbox.replay(journal)` runs the script again without calling any host function,
answers from the journal, and compares the hashes along the way. A difference is a
`diverged` error that says where.

> **Trade-off.** Journals of inputs, checked by hashes, over saved states. A journal is
> small and says where a replay went wrong. The cost: a replay re-executes everything,
> and it must run on the same engine build, since another build may do the same thing in
> another number of steps.

## Where determinism ends

- **The host's memory.** The host failing to provide memory below the cap depends on the
  machine; it stops the run with its own status ([memory](limits.md#memory)).
- **Weak references in the default mode.** When a `WeakRef`'s target dies depends on
  when collections run.
- **Fuel across builds.** Which builtins run as Rust, and what they charge, is part of
  the build, so another build may spend different fuel on the same script.
- **Other builds.** Journals and canonical hashes are tied to the build hash, which
  covers the engine's sources and features. Images load only into the build that made
  them ([images](images.md#what-an-image-depends-on)). A run loaded from a snapshot into
  another build runs that build's code for every function it does not wait in, and a
  re-run in another build is checked by its calls, not by hashes.
- **The clock in the default mode.** Without `deterministic`, the Sandbox sets the clock
  before every fuel slice, so `Date.now()` and `performance.now()` depend on timing.
  Its default clock is the host's wall clock (`Date.now()`) refined between its ms ticks
  by `performance.now()`, not the monotonic clock alone, which drifts from wall time (it
  stops while a laptop sleeps) and would put `Date` off. The time origin is the clock at
  the run's first slice, and a loaded snapshot's run counts the time it was suspended.

> **Trade-off.** Determinism as an opt-in mode. Strong weak references and a virtual
> clock are not what a script expects from an ordinary engine, and a host that never
> runs scripts again gains nothing from them. The cost: the mode is chosen up front, and
> a run that did not start deterministic cannot be run again to the same state.

## Where to look

- [`js/src/sandbox.ts`](../../js/src/sandbox.ts): deliveries, re-runs, journals and
  replay; [`js/test/determinism.test.ts`](../../js/test/determinism.test.ts): re-runs of
  the harvested corpus checked at every idle point.
- [`crates/djs-core/src/vm/mod.rs`](../../crates/djs-core/src/vm/mod.rs):
  `canonical_hash`, `set_now`, `set_time_origin`, `set_random_seed`, `set_weak_refs`.
- [`scripts/determinism/`](../../scripts/determinism/): the native-versus-wasm check.

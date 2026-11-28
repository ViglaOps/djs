# Snapshots

A script may wait minutes for a tool or a person. Keeping its sandbox in memory all that
time is wasteful, and a restart of the host would lose it. While a run only waits for its
host calls, djs can write it out as a **snapshot**: its objects, its functions stopped at
their `await`s and its open calls, as data. Loading the snapshot into a fresh sandbox,
later and in another process, continues the run where it stopped.

> **In short.** A snapshot is taken at an idle point, where the run only waits for host
> calls. It stores the run's data as records with named fields, and names builtins, host
> values and code instead of storing them. The loading djs compiles the scripts again
> and checks every function the run waits in by its bytecode hash, so a later build loads
> the snapshot or refuses it with the reason.

A snapshot is not an image. An image is a copy of a VM's memory that stays inside one
build and one process ([images](images.md)); a snapshot is the form of a run that
outlives the process.

## A run that waits

On this site, a `debugger;` statement in a live example makes the run wait: the
statement awaits a host call that the page settles when you continue, as if the run
waited for a tool. At the pause the page writes the run out as a snapshot and throws its
sandbox away. Open the **Snapshot** tab at the pause to see what it holds. **Continue**
loads the snapshot into a fresh sandbox, which runs on to the next `debugger;` or the
end:

```js live
async function fetchPage(n) {
  const page = { n, items: [n * 10, n * 10 + 1] };
  debugger;            // a tool call would wait here
  return page;
}
const pages = [];
for (let n = 1; n <= 3; n++) {
  pages.push(await fetchPage(n));
  console.log("got page", n, "of 3");
}
const items = pages.flatMap((p) => p.items);
console.log(items.join(" "));
return items;
```
<!-- gen:run -->
```text
got page 1 of 3
got page 2 of 3
got page 3 of 3
10 11 20 21 30 31
```
<!-- /gen -->

At the first pause, three things are in the middle of running: `fetchPage(1)`, stopped
at its `debugger;`; the body, stopped at `await fetchPage(n)` halfway through
`pages.push(...)`; and the `for` loop, at `n = 1`. The Snapshot tab shows each stopped
function with where it waits, its variables as JavaScript values, and a `?` on each part
that says why the snapshot holds it. Hovering a value lights up every place the same
object is reached from. Below that come what the snapshot names instead of storing, its
size, the records as djs stores them, and the bytes.

### What the snapshot holds

`describeSnapshot` and `djs describe` write what the Snapshot tab shows as text, here
for the first pause:

<!-- gen:snapshot -->
```text
example.js, paused at debugger; (2.6 KB, 21 records)

a pause at debugger; (open call 1): the run waits until it is continued
  · open call 1 is record #6 (HostCall), its promise #8
  fetchPage(n = 1) is stopped at `debugger;` (line 3)
       3 |   debugger;            // a tool call would wait here
         |   ^
    page = { n: 1, items: [10, 11] }
    · activation #10 (Object.Generator, awaiting) continues at pc 45; its frame #11
    · its frame holds callee, this, 1 argument, 2 locals, nothing on the operand stack
    · its promise #12
  the body is waiting for fetchPage, at `await fetchPage(n)` (line 8), halfway through
    pages.push(…)
       8 |   pages.push(await fetchPage(n));
         |              ^
    fetchPage = function fetchPage, pages = [], n = 1, items = undefined
    · activation #17 (Object.Generator, awaiting) continues at pc 32; its frame #18
    · its frame holds callee, this, 0 arguments, 5 locals, operand stack
        Array.prototype.push, #20
    · its promise #3
  the run's result is a promise that is still pending
    · promise #3 (Object.Promise), pending

on the global object: console, debugger()
named, not stored (a loading djs must have them):
  the code of fetchPage and the body: the same bytecode, since they are stopped halfway
    (checked by hash)
  builtins every djs has: Object.prototype, Promise.prototype, %AsyncFunctionPrototype%,
    Array.prototype, Array.prototype.push, Function.prototype
  from the host: console, debugger()
  · fetchPage is example.js 0..151, bytecode hash 1e85731ee0e5eed7
  · the body is example.js 0..363, bytecode hash e12c4ee85db34661

2.6 KB: 1.7 KB name the 11 kinds of data and their fields, so a later djs can read it;
  370 bytes is the script's text, compiled again when the snapshot loads; 454 bytes is
  the run's own data: 21 records and 12 strings; 49 bytes name what it refers to without
  storing it: builtins, host values, functions.

how djs stores it: 21 records, each a kind with named fields
  #0 Patch.Global (17 B) the global object: props {console = console, debugger = debugger}
  #1 Patch.GlobalLex (6 B) the global scope's let and const: (empty)
  #2 Patch.SymbolRegistry (6 B) the Symbol.for registry: (empty)
  #3 Object.Promise (10 B) the run's result: state pending
  #4 ValueArray (2 B) rejections of the VM: (empty)
  #5 ValueArray (4 B) hostCalls of the VM: VALUES [#6]
  #6 HostCall (9 B) open call 1: ID 1, FN debugger, ARGS #7, PROMISE #8
  #7 ValueArray (2 B) ARGS of #6: (empty)
  #8 Object.Promise (11 B) the promise of debugger(): state pending, reactions #9
  #9 ValueArray (7 B) reactions of #8: VALUES [undefined, #10, #10]
  #10 Object.Generator (16 B) the activation of fetchPage(n = 1): state awaiting, frame #11, pc 45, hp…
  #11 ValueArray (22 B) the frame of fetchPage(n = 1): VALUES [#13, undefined, 1, 0, 2, 29, 1, 0, unde…
  #12 Object.Promise (11 B) the promise of fetchPage(n = 1): state pending, reactions #15
  #13 Object.Function (8 B) function fetchPage: template code of fetchPage
  #14 Object.Ordinary (16 B) page: props {n = 1, items = #16}
  #15 ValueArray (7 B) reactions of #12: VALUES [undefined, #17, #17]
  #16 Object.Array (12 B) page.items: elements [10, 11], length 2
  #17 Object.Generator (16 B) the activation of the body: state awaiting, frame #18, pc 32, hp 2, prom…
  #18 ValueArray (29 B) the frame of the body: VALUES [#19, undefined, 0, 0, 0, 0, 3, undefined, #17, …
  #19 Object.Function (8 B) the body: template code of the body
  #20 Object.Array (8 B) pages: length 0
  bytes per section: types 1772, strings 154, builtins 7, intrinsics 1, host 5,
    scripts 370, functions 29, records 228, vm 72
```
<!-- /gen -->

The one open call is the pause itself. `fetchPage(1)` is stopped at its `debugger;` with
its variable `page`. The body waits for it at `await fetchPage(n)`, and what it had
already evaluated of `pages.push(...)`, the method and the array, sits on its operand
stack. The body's promise is the run's result, still pending. That chain, from each open
call through the activations that await it to the run's result, is what a waiting run
looks like; with `Promise.all` several chains meet.

Then come what a loading djs must have: the code of the two stopped functions (checked
by hash), the builtins, and the host's `console` and `debugger`. In a snapshot this
small, most bytes describe the record types so that a later djs can read them; the run's
own data is a few hundred bytes. The indented `·` lines and the record list are the
storage layer ([below](#what-a-snapshot-contains)).

Each Continue resumes from the snapshot alone. A later snapshot grows with the run's
data, not with the number of times the run was resumed, because a loaded run is the same
heap the original was.

### The same steps as host code

**Copy** gives the snapshot's bytes as base64, **Download** as a file, and **Link** puts
them in the fragment of a link to [this page's restore box](#restoring-a-snapshot-here),
which no server sees. **Continue** is a load and a settled call. With the JavaScript
interface ([runs the host drives](js-api.md#runs-the-host-drives)), in node:

```ts
const options = { debugger: true, console };          // the setup of this site's examples
const sandbox = await Sandbox.create(options);
const run = sandbox.begin(code, {}, { filename: "example.js" });  // to the first pause
const snapshot = run.snapshot();                      // the bytes: Download
const text = Buffer.from(snapshot).toString("base64"); // as text: Copy, Link
sandbox.dispose();                                     // the run lives on only as `text`
// ... stored anywhere: a file, a database row, a queue; read back later, elsewhere:
const again = await Sandbox.create(options);           // the same options
const resumed = again.loadSnapshot(Buffer.from(text, "base64"));
for (const call of resumed.calls) resumed.settle(call.id, { ok: true, value: undefined });
await resumed.advance();                               // Continue: to the next pause or the end
```

The command line reads the same snapshot ([the command line](cli.md#snapshots-on-the-command-line)):
decode what Copy gave, describe it, and go on from it, pausing at the next `debugger;`
and from there to the end:

```sh
$ pbpaste | base64 -d > pause.snapshot
$ djs describe pause.snapshot
$ djs resume --debugger next.snapshot pause.snapshot
got page 1 of 3
djs: paused at example.js:3:3, wrote next.snapshot
$ djs resume next.snapshot
got page 2 of 3
got page 3 of 3
10 11 20 21 30 31
```

`djs resume` gives the loaded run the host values the site's examples have, `console`
and `debugger`, so a snapshot from this page continues there. The second `resume` has
no `--debugger`, so it runs through the remaining pauses.

## Restoring a snapshot here

Paste a snapshot as base64 below (from Copy or `base64 pause.snapshot`), or follow a
Link, which fills it in. The box shows what the snapshot holds, puts its script into the
editor and loads it into a fresh sandbox, from where Continue goes on. Without a
snapshot, the example runs as any other; its two calls wait at once, so its snapshot
shows how `Promise.all` waits for both:

```js live restore
const cart = new Map([["apple", 2]]);
let total = 0;
async function add(item, n) {
  cart.set(item, (cart.get(item) ?? 0) + n);
  debugger;            // both calls wait here at once
  total += n;
}
await Promise.all([add("pear", 1), add("apple", 3)]);
console.log([...cart].join(" "), total);
```
<!-- gen:run -->
```text
apple,5 pear,1 4
```
<!-- /gen -->

A snapshot this page cannot load is refused with the engine's reason, and its contents
still show. That happens for one written by a build whose waiting functions compile
differently ([later builds](#later-builds)), or one that names a host value this site
does not give, such as a snapshot of `djs run --body`, whose run also has `tools`,
`print` and `later` ([host values](#host-values)).

## Idle points

A snapshot is taken only at an **idle point**: the run waits for async host calls or has
ended, its job queue is empty, no host result waits to be applied, and no function is on
the stack. Everything in progress is then an async function stopped at an `await` or a
generator stopped at a `yield`, whose frame is a record in the heap. A run that is
computing has frames on the interpreter's stack and may be inside a builtin. A host that
must persist such a run gives it fuel until it reaches an idle point, or keeps the last
snapshot it took.

Inside one process, a run can stop between any two instructions and be kept as an image
([suspension](suspension.md)); a snapshot is for keeping a run beyond the process.

## Taking and loading a snapshot

- **A run the host drives** ([the JavaScript interface](js-api.md#runs-the-host-drives)):
  while it is idle, `run.snapshot({ states })` writes it. `sandbox.loadSnapshot(bytes)`
  loads it into a fresh sandbox made with the same options and returns the run with its
  open calls. Snapshotting a run that is not idle is a `misuse` error.
- **The command line**: `djs run --snapshot-after K OUT`, `--snapshot-every-idle`,
  `--debugger OUT`, `djs resume`, `djs describe`, and the REPL's `.snapshot` and
  `.restore` ([the command line](cli.md#snapshots-on-the-command-line)).

The open host calls travel with the run under the ids the VM gave them. Each can carry
the host's own state of the call (`states`, JSON data such as a deadline or a request
id), which comes back as the loaded call's `state`. After a load, the host continues each
call from that state, issues it again or rejects it; the run only waits for its outcome.

The fuel the run used travels too, so a `maxFuel` budget holds across any number of
snapshots and loads ([limits](limits.md#slices-and-budgets)). So do the clock and
`Math.random`'s state of a [deterministic](determinism.md#deterministic-mode) run.

## What a snapshot contains

A snapshot is binary and describes itself. It has:

- a header with the format version;
- the **record types** it uses: each kind's name, its fields' names and types, and a
  digest of both;
- the **strings** the records use;
- the **builtins** it refers to, by path (`Promise.prototype.then`,
  `%ArrayIteratorPrototype%.next`), and internal builtin kinds by name;
- the **host values** it refers to, by the host's names;
- the **scripts**: name, parameters, compile options and source text;
- the **functions** it refers to, each as its script, its span of source text and a
  hash ([below](#code-compiled-again));
- the **records**, one for every cell the run can reach beyond the builtins;
- the **VM record**: the interpreter's state, the host call table, the host's handles,
  and the realm's own values (`Math.random`'s state, the clock, the time zone offset,
  the module registry).

Generic cells (a value array, a box for a captured variable, a host call, a BigInt) are
written field by field from the engine's layout table. Objects are written by class
(`Object.Promise`, `Object.Generator`), with their prototype, their own properties in
order, their elements and their internal slots by name. Indexes and caches are left out
and rebuilt on load: shapes and property tables, a Map's or Set's hash index, a RegExp's
compiled program. A string is its content, whatever form it had in the heap.

The global object, the global lexical scope and `Symbol.for`'s registry, which every VM
has of its own, are written as patches over a fresh VM's: the keys the run deleted and
the properties it added or changed.

Values keep their form: an integer stays an integer. No heap offset, opcode number, atom
id or intrinsic number of the writing build appears in a snapshot.

## Code, compiled again

Code is never stored. Every reference to compiled code is written as a function: its
script and the span of source text it was compiled from. The loading engine compiles
every script again and finds each function by its span.

A suspended frame is stored as it is: callee, `this`, arguments, frame header, locals,
operand stack, and the position of the instruction it resumes at. Those numbers mean the
same on load because the code they index is checked to be the same. Each function
carries one of two hashes:

- a function with a frame in the snapshot carries its **bytecode hash**: every
  instruction by name with its offset and operands (atoms by their strings, intrinsics by
  name, constants by value), the frame's shape, the exception handlers and the name.
  Line tables, local names and inline caches are left out, since they change no
  position's meaning;
- a function held only as a closure carries its **interface hash**: parameters,
  `length`, name, flags and its captured variables by name. Its code may change: the
  loaded closure runs the new build's code over the same captured variables.

A test pins the bytecode hash of every function of the test corpus that can wait, so a
compiler change that would refuse such snapshots is one its author sees and decides on.

## Host values

What the host gave the sandbox is named, never written: its host functions by identity,
its namespaces, `values`, the host modules' namespaces and the JSON boundary's converting
functions. The loading sandbox must be made with options that give the same names, and
the run uses that sandbox's own values: a script's `tools` is the loading sandbox's
`tools`. A name the loading sandbox lacks is a `misuse` error before anything is loaded,
and so is a sandbox that differs in `deterministic` or `frozenBuiltins`.

## Later builds

A snapshot names everything a build is free to renumber, so a later build loads it when
it agrees on what the snapshot names, and refuses it with the reason when it does not:

| a later build that changed | loads the snapshot? |
| --- | --- |
| opcode numbers, intrinsic numbers, atom ids, where builtins sit in the base | yes |
| the code of a function that is not waiting (a closure, a helper) | yes: the closure runs the new code |
| a cell's layout: fields moved, added, or removed while at their zero state | yes |
| the bytecode of a function the run waits in | no: "the bytecode of the function at 120..380 of script 0, which has a stored frame, differs in this build", with both hashes |
| a builtin's path, an intrinsic's name, a field that still holds state | no, naming it |

A field the snapshot lacks starts at zero in the loaded cell, the state every new cell
starts in. A field the snapshot has and the loading build lacks is refused unless it
holds zero. A refused load leaves the sandbox unusable, and the host disposes of it. It
can then keep the previous build for the runs in flight, treat the open calls as
interrupted, or, for a deterministic run, begin it again from its script with the
results it had ([determinism](determinism.md#when-a-snapshot-is-refused)).

Loading checks what it builds before anything runs: every count and index in the bytes,
each object's internal slots against what its class's code relies on, each suspended
frame against its code, and then the whole heap as a restored image is checked
([images](images.md#what-an-image-depends-on)). A damaged snapshot is therefore refused
rather than run wrong. That is not a security boundary: a host loads only snapshots it
wrote.

> **Trade-off.** Records with named fields over an image of the heap. An image would
> capture any stop, even inside a builtin, but it holds the layouts, opcodes and internal
> ids of the build that wrote it, which change with nearly every engine change. Named
> records keep a snapshot loadable across every change that leaves the waiting
> functions' bytecode alone. The cost: snapshots exist only at idle points, a change to
> how a waiting function compiles refuses the snapshots that wait in it, and every kind
> of internal state needs a name.

## What cannot be snapshotted

Snapshotting refuses, with a `misuse` error that says what it met and where, a run that
holds:

- a `WeakRef` or a `FinalizationRegistry` (`WeakRef: an object of class WeakRef`):
  which of their targets are still alive depends on the collector;
- a builtin it changed, such as a property written to `Array.prototype` (`the builtins
  were written`): the loading engine has its own builtins, and the snapshot names them.
  In a sandbox created with `frozenBuiltins: true` such a write fails where the script
  makes it ([frozen builtins](builtins.md#frozen-builtins));
- a host value the host has no name for.

The run goes on, and the host can snapshot it at a later idle point.

## Describing a snapshot

`djs describe file.snapshot` and `sandbox.describeSnapshot(bytes)` describe one for
people, as [above](#what-the-snapshot-holds). Activations no open call leads to (a
generator stopped at a `yield`) come after the await chains. Local names and source
positions are not in the snapshot: the describer compiles the stored script again, as a
load does, and reads them from its debug information.

`djs describe --json file.snapshot` and `sandbox.inspectSnapshot(bytes)` give the same as
data, for tools and for this site's Snapshot tab: every section with its byte range,
every record with its fields and what holds it, and the run as a tree from its open
calls. Its `format` field is the snapshot format's version.

`sandbox.callSite(id)` says where the run waits on open call `id`: the file, line and
column of the innermost `await` waiting on it, also after any number of loads. The live
examples' pause lines come from it. `describeSnapshot`, `inspectSnapshot` and `callSite`
are in the docs module only ([the module builds](host.md#the-module-builds)); the
shipped module throws a `misuse` error for them.

## Pauses at `debugger;`

With the sandbox's `debugger` option, `debugger;` in an async function awaits a call of
the async host function `debugger`, so the run is idle there and can be snapshotted. The
live examples and the command line's `--debugger` work this way. Without the option, or
outside an async function, `debugger;` does nothing.

## Where to look

- [`crates/djs-core/src/vm/snapshot/`](../../crates/djs-core/src/vm/snapshot/): snapshots. [`crates/djs-core/src/vm/snapshot/export.rs`](../../crates/djs-core/src/vm/snapshot/export.rs): the writer;
  [`crates/djs-core/src/vm/snapshot/import.rs`](../../crates/djs-core/src/vm/snapshot/import.rs): the loader;
  [`crates/djs-core/src/vm/snapshot/inspect/`](../../crates/djs-core/src/vm/snapshot/inspect/): `describe` and the JSON;
  [`crates/djs-core/src/vm/snapshot/check.rs`](../../crates/djs-core/src/vm/snapshot/check.rs): the checks on load;
  [`crates/djs-core/src/vm/snapshot/hash.rs`](../../crates/djs-core/src/vm/snapshot/hash.rs): the bytecode and interface hashes;
  [`crates/djs-core/src/vm/snapshot/schema.rs`](../../crates/djs-core/src/vm/snapshot/schema.rs): the slot names of every object class;
  [`crates/djs-core/src/vm/snapshot/wire.rs`](../../crates/djs-core/src/vm/snapshot/wire.rs): the encoding.
- [`js/src/sandbox.ts`](../../js/src/sandbox.ts): `Run.snapshot`, `loadSnapshot`,
  `describeSnapshot`, `inspectSnapshot` and `callSite`.
- [`tests/snapshot/`](../../tests/snapshot/): the programs the snapshot tests stop at
  every idle point, and the pinned bytecode hashes of the corpus's waiting functions.
- [`examples/sleep-snapshot/`](../../examples/sleep-snapshot/): a complete host that
  snapshots a waiting run and continues it in another process.

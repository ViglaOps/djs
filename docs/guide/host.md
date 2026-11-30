# Wasm boundary

A host (an agent's codemode, a test runner, a browser page) loads the djs-wasm module,
gives it a script and the tools the script may call, and reads the result, all through
the module's numbered operations. Most hosts never use them directly: the `Sandbox` of
the [JavaScript API](js-api.md) wraps them.

> **In short.** djs-wasm has one import, the host's interrupt poll, and one exported
> function that runs numbered integer operations. The host drives a run with fuel slices and answers host calls by
> id. Values go in through a compact binary wire format and come out through a reader
> that decodes the VM's arena in place.

## A module that needs nothing

`djs_wasm.wasm` ([`crates/djs-wasm`](../../crates/djs-wasm/)) is a thin export layer over
the Rust `Vm`. Its one import is `env.djs_interrupt() -> i32`, the host's "should the run
stop?": `WebAssembly.instantiate(module, { env: { djs_interrupt: () => 0 } })` works in
node, in a browser or in any other wasm runtime (`djsImports` in
[`js/src/abi.ts`](../../js/src/abi.ts) makes the object). What a VM would normally ask its
environment for comes in as data: the host sets the clock before each slice
(`vm_set_now`), the random seed and the time zone; there are no files or network.

The VM asks the interrupt about every 64K units of fuel and of a builtin's work (about a
tenth of a millisecond), and before a garbage collection. A nonzero answer ends the run
where it is, inside a long sort or split too: `vm_run` returns INTERRUPTED and the call is
abandoned, as by `vm_abort`. The answer should stay nonzero until then. A host whose
thread is busy in wasm can only be asked this way: another thread sets a flag in a
`SharedArrayBuffer` that the poll reads with `Atomics.load`, or the poll compares the
time with a deadline.

A panic in the engine is a bug, never something a script can cause (every limit is a
thrown error). It traps, and the host discards the instance. The shipped module leaves
heap bounds checks to wasm ([the arena](arena.md#offsets-not-pointers)), so such a bug
may also corrupt that VM, but never anything beyond its instance, and every sandbox has
its own instance. The shipped module carries
no panic messages or formatting code, to stay small: a panic is a bare `unreachable`
trap, which the `Sandbox` reports as an engine panic. A debug build records the message
first (`djs_panic_ptr`, `djs_panic_len`), and a native build reproduces it.

### The stack

The module links a 128 KiB shadow stack at the bottom of memory. The parser's nesting
limits need about that much ([limits](limits.md#nesting-in-source)), and loading a
snapshot compiles the run's scripts again inside one operation, which cannot stop
halfway to ask for a larger stack.

A host can also give one call a larger stack. With the elastic stack on
(`djs_elastic_stack(1)`), a compile that would nest deeper stops before it has any
effect: `vm_compile_file` returns `-1` (`u32::MAX`), `vm_run` the status NEED_STACK. The
host takes a block with `djs_stack(len)`, which returns its end, points the exported
`__stack_pointer` there, makes the same call again (`vm_run` with fuel 0 continues with
the fuel the stopped run had left), restores the pointer and frees the block with
`djs_stack(0)`. Heap and fuel come out the same whether a compile stopped or not. Without
the switch, deep nesting traps on the small stack.

If some path still exhausts the stack, the stack pointer wraps below 0 and the instance
traps with "memory access out of bounds". Because the module exports its stack pointer,
the `Sandbox` can tell this case apart: it reports "stack overflow: the engine's wasm
stack is exhausted" and never calls into that instance again.
[`js/src/trap.ts`](../../js/src/trap.ts) does the stack moves and this report for the
`Sandbox`.

### The Unicode tables

The property tables of `\p{…}` in regular expressions (about 26 KB) and the normalization
tables (about 23 KB) live in two custom sections, `djs_props` and `djs_norm`, not in
memory, where they would cost every instance for code few scripts reach. They load on
demand through the same protocol as the stack: with the elastic stack on, an operation
that needs a table (a compile whose source may hold `\p{`, `new RegExp` with such a
pattern, `normalize` beyond Latin-1, `localeCompare` with a combining mark) stops before
it has any effect.
`vm_compile_file` then returns `-2` (`u32::MAX - 1`), `vm_run` the status NEED_TABLES,
and `vm_tables_need(vm)` names the families as bits (1 properties, 2 normalization). For
each, the host writes the section's bytes at `djs_tables_ptr(family, len)`, calls
`djs_tables_set()` (which checks their length and hash), and repeats the call. The
instance keeps the tables for its later VMs. Without the elastic stack, a property
escape is a `SyntaxError`, `normalize` throws a `TypeError` for a string that would need
the tables, and `localeCompare` falls back to code point order.

> **Trade-off.** An import-free ABI of integer functions over a richer binding such as
> the component model or wasm-bindgen. The module runs anywhere with nothing to wire up,
> and the boundary is small enough to list in one table. The cost: the host does the
> bookkeeping (handles, buffers, fresh views of memory after every call), which is why
> the `Sandbox` exists.

## Buffers, handles and numbers

The module exports its memory, its stack pointer and one function,
`djs(op, a, b, c, d, e, f, t)`. It runs operation number `op` with the integer arguments
`a` to `f` and the float `t`, ignores the ones the operation does not take, and returns
an `i32`. The float carries the clock of `vm_set_now`, `vm_set_time_origin` and
`vm_resolve_host_call_at`;
everything else is an integer. [`js/src/abi.ts`](../../js/src/abi.ts) turns an instance into
functions by operation name (`djsExports`), the names used below. There is a single
export because a JavaScript engine makes a function object for every export of every
instance, a noticeable share of the cost of `new WebAssembly.Instance`. Operation 0 is
`djs_abi_version`, which names the ABI and which the `Sandbox` checks; `djs_has(op)` tells
whether a build has an operation (the docs build has more, and an unknown one returns
0).

Data crosses through two buffers in linear memory:

- The **staging** buffer, host to module. `djs_staging(len)` makes it at least `len`
  bytes and returns its address. The host writes source text, names, wire data or
  argument handles there, then calls the operation that consumes them. An operation that
  takes several pieces takes their lengths and reads them in order (`vm_compile_file`:
  the file name, the parameter names, the source).
- The **out** buffer, module to host. Operations that return data (an error message,
  display text, value bits, a host call record, a snapshot) fill it, and the host reads
  it at `djs_out_ptr()` and `djs_out_len()`.

Both stay valid until the next call into the module. Any call can grow memory, which
detaches the host's `ArrayBuffer`, so the host takes new views after every call.

VMs are numbered from 1, so one instance can hold several. A value that must outlive a
call is a **handle**: a slot in a table of GC roots in the VM's heap, numbered from 1. As
an argument, handle 0 means `undefined`; as a result, 0 means failure, with the reason as
UTF-8 text in the out buffer. The host frees handles with `vm_handle_free`. Using a freed
VM or handle traps.

## The operations

The shipped module has <!--n wasm/ops-->58<!--/n--> operations:

| area | operations |
| --- | --- |
| buffers and build | `djs_staging`, `djs_out_ptr`, `djs_out_len`, `djs_abi_version`, `djs_has`, `djs_build_hash`, `djs_panic_ptr`, `djs_panic_len`, `djs_debug_panic` |
| stack and tables | `djs_elastic_stack`, `djs_stack`, `djs_tables_ptr`, `djs_tables_set`, `vm_tables_need` ([above](#the-stack)) |
| the base image | `djs_base_coded_ptr`, `djs_base_inject_ptr`, `djs_base_inject`, `djs_base_ptr`, `djs_base_len` ([below](#the-base-in-the-module)) |
| VMs | `vm_new` (a heap cap; flag 1: frozen builtins), `vm_free`, `vm_arena_ptr`, `vm_arena_len`, `vm_collect` |
| code | `vm_compile_file` (a Script, or a codemode body with parameter names, under the file name stack traces show; option bits for TypeScript and `debugger;` pauses) |
| values in | `vm_decode_wire`, `vm_string_reserve`, `vm_bytes_reserve`, `vm_global`, `vm_new_object`, `vm_define`, `vm_new_error` |
| values out | `vm_handle_bits` (a value's 64 bits, for the reader), `vm_display`, `vm_promise_state`, `vm_handle_free` |
| running | `vm_call`, `vm_run`, `vm_fuel_used`, `vm_abort`, `vm_result`, `vm_outcome`, `vm_take_unhandled_rejections` |
| host functions and calls | `vm_new_host_function`, `vm_new_async_host_function`, `vm_host_call`, `vm_host_call_info`, `vm_new_host_calls`, `vm_resolve_host_call`, `vm_resolve_host_call_at` |
| the environment | `vm_set_now`, `vm_set_time_origin`, `vm_set_time_zone_offset`, `vm_set_random_seed`, `vm_set_weak_refs`, `vm_canonical_hash` ([determinism](determinism.md)) |
| snapshots | `vm_snapshot`, `vm_load_snapshot`, `djs_snapshot_needs` ([below](#snapshots)) |
| docs module only | `djs_disasm`, `djs_snapshot_describe`, `djs_snapshot_inspect`, `vm_call_site` ([the builds](#the-module-builds)) |

`vm_call_site(vm, id)` writes where the run waits on open call `id` as `line:col:file`:
the `await` of the innermost activation waiting on it, directly or through
`Promise.all` and the like. The `Sandbox` offers it as `callSite(id)`, and this site's
live examples use it to say where a run paused.

### Snapshots

A [snapshot](snapshots.md) names what belongs to the host instead of writing it, so the
operations take the host's names along with the bytes. Their tables are little-endian
words and length-prefixed UTF-8 strings in the staging buffer:

| operation | does |
| --- | --- |
| `vm_snapshot(vm, len)` | writes the host's run in the idle VM, with the scripts' texts, into the out buffer and returns its length, or -1 with the reasons it refuses. Staging holds the host functions (id, identity), the host values (handle, name) and the host's data, a string |
| `vm_load_snapshot(vm, len)` | loads a snapshot into a fresh VM set up as the one that wrote it. Staging holds the snapshot, the host functions (id, handle, identity) and the host values (handle, name). The out buffer then holds the open calls' ids and the host's data; on a refusal, the reasons, and the VM is to be freed |
| `djs_snapshot_needs(len)` | the host values and functions a snapshot names, so the host can make lazily made ones before the load |
| `djs_snapshot_describe(len)` | a description for people, as text (docs module only) |
| `djs_snapshot_inspect(len)` | the same for tools, as JSON (docs module only) |

A snapshot names builtins by their paths in the base. Since the instance's first VM took the base as its
arena, the host hands the base over again before the first snapshot operation, as for a
second VM. `vm_snapshot` leaves the VM as it was, so the run can go on there or in
whichever sandbox loads the snapshot.

## Driving a run

A run is a loop on the host side. The host compiles the script as a codemode function
body (`vm_compile_file`; leading import declarations compile to nothing, and the host
passes the imported values as parameters of those names), starts the call (`vm_call`,
the argument handles in staging) and calls `vm_run` with a fuel slice and the fuel its
budget has left in all, the slice included (`Infinity` for none). `vm_run` returns a
status; the host acts on it and runs again:

![How a host drives a run](img/run-loop.svg)

| status | the host then |
| --- | --- |
| 0 DONE, 1 THREW | takes the value with `vm_result` and reads it |
| 2 OUT_OF_FUEL | checks its deadline, runs again or gives up (`vm_abort`) |
| 3 HOST_CALL | serves the sync call the VM is parked on, resolves it, runs again |
| 4 IDLE | waits for one of the open async calls, resolves it, runs again |
| 5 HOST_OUT_OF_MEMORY | the host could not back the heap below its cap: the call is abandoned, the VM stays usable |
| 6 NEED_STACK | elastic stack only: moves the stack to a larger block and runs again with fuel 0 ([above](#the-stack)) |
| 7 NEED_TABLES | elastic stack only: hands over the tables `vm_tables_need` names and runs again with fuel 0 ([above](#the-unicode-tables)) |
| 8 OUT_OF_BUDGET | a builtin's work would have passed the budget: it stopped inside, all of the budget is used, and the call is abandoned (the VM is idle and usable) |
| 9 INTERRUPTED | the host's interrupt said stop: the run ended where it was and the call is abandoned (the VM is idle and usable) |

The fuel slice is how the host keeps control ([fuel](limits.md#fuel)). A long builtin
(a sort, a split, `JSON.parse`) can overshoot its slice, and the overshoot is charged to
the next one; it never passes the budget, though: where its work would, it stops
(OUT_OF_BUDGET). Between slices the host can check a
deadline, cancel the run with `vm_abort`, or leave it where it stopped ([suspend
anywhere](goals.md#suspend-anywhere)). `vm_fuel_used` tells how much the last `vm_run`
used. `vm_run` also runs the promise job queue to empty, so DONE means the script and
everything it started have finished.

## Host calls

The host makes a host function with a numeric id of its choosing and a name
(`vm_new_host_function`, `vm_new_async_host_function`) and binds it with `vm_define`: as
a global, as a member of a namespace object such as `tools`, or as a parameter of the
body. `vm_define` makes a non-enumerable property, as builtins have; its `flags` make it
enumerable (bit 0, for data such as the `code` of an error the host throws), freeze the
object afterwards (bit 1) or make the property read-only and non-configurable (bit 2).

- A **sync host function** parks the VM: `vm_run` returns HOST_CALL, and `vm_host_call`
  writes the call's record to the out buffer: `[call id, function id, this, args...]`,
  each value as its 64 bits. The bits are valid only until the next `vm_run` or
  collection, which moves cells, so the host reads the arguments right away. It sends
  its result in through the wire format and answers with
  `vm_resolve_host_call(vm, call id, ok, value)`: `ok` 1 returns the value from the call,
  `ok` 0 throws it there. An `Error` thrown there that has no stack yet, such as one
  made with `vm_new_error`, gets the call site's, as the script's own errors do.
- An **async host function** returns a promise at once, and the script goes on. After
  every `vm_run`, `vm_new_host_calls` lists the ids of the calls made since the last
  check, and `vm_host_call_info(id)` gives each one's record. Several can be open at
  once, as in `Promise.all(files.map(readFile))`. When nothing but open calls is left,
  `vm_run` returns IDLE. The host answers each with `vm_resolve_host_call`: `ok` 1
  fulfills the promise, `ok` 0 rejects it.

The open calls are a table in the heap, so a VM waiting on ten tools is as complete a
state as any other ([suspension](suspension.md#host-calls)).

A host function can also end the run, as an agent's `exit()` does: the host leaves the
call unresolved and calls `vm_abort`. That drops the call stack, the job queue, the
results not yet applied and the open calls. No more of the script runs, not even its
`finally` blocks, and the VM is ready for the next run.

Results of async calls arrive at any time: after a fuel slice, while the VM is parked on
another call, several at once. If the VM applied each one on delivery, the order of
promise callbacks would depend on the fuel slice and on network timing. So results are
**macrotasks**: they wait in the heap's inbox, and `vm_run` applies the oldest only when
the job queue is empty ([the job queue](suspension.md#the-job-queue)). A script's
behavior depends only on the order of the results.
`vm_resolve_host_call_at` also gives the time `Date` reads once the result is applied:
a virtual clock that moves only with results, the basis of
[deterministic runs](determinism.md).

> **Trade-off.** Results as macrotasks over applying them on delivery. Runs are
> reproducible, and a replay can deliver results one at a time at any fuel slice. The
> cost: a result waits until the current job queue drains, and the host cannot assume
> that a resolved call has run its callbacks when `vm_resolve_host_call` returns.

> **Trade-off.** Sync host functions park the whole VM. That keeps them simple to
> implement and to suspend, but only one can be outstanding at a time. Scripts that call
> tools concurrently need async host functions.

## The base in the module

A VM created with `vm_new` is a copy of the [base image](images.md#the-base-image), so
creating one is a memory copy, not an initialization. The module carries the base coded
with djs's own small compressor (<!--n wasm/base-coded kb-->45 KB<!--/n--> for the full build's <!--n base/bytes kb-->192 KB<!--/n-->), in a
custom section named `djs_base`. A custom section is outside linear memory; a copy in
memory would cost every instance pages for bytes it reads once.

The host hands the section to a fresh instance: `djs_base_coded_ptr(len)` returns room for
it, the host writes the bytes, and the instance decodes them when it first needs the
base, which takes a few milliseconds. A host decodes only once per compiled module: it
keeps the first instance's decoded copy (`djs_base_ptr`, `djs_base_len`) and writes it
into each new instance (`djs_base_inject_ptr`, then `djs_base_inject`). The inject checks
the length and a sample of the bytes. That catches a base from another module; it is not
an integrity check, since the host can write anywhere in the instance's memory anyway.
[`js/src/base.ts`](../../js/src/base.ts) does this for the `Sandbox`.

The decoded or written bytes become the first VM's arena, grown in place; the instance
keeps no copy and drops the coded bytes, which would otherwise block the arena's growth.
An instance that makes a second VM gets the section again. A fresh sandbox is
<!--n heap/sandbox-memory kib-->512 KiB<!--/n--> of wasm memory: the stack, the static data, the allocator's first pages and the
base.

## Values in: the wire format

Tool results are the data a codemode script receives: long strings, arrays of similar
objects, base64 images. Converting them into VM values is on the hot path ([cheap data
passing](goals.md#cheap-data-passing)). The usual way, `JSON.stringify` on the host and
`JSON.parse` in the VM, parses text the host has just produced and escapes and copies
every string twice.

djs uses its own binary format. [`js/src/wire.ts`](../../js/src/wire.ts) encodes a host
value in one pass: tagged numbers (`int8`, `int32`, `float64`), strings, arrays with their
holes, objects with repeated keys interned in a key table, and `Uint8Array`s as raw bytes.
Short strings and keys go as UTF-8, written with `TextEncoder.encodeInto`. A string of
1024 units or more goes the way both engines store it: as Latin-1 bytes when every unit
fits in a byte, otherwise as UTF-16 units, each written by Node's `Buffer` at the speed of
a memory copy. (A host without `Buffer`, such as a browser, uses UTF-8 for these too.)
The VM's decoder (`vm_decode_wire`) allocates every cell at its final size; it copies
Latin-1 and two-byte UTF-16 as they are and transcodes UTF-8 to the VM's one-byte or
two-byte strings in the same pass. It validates as it decodes: malformed
input is an error, never a corrupt heap. A Rust host writes the same format with its own
encoder (the [Rust API](rust-api.md) uses it).

A large string or `Uint8Array` on its own skips the wire format and the staging buffer;
this is the common case for a tool result passed as text. To tell a string's width, the
host tests it against `/[^\x00-\xff]/`: on a string V8 stores one byte per unit the
match fails without looking at the characters, on a two-byte one it stops at the first
wide unit. The host asks the VM for an empty string of that length and width
(`vm_string_reserve`), finds its characters in the arena (16 bytes past the string's
offset, which `vm_handle_bits` gives) and writes the string there with `Buffer.write`: one
copy, with no encoding on either side. A `Uint8Array` goes the same way into an empty one
the VM made (`vm_bytes_reserve`, which reports where its bytes are). The staging buffer,
which would otherwise keep the size of the largest result for the life of the instance,
does not grow: a 10 MiB ASCII result leaves a sandbox with
<!--n heap/string-10mib-memory mib-->15.4 MiB<!--/n--> of wasm memory, and a two-byte one,
twice the bytes, <!--n heap/string-10mib-two-byte-memory mib-->30.4 MiB<!--/n-->. Without
`Buffer`, only an ASCII string is copied in this way, from its UTF-8; the others go through the wire.

> **Trade-off.** A binary format over JSON. In wasm the VM decodes it
> <!--n wire/decode-vs-json-objects .1-->2.2<!--/n--> times as fast as it parses the same objects as JSON, and <!--n wire/decode-vs-json-string .0-->3<!--/n--> times as fast for one
> large string. On many small objects the JavaScript encoder is slower than V8's native
> `JSON.stringify`, but the decoder more than makes up for it
> ([the benchmarks](benchmarks.md#passing-data-through-the-bridge) compare the whole
> path). The cost: one format with two implementations (TypeScript and Rust) to keep in
> agreement, which cross-language tests check.

## Values out: the reader

Going the other way, the VM does no work. The host reads a value straight out of the
arena with [`js/src/reader.ts`](../../js/src/reader.ts). A value is 64 bits
([values](values.md)), which `vm_handle_bits` or a host call record gives; a reference is
an offset into the arena (`vm_arena_ptr`), and the reader decodes cells in place. A
one-byte string becomes a host string through `String.fromCharCode`, a two-byte one
through `TextDecoder("utf-16le")`, and objects and arrays are walked.

The reader takes the heap's layout from
[`js/src/layout.generated.ts`](../../js/src/layout.generated.ts), generated from the same
`cells!` table the collector and the image verifier use, so a layout change is a
regeneration, not a reader rewrite. What a few classes keep in their object slots (a
typed array's fields, an Error's stack, a Date's time, a Map's or Set's entries) the table
does not describe; the reader knows those by name. It checks the layout hash in the roots
cell and refuses an arena from another build.

The host gets a tree, as from JSON ([values in and out](js-api.md#values-in-and-out) has
the mapping): plain objects with their own enumerable string-keyed data properties,
arrays with their holes, typed arrays as copies, BigInts as `bigint`, errors, dates, maps
and sets as the host's own, and `Opaque` markers for functions, symbols and other
objects. A cycle is a `TypeError` naming its path.

> **Trade-off.** Reading the arena directly over serializing in the VM. Reading a value
> takes less time than the VM alone needs to turn it into JSON: <!--n wire/read-vs-json-objects .1-->1.5<!--/n--> times less for many
> small objects, <!--n wire/read-vs-json-text .0-->9<!--/n--> times less for text with non-ASCII characters. The cost: the
> reader depends on the heap layout (made safe by generating it), the VM must not run
> during a read (a collection moves cells), and sharing is not preserved, so an object
> referenced in many places is read once per reference (a value budget turns a blow-up
> into an error).

## The module builds

[`scripts/build-wasm.sh`](../../scripts/build-wasm.sh) builds the module in two variants
from one source, by cargo features:

| build | features | for |
| --- | --- | --- |
| shipped | `unsafe-heap` (no heap bounds checks), `cold-unicode` (the Unicode tables in custom sections) | every host: <!--n wasm/bytes mb-->1.2 MB<!--/n-->, <!--n wasm/gzip kb-->499 KB<!--/n--> with gzip |
| docs (`--docs`) | `docs` | this site's live examples: `djs_disasm` for bytecode listings, `djs_snapshot_describe`, `djs_snapshot_inspect` and `vm_call_site` for paused examples; heap checks on, tables in memory |

Both have snapshots. What only people read about a snapshot is in the docs module alone;
`djs describe` reads a snapshot file on the command line.

> **Trade-off.** One shipped module, with snapshots, for every host. Hosts that never
> persist a run do not need the writer and the loader, but every host gets the same file,
> a host that persists runs snapshots the VM it runs in, and no two modules of one build
> have to be kept in step. The cost is a somewhat larger download and compile, and the
> larger stack, for hosts that never snapshot.

## Where to look

- [`crates/djs-wasm/src/lib.rs`](../../crates/djs-wasm/src/lib.rs): every operation, with
  its contract in its doc comment, and their numbers (`ops!`);
  [`crates/djs-wasm/Cargo.toml`](../../crates/djs-wasm/Cargo.toml): the features;
  [`crates/djs-wasm/build.rs`](../../crates/djs-wasm/build.rs): the stack size and the
  table sections; [`scripts/build-wasm.sh`](../../scripts/build-wasm.sh): the builds.
- [`crates/djs-core/src/wire/`](../../crates/djs-core/src/wire/): the wire decoder;
  [`js/src/wire.ts`](../../js/src/wire.ts): the encoder.
- [`js/src/reader.ts`](../../js/src/reader.ts) and
  [`js/src/layout.generated.ts`](../../js/src/layout.generated.ts): the reader and its
  layout.
- [`js/src/abi.ts`](../../js/src/abi.ts): the operation table;
  [`js/src/base.ts`](../../js/src/base.ts): handing the base to an instance;
  [`js/src/trap.ts`](../../js/src/trap.ts): the elastic stack, the tables and what a trap
  says.
- [`js/src/sandbox.ts`](../../js/src/sandbox.ts): the `Sandbox`, the client of all of
  the above.

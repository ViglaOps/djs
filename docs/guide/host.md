# Wasm boundary

djs never runs on its own. A host (an agent's codemode, a test runner, a browser page)
loads the djs-wasm module, gives it a script and the tools the script may call, and reads
the result. This chapter is about the boundary between the two at the level of the
module's operations: how a VM is made and driven, how host calls are reported and answered,
how values cross in each direction, how the base image gets into the module, and which
builds of the module exist. Most hosts never see this level: the `Sandbox` of [the
JavaScript interface](js-api.md) wraps it, and persists runs as
[snapshots](snapshots.md).

> **In short.** djs-wasm is a WebAssembly module with no imports and an ABI of integer
> operations behind one exported function. Data crosses through a staging buffer (in) and
> an out buffer, and values the host keeps are handles. The host drives a run by calling `vm_run` with a fuel slice and
> acting on the status it returns; host calls are records the host reads and answers by
> id. Values go in through a compact binary *wire format* that the VM decodes in one
> pass, and come out through the *reader*, which reads the VM's arena in place. A
> waiting run leaves the VM as a snapshot, bytes the host keeps, and comes back into a
> fresh VM of the same host.

## A module that needs nothing

`djs_wasm.wasm` ([`crates/djs-wasm`](../../crates/djs-wasm/)) is a thin export layer over
the Rust `Vm`. It has no imports at all: `WebAssembly.instantiate(module, {})` works in
node, in a browser or in any other wasm runtime. Everything a VM would normally ask its
environment for comes in as data instead. The clock is set before each slice
(`vm_set_now`), the random seed and the time zone are set explicitly, and there are no
files or network.

A panic in the engine (a bug, never something a script can cause: every limit is a
thrown error) traps, and the host discards the instance. The shipped modules leave heap
bounds checks to wasm, so a bug there may also corrupt that VM rather than trap; it never
reaches beyond the instance. A
debug build records the panic's message first, for the host to read (`djs_panic_ptr`,
`djs_panic_len`). The shipped module carries no panic messages, panic locations or
formatting code, to stay small: its standard library is built so that a panic is a bare
`unreachable` trap, and the `Sandbox` reports such a trap as an engine panic. A debug or
native build of the engine reproduces the real message. Every sandbox gets its own instance, so one trap cannot affect another.

The modules link a 128 KiB shadow stack at the bottom of memory: the parser's full
nesting limits need about that much ([limits](limits.md#nesting-in-source)), and loading a
snapshot compiles the run's scripts again inside one operation, which cannot stop halfway
for a larger stack. The stack can also grow for one call. A host that turns the elastic stack on (`djs_elastic_stack(1)`) gets a compile that
would nest deeper back before it has any effect: `vm_compile` returns `-1` (`u32::MAX`),
`vm_run` the status NEED_STACK. The host then takes a block with `djs_stack(len)`, which
returns its end, sets the exported `__stack_pointer` there, makes the same call again
(`vm_run` with fuel 0, which goes on with the fuel the stopped run had left), sets the
pointer back and frees the block with `djs_stack(0)`. The compile that stopped has the
full limits then; whether a compile stopped or not, the heap and the fuel come out the
same. Without the switch, such a compile runs again at once on the small stack, where
deep nesting traps. The `Sandbox` does all of this in one wrapper around
the module's operations ([`js/src/trap.ts`](../../js/src/trap.ts)).

One trap is not a bug. Should some path still exhaust the module's own stack, the stack
pointer wraps below 0 and the instance traps with "memory access out of bounds". The
module exports its stack pointer so that a host can tell: the `Sandbox` then reports
"stack overflow: the engine's wasm stack is exhausted" instead of a bare out-of-bounds
access, and never calls into that instance again. On the larger block an overflow does
not wrap; the nesting limits, which leave about a tenth of it to spare, are what keeps
it there.

> **Trade-off.** A stack large enough for every compile, over a small one that a host
> moves for deep compiles. A 64 KiB stack would save that much per instance, but loading
> a snapshot compiles inside the loader, which would then need the same protocol.

Rarely used tables come the same way. The Unicode property tables of `\p{…}` in regular
expressions (25 KB) and the normalization tables (23 KB) are not in the shipped module's
memory but in two custom sections, `djs_props` and `djs_norm`: as static data they would
cost every instance a page, for code that few scripts reach. With the elastic stack on,
what needs a family stops before it has any effect: a compile whose source may hold a
property escape (`\p{` or `\P{`), `new RegExp` of a pattern with one, `normalize` of a
string past Latin-1 (for NFC: from U+0300 on) and `localeCompare` of one with a combining
mark. `vm_compile` then returns `-2` (`u32::MAX - 1`), `vm_run` the status NEED_TABLES;
`vm_tables_need(vm)` names the families as bits (1 the property tables, 2 the
normalization tables). For each, the host writes the section's bytes at
`djs_tables_ptr(family, len)` and calls `djs_tables_set()`, which checks their length and
hash; then it makes the same call again, `vm_run` with fuel 0 as for the stack. The
instance keeps the tables for its later VMs, and the results, heaps and fuel are those of
a build with the tables in memory. A host that does not turn the elastic stack on gets a
`SyntaxError` for a property escape, and `normalize` and `localeCompare` behave as in a
build without the tables (a `TypeError` for a string that would need them; code point
order). The same wrapper in [`js/src/trap.ts`](../../js/src/trap.ts) hands the sections
over for the `Sandbox`.

> **Trade-off.** An import-free ABI of integer functions over a richer binding such as
> the component model or wasm-bindgen. The module runs anywhere with nothing to wire up,
> and the boundary is small enough to check in a table. The cost: the host does the
> bookkeeping (handles, buffers, re-deriving its views of memory after every call, since
> any call can grow memory), which is why the `Sandbox` class exists.

## Buffers, handles and numbers

The module exports its memory, its stack pointer and one function,
`djs(op, a, b, c, d, e, f, t)`, which runs operation number `op` with the integer
arguments `a` to `f` and the float `t`, ignoring the ones the operation does not take, and
returns an `i32`. The operations are what other modules would export one by one; this
chapter calls them by name (`vm_run`), and
[`js/src/abi.ts`](../../js/src/abi.ts) turns an instance into functions by those names
(`djsExports`). One export instead of one per operation, because a JavaScript engine makes
a function object for every exported function of every instance: with one export per
operation, about 70 of them, that was a quarter of the time `new WebAssembly.Instance`
takes, paid by every sandbox. Operation 0 is `djs_abi_version` in every version, and
`djs_has(op)` tells whether a build has an operation (the docs build has more).
All arguments are integers except the `f64` clock of `vm_set_now` and
`vm_resolve_host_call_at`. Data crosses through two buffers in linear memory:

- the **staging** buffer, host to module: `djs_staging(len)` makes it at least `len`
  bytes and returns its address; the host writes source text, names, wire data or
  argument handles there and then calls the operation that consumes them. Operations that take
  several pieces take their lengths and read them one after another (`vm_compile_file`:
  the file name, the parameter names, the source);
- the **out** buffer, module to host: operations that return data (an error message,
  display text, value bits, a host call record, a snapshot) fill it, and the host reads it at
  `djs_out_ptr()` and `djs_out_len()`.

Both stay valid until the next call into the module. Any call can grow memory, which
detaches the host's `ArrayBuffer`, so the host re-derives its views after every call.

VMs are numbered from 1, so one instance can hold several. A value that must outlive a
call is a **handle**: a slot in a table of GC roots in the VM's heap, numbered from 1.
As an argument, handle 0 means `undefined`; as a result, 0 means failure, with the reason
as UTF-8 text in the out buffer. The host frees handles with `vm_handle_free`. Using a
freed VM or handle traps. `djs_abi_version()` names the ABI, which changes with any
incompatible change to the operations, and the `Sandbox` checks it.

## The operations

The shipped module has <!--n wasm/ops-->57<!--/n--> operations. By area:

| area | operations |
| --- | --- |
| buffers and build | `djs_staging`, `djs_out_ptr`, `djs_out_len`, `djs_abi_version`, `djs_has`, `djs_build_hash`, `djs_panic_ptr`, `djs_panic_len`, `djs_debug_panic`; the stack: `djs_elastic_stack`, `djs_stack`; the Unicode tables: `djs_tables_ptr`, `djs_tables_set`, `vm_tables_need` ([above](#a-module-that-needs-nothing)) |
| the base image | `djs_base_coded_ptr`, `djs_base_inject_ptr`, `djs_base_inject`, `djs_base_ptr`, `djs_base_len` ([below](#the-base-in-the-module)) |
| VMs | `vm_new` (a heap cap, flag 1: frozen builtins), `vm_free`; the arena: `vm_arena_ptr`, `vm_arena_len`, `vm_collect` |
| code | `vm_compile_file` (a Script, or a codemode body with parameter names, under the file name stack traces show; option bits for TypeScript and `debugger;` pauses) |
| values in | `vm_decode_wire`, `vm_string_reserve`, `vm_global`, `vm_new_object`, `vm_define`, `vm_new_error` |
| values out | `vm_handle_bits` (a value's 64 bits, for the reader), `vm_display`, `vm_promise_state`, `vm_handle_free` |
| running | `vm_call`, `vm_run`, `vm_fuel_used`, `vm_abort`, `vm_result`, `vm_outcome`, `vm_take_unhandled_rejections` |
| host functions and calls | `vm_new_host_function`, `vm_new_async_host_function`, `vm_host_call`, `vm_host_call_info`, `vm_new_host_calls`, `vm_resolve_host_call`, `vm_resolve_host_call_at` |
| the environment | `vm_set_now`, `vm_set_time_zone_offset`, `vm_set_random_seed`, `vm_set_weak_refs`, `vm_canonical_hash` ([determinism](determinism.md)) |
| snapshots | `vm_snapshot`, `vm_load_snapshot`, `djs_snapshot_needs` ([below](#snapshots)) |
| docs module only | `djs_disasm`, `djs_snapshot_describe`, `djs_snapshot_inspect`, `vm_call_site` ([the module builds](#the-module-builds)) |

`vm_call_site` says where the run waits on open call `id`: `line:col:file` in the out
buffer, the position of the `await` of the innermost activation waiting on it, directly
or through `Promise.all` and the like; 0 when nothing waits on it at a known position.
The `Sandbox` offers it as `callSite(id)`, and the live examples of this site use it to
say where a run paused.

### Snapshots

A snapshot names what belongs to the host instead of writing it, so the operations take
the host's names along with the bytes. All their tables are little-endian words and
length-prefixed UTF-8 strings in the staging buffer:

| operation | does |
| --- | --- |
| `vm_snapshot(vm, len)` | writes the host's run in the idle VM as a snapshot, with the scripts' texts, into the out buffer (its length), or the reasons it refuses (-1). Staging holds the host functions by id and identity, the host values by handle and name, and the host's data, a string |
| `vm_load_snapshot(vm, len)` | loads a snapshot into `vm`, a fresh VM the host set up as it set up the one that wrote it: staging holds the snapshot, the host functions (id, handle, identity) and the host values (handle, name). The out buffer then holds the open calls' ids and the host's data; on a refusal, the reasons, and the VM is to be freed |
| `djs_snapshot_needs(len)` | what loading a snapshot needs: the host values and functions it names, so the host can make what it makes lazily before the load |
| `djs_snapshot_describe(len)` | a snapshot described for people, as text (docs module only) |
| `djs_snapshot_inspect(len)` | a snapshot inspected for tools, as JSON (docs module only) |

A snapshot names builtins by their paths in the base. The instance works them out from
the base at its first snapshot operation, and since its first VM took the base as its
arena, the host hands the base over again before that operation, as for a second VM.

## Driving a run

A run is a loop on the host side. The host compiles the script as a codemode function
body (`vm_compile_file`; leading import declarations compile to nothing, and the host passes
the values they import as parameters named by them), starts the call (`vm_call`, the
argument handles in staging) and
then calls `vm_run` with a fuel slice. `vm_run` returns a status, the host acts on it and
runs again:

![How a host drives a run](img/run-loop.svg)

| status | the host then |
| --- | --- |
| 0 DONE, 1 THREW | takes the value with `vm_result` and reads it |
| 2 OUT_OF_FUEL | checks its deadline, runs again or gives up (`vm_abort`) |
| 3 HOST_CALL | serves the sync call the VM is parked on, resolves it, runs again |
| 4 IDLE | waits for one of the open async calls, resolves it, runs again |
| 5 HOST_OUT_OF_MEMORY | the host could not back the heap below its cap: the call is abandoned, the VM stays usable |
| 6 NEED_STACK | with the elastic stack on: moves the stack to a larger block and runs again with fuel 0 ([above](#a-module-that-needs-nothing)) |
| 7 NEED_TABLES | with the elastic stack on: hands over the Unicode tables `vm_tables_need` names and runs again with fuel 0 ([above](#a-module-that-needs-nothing)) |

The fuel slice is how the host keeps control ([fuel](limits.md#fuel)). A slice of a
million fuel is a few milliseconds of work; a long leaf operation can overshoot its slice,
and the overshoot is charged to the next one. Between slices the host can check a
deadline, cancel the run with `vm_abort`, or simply leave the run where it stopped ([suspend
anywhere](goals.md#suspend-anywhere)). `vm_fuel_used` tells how much the last `vm_run`
used, so a host that stops at host calls can count fuel across them. `vm_run` also runs
the promise job queue to empty, so DONE means the script and everything it started have
finished.

## Host calls

A host function is made with a numeric id of the host's choosing and a name
(`vm_new_host_function`, `vm_new_async_host_function`) and bound wherever the host likes
with `vm_define`: as a global, as a member of a namespace object such as `tools`, or
passed as a parameter of the body. `vm_define` makes a property as builtins have them,
not enumerable; with bit 0 of its `flags` argument set, an enumerable one, as data a host
attaches to an object of the script's, such as the `code` of an error it throws into the
script. There are two kinds:

- A **sync host function** parks the VM: `vm_run` returns HOST_CALL, and
  `vm_host_call` writes the call's record to the out buffer: `[call id, function id,
  this, args...]`, each value as its 64 bits, for the reader. The raw bits stay valid
  until the next `vm_run` or collection, since a collection moves cells, so the host
  reads the arguments right away. It calls its function, sends the result in through the
  wire format and answers with `vm_resolve_host_call(call id, ok, value)`: `ok` 1
  returns the value from the call, `ok` 0 throws it at the call, where the script can
  catch it.
- An **async host function** returns a promise in the VM at once, and the script goes
  on. After every `vm_run`, `vm_new_host_calls` lists the ids of the calls made since the
  last check, and `vm_host_call_info(id)` gives each one's record. Several can be open
  together, as in `Promise.all(files.map(readFile))`. When nothing but open calls is
  left, `vm_run` returns IDLE. The host answers each with the same
  `vm_resolve_host_call`: `ok` 1 fulfills its promise, `ok` 0 rejects it.

The open calls are a table in the heap, so a VM that waits for ten tools is as complete
an image as any other ([suspension](suspension.md#host-calls)).

A host function can also end the run instead of returning, as an agent's `exit()` does:
the host leaves the call unresolved and calls `vm_abort`, which drops the VM's call
stack, its job queue, the results not yet applied and the open calls, so no more of the
script runs, not even its `finally` blocks, and the VM is ready for the next run.

Results of async calls can come back at any time: after a fuel slice, while the VM is
parked on another call, several at once. If the VM applied each result as soon as the
host delivered it, the order in which promise callbacks run would depend on the fuel
slice and on network timing. So results are **macrotasks**: they wait in an inbox in the
heap, and `vm_run` takes the oldest one only when the job queue is empty, then drains the
queue again before the next. What a script does depends only on the order of the results,
as with I/O callbacks in an event loop. `vm_resolve_host_call_at` also gives the time
`Date` reads from when the result is applied: a virtual clock that moves only with
results, which is what [deterministic runs](determinism.md) build on.

> **Trade-off.** Results as macrotasks over delivering them immediately. Ordering by
> delivery, not by arrival time, makes runs reproducible and lets a replay deliver the
> results one at a time at any fuel slice. The cost: a result that arrives while the
> script is busy waits until its current job queue drains, which is the same latency an
> event loop has, and the host must not assume that a resolved call has run its
> callbacks by the time `vm_resolve_host_call` returns.

> **Trade-off.** Sync host functions park the whole VM. That keeps them simple to
> implement and to suspend (a parked call is just an entry in the heap), but only one can
> be outstanding at a time. Scripts that call tools concurrently need async host
> functions.

## The base in the module

A VM created with `vm_new` is a copy of the [base image](images.md#the-base-image),
so creating one is a memory copy, not an initialization. The module carries the base
coded with djs's own small compressor (<!--n wasm/base-coded kb-->45 KB<!--/n--> for the full build's <!--n base/bytes kb-->191 KB<!--/n-->), in a
custom section named `djs_base`. A custom section is outside the instance's linear
memory: a copy in memory would cost every instance pages for bytes it reads once.

So the host hands the section to a fresh instance: `djs_base_coded_ptr(len)` returns room
for it, the host writes the bytes, and the instance decodes them when it needs the base,
which takes a few milliseconds. Every sandbox is its own instance, so a host decodes only
once per compiled module: it keeps the first instance's decoded copy (`djs_base_ptr`,
`djs_base_len`) and writes it into each new instance instead (`djs_base_inject_ptr`, then
`djs_base_inject`, which checks the bytes' length and a sample of them before taking them).
That check is of identity, against bytes from another module, not of integrity: the host
can write anywhere in the instance's memory anyway, and hashing every byte cost a new
sandbox more than the rest of its setup.
[`js/src/base.ts`](../../js/src/base.ts) does this for the `Sandbox`.

The decoded or written bytes then become the first VM's arena as they are, grown in
place: the instance keeps no copy of its own, and drops the coded section too, which
would otherwise sit in the allocator's first pages and push later blocks behind the
arena, where they keep it from growing in place. Only an instance that makes a second VM
needs the base again: the host hands over the section once more, and the instance decodes
it and keeps that copy for any further VMs. A fresh sandbox is
<!--n heap/sandbox-memory kib-->384 KiB<!--/n--> of wasm memory: the stack, the static data, the allocator's first pages and the
base.

## Values in: the wire format

Tool results are the data a codemode script receives: long strings, arrays of similar
objects, base64 images. Converting them into VM values is on the hot path ([cheap data
passing](goals.md#cheap-data-passing)). The usual way, `JSON.stringify` on the host and
`JSON.parse` in the VM, parses text that the host has just produced, and has to escape
and copy every string twice.

djs uses its own binary format instead. [`js/src/wire.ts`](../../js/src/wire.ts) encodes
a host value in one pass: tagged numbers (`int8`, `int32`, `float64`), strings as UTF-8
written with `TextEncoder.encodeInto`, arrays with their holes, objects whose repeated
keys are interned in a key table, and `Uint8Array`s as raw bytes. The VM's decoder
(`vm_decode_wire`) allocates every cell at its final size in one pass and transcodes
UTF-8 to the VM's one-byte or two-byte strings natively. The format is validated as it
is decoded: malformed input is an error, never a corrupt heap. A Rust host writes the same
format with its own encoder (the [Rust interface](rust-api.md) uses it), whose strings
may leave out the UTF-16 length: Rust strings are UTF-8, and the decoder counts the
units from the lead bytes instead of the encoder counting them in a pass of its own.

A large string on its own skips the staging buffer when it is ASCII, which is the common
case for a tool result passed as JSON text. The encoder's output already shows it: the
UTF-8 is exactly as long as the string. The host then asks the VM for an empty one-byte
string of that length (`vm_string_reserve`), finds its characters in the arena (16 bytes
past the string's offset, which `vm_handle_bits` gives), and copies the encoded bytes
straight there. That saves the staging copy and the transcode, and the staging buffer,
which would otherwise keep the size of the largest result for the life of the instance,
does not grow: a 10 MiB result leaves a sandbox with <!--n heap/string-10mib-memory mib-->15.2 MiB<!--/n--> of wasm memory, against
<!--n heap/string-10mib-staged-memory mib-->30.5 MiB<!--/n--> for one with a non-ASCII character.
Any other string goes through the wire, so text with a single non-ASCII character pays
nothing for the attempt.

> **Trade-off.** A binary format over JSON. Measured in wasm, the VM decodes it
> <!--n wire/decode-vs-json-objects .1-->2.2<!--/n--> times as fast as it parses the same objects as JSON, and <!--n wire/decode-vs-json-string .0-->3<!--/n--> times as fast for one
> large string, which becomes a memory copy instead of an escaping serializer and a
> parser. The one place it loses is the encoder on many small objects, where V8's
> native `JSON.stringify` is faster than the JavaScript encoder; the decoder more than
> makes up for it. [The benchmarks](benchmarks.md#passing-data-through-the-bridge)
> compare the whole path, encoder and decoder, with each QuickJS embedding's. The cost: a format and two implementations (TypeScript and Rust) to
> keep in agreement, which cross-language tests check.

## Values out: the reader

Going the other way, the VM does no work at all. The host reads a value straight out of
the arena with [`js/src/reader.ts`](../../js/src/reader.ts): a value is 64 bits (see
[values](values.md)), which `vm_handle_bits` or a host call record gives; a reference is
an offset into the arena (`vm_arena_ptr`), and the reader decodes cells in place. A
one-byte string becomes a host string through `String.fromCharCode` over the bytes, a
two-byte one through `TextDecoder("utf-16le")`, and objects and arrays are walked.

The reader takes the heap's layout from
[`js/src/layout.generated.ts`](../../js/src/layout.generated.ts), which is exported from
the same `cells!` table the collector and the image verifier use, so a change to a cell
layout is a regeneration, not a reader rewrite. What a few classes keep in their object
slots (a typed array's fields, an Error's stack trace, a Date's time, a Map's or Set's
entries) the table does not describe; the reader knows those by name, and the package's
tests read each of them. The reader checks the layout hash in the
roots cell and refuses an arena from another build.

What the host gets is a tree, like JSON ([values in and
out](js-api.md#values-in-and-out) has the mapping): plain objects with the own enumerable
string-keyed data properties, arrays with their holes, typed arrays as copies, BigInts as
`bigint`, errors, dates, maps and sets as the host's own, and `Opaque` markers for
functions, symbols and other objects. A cycle is a
`TypeError` naming its path.

> **Trade-off.** Reading the arena directly over serializing in the VM. Reading a value
> takes less time than the VM alone needs to turn it into JSON, before the host has
> parsed anything: <!--n wire/read-vs-json-objects .1-->1.5<!--/n--> times less for many small objects, <!--n wire/read-vs-json-text .0-->9<!--/n--> times less for text with
> non-ASCII characters, and a 1 MiB string reads at memory-copy speed. Against the
> engines that read values out as JSON text, that is six to nine times as fast ([the
> benchmarks](benchmarks.md#passing-data-through-the-bridge)). The cost: the reader depends on the heap
> layout (made safe by generating it from the engine's own table), the VM must not run
> while a read is in progress (a collection moves cells), and sharing is not preserved,
> so a value with the same object at many places is read once per reference (a value
> budget turns a blow-up into an error).

## The module builds

[`scripts/build-wasm.sh`](../../scripts/build-wasm.sh) builds the module in two
variants from one source, by cargo features:

| build | features | what it is for |
| --- | --- | --- |
| shipped | `unicode`, `cold-unicode` (the Unicode tables in custom sections) | every host, the ones that persist runs and the ones that never do: <!--n wasm/bytes mb-->1.2 MB<!--/n-->, <!--n wasm/gzip kb-->498 KB<!--/n--> with gzip |
| docs module | `docs` | this site's live examples: `djs_disasm`, the bytecode listing an edited example shows; `djs_snapshot_describe`, `djs_snapshot_inspect` and `vm_call_site`, what a paused example says about its snapshot and where it waits |

Every module has snapshots. What only people read about a snapshot, its description and
the position a call waits at, is in the docs module alone: hosts that persist runs need
neither, and the shipped module stays smaller without them. `djs describe` reads a
snapshot file on the command line.

A host that persists runs calls `vm_snapshot` on the idle VM itself, in the module it
runs in; it leaves the VM as it was, so the run goes on there or in whichever sandbox
loads the snapshot.

> **Trade-off.** One module with snapshots. Hosts that never persist a run do not need
> the writer and the loader, but djs ships them in its one module anyway: every host gets
> the same file, a host that persists runs snapshots the VM it runs, with no image copied
> into a second instance, and no two modules of one build have to be kept together. The
> cost is a somewhat larger download and compile, and the larger stack above, for the
> hosts that never snapshot.

## Where to look

- [`crates/djs-wasm/src/lib.rs`](../../crates/djs-wasm/src/lib.rs): every operation, with
  its contract in its doc comment, and their numbers (`ops!`); [`crates/djs-wasm/Cargo.toml`](../../crates/djs-wasm/Cargo.toml):
  the features of the builds; [`scripts/build-wasm.sh`](../../scripts/build-wasm.sh):
  how each is built.
- [`crates/djs-core/src/wire/`](../../crates/djs-core/src/wire/): the wire decoder;
  [`js/src/wire.ts`](../../js/src/wire.ts): the encoder.
- [`js/src/reader.ts`](../../js/src/reader.ts) and
  [`js/src/layout.generated.ts`](../../js/src/layout.generated.ts): the reader and the
  layout it reads by.
- [`js/src/base.ts`](../../js/src/base.ts): handing the base to an instance;
  [`js/src/trap.ts`](../../js/src/trap.ts): what a trap says.
- [`js/src/sandbox.ts`](../../js/src/sandbox.ts): the `Sandbox`, the client of all of
  the above.

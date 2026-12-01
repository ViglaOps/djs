# Rust API

A Rust program embeds djs natively, without wasm, through the
[`crates/djs-embed`](../../crates/djs-embed) crate: a server that runs user-supplied
JavaScript policies on each request, a tool that evaluates configuration scripts, any
host that wants a small sandboxed interpreter in its own process. The API exposes none
of the engine's internals. Its crate documentation
([`crates/djs-embed/src/lib.rs`](../../crates/djs-embed/src/lib.rs)) is the reference;
this page is the overview.

> **In short.** The host compiles its setup once into an image. Each call runs in an
> instance copied from the image, or reset to it, and is stepped in slices while the host
> answers host calls. Fuel, memory and a deadline bound every call, every failure is one
> error type, and an engine bug poisons only its own instance.

## Images

Setup runs once. The builder defines the host functions the scripts may call and any
plain-data globals, then runs the setup sources in order, each to completion:

```rust
let image = Image::builder()
    .host_fn(HostFn::sync(LOG, "log"))
    .host_fn(HostFn::asynchronous(READ_BODY, "readBody"))
    .global("config", Data::object([("allow", Data::from("example.com"))]))
    .source(Source::script("shim.js", SHIM))
    .source(Source::script("policy.js", policy))
    .build()?;
```

A syntax error, a module that cannot be loaded or linked, or a top-level exception fails
the build, so a bad policy is rejected when it is loaded, not on its first request.
Setup code must not call host functions. The builtins are frozen by default
(`frozen_builtins(false)` turns that off), so a script cannot patch `Array.prototype` or
`JSON` to influence the next call. Setup has its own heap cap and fuel budget
(`memory`, `fuel`; 64 MiB and 10⁹ by default).

The image is the VM's heap at the end of setup ([images](images.md)): immutable, shared
by reference counting, and safe to use from any thread. It lives in memory only;
building it again from the sources is how a host gets it back.

An instance starts by copying the image, with no parsing, compiling or setup code, so
making one costs about as much as copying a few hundred kilobytes. `reset` copies the
image into the heap memory the instance already has, which also saves the allocation. A
host chooses per use:

- A fresh or reset instance per call: nothing of one call is visible to the next.
- A long-lived instance: globals persist from call to call, so a script can cache or
  count, and calls skip the reset.

A reset keeps the heap memory as large as calls grew it. A pool that does not want an
instance to hold on to what one large call needed calls `shrink_heap` after the reset;
the instance then holds what a fresh one does and grows again when a call needs it.

## Calls

`start` looks a function up by its global path (`"onRequest"`, or `"hooks.onRequest"`
with `this` the object it was found on) and calls it with typed arguments. `step` then
runs up to one slice of fuel and says why it stopped:

```rust
vm.start("onRequest", &[Value::Wire(&head), Value::Number(stream_id)])?;
let decision = loop {
    match vm.step()? {
        Step::Done => break vm.result()?.to_data()?,
        Step::Yield => tokio::task::yield_now().await,
        Step::HostCall(id) => {
            let call = vm.host_call(id)?;
            let reply = serve_sync(call.fn_id(), call.arg(0).as_str());
            call.reply(reply)?;
        }
        Step::Wait(started) => {
            for id in started { pending.push(start_async(&mut vm, id)?); }
            let (id, body) = next_finished(&mut pending).await;
            match body {
                Ok(bytes) => vm.resolve(id, Ok(Value::Bytes(&bytes)))?,
                Err(e) => vm.resolve(id, Err(Throw::error(e.to_string())))?,
            }
        }
    }
};
```

- `Done`: the call settled. For an `async` function that is when its promise settled.
  The value stays readable until the next call starts. Async host calls nothing awaits
  any more are dropped with the rest of the call.
- `HostCall`: a sync host function was called, and the script waits at the call for the
  answer. Use these for short, bounded work such as parsing or logging. A `Throw` answer
  is thrown at the call with the call site's stack, so the script and the `Exception`
  show the line that failed; an async call's rejection has none.
- `Wait`: the script waits on async host functions. The step lists the calls made since
  the last wait; the host starts their work and answers them in any order, at any time.
  Each answer settles its promise as a separate task, in the order the host delivered
  them.
- `Yield`: a slice of fuel is used up. The host can give its thread to other work and
  step again, so a slow script never holds a worker for long.

For a host that answers everything at once, with no I/O, `call` runs this loop with a
closure and returns the result as data. `abort` abandons a call in progress. The VM
reads no clock of its own: `set_now` sets the time `Date` and `performance.now()` see. A
call's start is the origin of `performance` (`performance.now()` is 0 there), so a host
that wants scripts to time their work sets the clock before `start` and again between
steps.

## Modules

A policy can be an ES module that imports what the host provides and helpers of its
own ([modules](language.md#modules) describes the language side):

```rust
let image = Image::builder()
    .module(
        SyntheticModule::new("@sdk/net")
            .host_fn(HostFn::sync(ALLOW_HOSTS, "allowHosts"))
            .data("secret", Data::from(token)),
    )
    .loader(ModuleMap::from_iter(user_files)) // key -> source, in memory
    .source(Source::module("policy.js", policy))
    .build()?;

let mut vm = image.instantiate(Limits::default())?;
vm.start_export("policy.js", "onRequest", &[Value::Data(&request)])?;
```

A synthetic module has no source: its exports are host functions, answered by id like
any other, and plain data, and modules import it by its exact key. Every other import
goes to the image's loader, a trait with two calls: one resolves a specifier against the
importing module's key, the other returns a key's source as JavaScript, TypeScript or
JSON. A JSON module is imported `with { type: "json" }` and has the parsed text as its
default export. The crate's `ModuleMap` is an in-memory loader whose keys are names such
as `lib/hosts.js`, with `./` and `../` taken relative to the importer's key. The engine
itself reads no files. `Source::typescript_module` makes a setup module TypeScript.

`SyntheticModule::importable_from(["shim.js"])` makes a synthetic module private to the
modules with those keys: a host's own shim, say, so that the code it loads reaches the
host functions only through that shim. Static imports and `import()` are both checked
against the key the import resolves to, so a loader that maps another specifier to the
private key does not get around it. Only module code can be an allowed importer: a
Script named `shim.js` cannot import it. Every other importer gets the same error as for
a module that does not exist.

Setup loads the module and everything it imports, links the graph (a missing export
fails the build) and evaluates it, so an instance starts with the evaluated graph.
`start_export` and `call_export` call an exported function as `start` and `call` call a
global one, and `export` reads an export's current value.

An `import()` in a module or a script goes to the same loader. The instance answers it
inside `step`, between two slices, and settles the promise with the namespace, or
rejects it when the module cannot be found, does not compile or throws. Modules loaded
this way stay in the instance until it is reset. Loading and compiling use no fuel, but
they count against the heap cap.

## Values

Arguments and answers go in as `Value`s: undefined, null, booleans, numbers, strings,
text as UTF-8 bytes (`Utf8`, with invalid sequences replaced by U+FFFD), bytes (a new
`Uint8Array`), arrays and objects of values, plain data (`Data`, an owned tree of the
same) and wire bytes, djs's binary encoding of the same values
([the wire format](host.md#values-in-the-wire-format)). Arrays and objects of values
borrow their parts, so a host passes a request head built from the strings it already
holds, with no allocation per header; the VM builds the objects straight in its heap.
Strings and bytes are copied into the heap once. The VM owns its heap as one block that
moves as it grows ([the arena](arena.md)), so it cannot wrap a host's buffer in place.

Values come out as `ValueRef`s into the heap: a host call's arguments and a call's
result. A string reads as `&str` straight from the heap when it is ASCII and in one
piece, and a `Uint8Array` as a `&[u8]` slice. `to_data` and `to_wire` read plain data
without running any JavaScript: primitives, arrays, `Uint8Array`s and plain objects with
their own enumerable data properties, in order. Everything else is refused with an error
that names where it was found, such as `cannot encode a function at $.headers[2]`: that
covers accessors, proxies, class instances, `Map`, `Date`, symbols, BigInts and cycles.
A result object is what the script built, and a host never parses JSON text.

## Limits

`Limits`, given to `instantiate` and changed with `set_limits`, holds an instance's
budgets: a heap cap (default 64 MiB), fuel per call (default 50 million), fuel per slice
(default 200,000), an optional wall-clock deadline per call and an optional interrupt, a
plain function that reads the host's own flag (a static `AtomicBool` another thread
sets). A script can neither catch nor evade them. Fuel and the deadline are checked
between slices, the interrupt also inside them, about every 64K units of work, and it
ends a call inside a long builtin too. Reaching the
heap cap ends the run on the spot, before any `catch` or `finally` block can run, so a
policy cannot swallow its own exhaustion and carry on with a decision
([limits](limits.md#memory)). `deadline()` gives the host the call's deadline to use
while it awaits async work, so slow I/O cannot outlast the call.

## Failures

Every outcome that is not a settled value is an error, and the call is then over: the
VM is idle, its pending host calls are gone, and the instance takes the next call. A
host can treat all of them alike and fail closed:

| outcome | error |
| --- | --- |
| the function throws, or its promise is rejected | `Exception`, with the message and stack |
| the fuel budget is used up | `OutOfFuel` |
| the deadline passed | `Deadline` |
| the interrupt said stop | `Interrupted` |
| the heap cap is reached | `OutOfMemory` |
| nothing can run, nothing is pending, and the promise is still pending | `NeverSettles` |
| a result that is not plain data | `Data` |
| the host misused the API | `Usage` |
| a bug in djs | `Panicked`, then `Poisoned` |

Building an image can also fail with `Syntax` (a source did not compile) or `Load` (the
loader could not supply a module).

An instance that failed may hold half-updated globals, so a host that reuses instances
resets one after a failure. The crate catches a panic at every entry into the engine. It
poisons that instance (drop it and make a new one) and nothing else: djs keeps no state
outside the VM's own heap. This needs Rust's default unwinding panics; a program built
with `panic = "abort"` ends instead.

## Threads

An `Image` is `Send + Sync` and shared across threads freely. An `Instance` is `Send`:
it serves one call at a time and can move between threads between calls or between
steps of one call, as an async task does when it resumes on another worker. Parallel
calls take one instance each.

## Adding it to a project

djs publishes no crates, so a project depends on the repository: by path while it
develops against a local checkout, and by a pinned revision otherwise:

```toml
[dependencies]
djs-embed = { git = "https://github.com/earendil-works/djs", rev = "<commit>" }
# or, next to a checkout: djs-embed = { path = "../djs/crates/djs-embed" }

[profile.dev.package.djs-core]
opt-level = 1
```

The profile line is for debug builds: unoptimized, the engine runs several times slower.
The crate's API changes with djs, so pin a revision. Its one feature is `unicode`, on by
default: Unicode property escapes in regular expressions and `String.prototype.normalize`,
about 60 KB of native code. At run time the build pulls in four crates of the repository
(the engine, its base image, its math functions and the embedding crate) and no
third-party crate.

The engine is plain Rust with no C code and no target-specific build step, so it
cross-compiles with nothing but a linker for the target, for example `zig cc` for static
linux-musl binaries. The base image, the realm with all builtins that every image starts
from, is made at build time on the build machine. Its format is the same on every target
(little-endian cells, 32-bit offsets, the same math results), so a cross build embeds the
image the target would have made. [`scripts/cross-check.sh`](../../scripts/cross-check.sh)
checks this on aarch64 and x86_64 macOS and linux-musl.

## Costs

[`crates/djs-embed/examples/hooks-bench/main.rs`](../../crates/djs-embed/examples/hooks-bench/main.rs)
measures a network hook: a shim of about 330 lines that gives policies `Request`,
`Response` and `Headers` over three host functions, a request head with eight headers
going in as borrowed values, and the decision coming out as plain data
(`cargo run --release -p djs-embed --example hooks-bench -- 10000`). The median per call
on an Apple M-series machine:

| policy | instance | median | fuel |
| --- | --- | ---: | ---: |
| empty (the shim alone) | long-lived | 3.7 µs | 312 |
| header allowlist and rewrite | long-lived | 35 µs | 5,763 |
| header allowlist and rewrite | reset per call | 42 µs | 5,763 |
| header allowlist and rewrite | fresh per call | 43 µs | 5,763 |
| 64 KiB body read as text, unused | long-lived | 12.5 µs | 1,132 |
| 64 KiB body read as bytes, unused | long-lived | 14.7 µs | 1,501 |
| 64 KiB body read and searched | long-lived | 26 µs | 1,158 |

The same allowlist as a native Rust closure takes 1 µs. Compiling the shim and a policy
into an image takes about 6 ms, and the image is 237 KiB. Most of every call is running
the script, at roughly 4 to 5 ns per unit of fuel, so a policy written with plain loops
costs less than one built on iterators and sorting. A fresh or reset instance adds one
copy of the image, about 3 µs here. Values in and out take well under a microsecond for
a request head and its decision. A long-lived instance that takes large bodies collects
garbage every few calls, and each collection reads all of the image's memory.

## Where to look

- [`crates/djs-embed/src/lib.rs`](../../crates/djs-embed/src/lib.rs): the reference,
  with an example that
  [`crates/djs-embed/tests/it/example.rs`](../../crates/djs-embed/tests/it/example.rs)
  runs.
- [`crates/djs-embed/src/instance.rs`](../../crates/djs-embed/src/instance.rs): the call
  protocol and the failure handling.
- [`crates/djs-embed/tests/it/failures.rs`](../../crates/djs-embed/tests/it/failures.rs):
  each failure mode.
- [`crates/djs-embed/examples/hooks-bench/shim.js`](../../crates/djs-embed/examples/hooks-bench/shim.js):
  the benchmark's shim, a host environment written in JavaScript over a few host
  functions.
- [`crates/djs-embed/examples/cross_check.rs`](../../crates/djs-embed/examples/cross_check.rs):
  the program the cross-build check runs on each target.
- [`crates/djs-core/src/wire/encode.rs`](../../crates/djs-core/src/wire/encode.rs): the
  reading of plain data out of the heap.

# Benchmarks

djs next to the engines a host would otherwise embed, on workloads modeled on agent
codemode sessions: download size, starting a VM, run time, memory, passing data in and
out, and what each engine does with a script that never ends or exhausts memory.

> **In short.** Of eight engines, djs starts a VM fastest and has the lowest run time
> over the workloads, most of all where scripts move JSON and strings, and it passes
> structured data through the host bridge several times faster than the QuickJS builds.
> It is behind on the smallest bodies, on bytes coming in and on many tiny tool calls,
> and its compressed module is the largest of the JavaScript engines in wasm.

## What is measured

An agent's codemode body is short and makes a few tool calls, so what a host pays is
mostly starting a VM, passing tool results in and out, compiling the body and building
strings. The harness measures that as an embedder sees it:

- Every engine but Psychoscript is a wasm module run by node, compiled once per process.
  Psychoscript is written in JavaScript and runs on node's own engine.
- Every run gets a fresh VM. *New VM* is the time to get one ready; *run* is the time
  from handing it the script to having the result string. Times are medians of 25 runs
  after 3 warm-up runs.
- Tool answers are recorded once and handed to every engine as one JSON string, through
  the same bridge code inside each engine, so the run times compare the engines and not
  their host interfaces. [Passing data through the
  bridge](#passing-data-through-the-bridge) compares the interfaces.
- Every engine's result must equal the string node computes for the same script.
- Memory is the instance's linear memory after the run. Wasm memory never shrinks, so
  that is the run's high-water mark. For Psychoscript, whose values live in the host's
  heap, it is the V8 heap's peak during the run above where it started.

Each table says at which commit, on which date and at what machine load it was taken.

## The engines

| engine | what it is | how it is built here |
| --- | --- | --- |
| djs | this engine, the shipped module | [`scripts/build-wasm.sh`](../../scripts/build-wasm.sh) |
| quickjs-wasi | QuickJS-NG for WASI, which can save and restore its memory, version 3.6.2 | the npm package's `quickjs.wasm` |
| QuickJS | Bellard's QuickJS 2026-06-04, the latest release | wasi-sdk 34, `-O2`, a minimal embedding |
| QuickJS-NG | QuickJS-NG 0.18.0, the latest release | the same: wasi-sdk 34, `-O2`, the same embedding |
| quickjs-emscripten | the popular emscripten build, version 0.32.0, of Bellard's QuickJS 2025-09-13 | the npm variant `@jitl/quickjs-wasmfile-release-sync` |
| quickjs-emscripten (NG) | the same package with QuickJS-NG 0.12.1 | the npm variant `@jitl/quickjs-ng-wasmfile-release-sync` |
| monty | pydantic's Python subset for code written by models, version 1.3.0 | the npm package's wasm component |
| Psychoscript | anomaly's "confined, resumable JavaScript interpreter", version 0.4.0: a strict-mode subset of JavaScript compiled to bytecode and run by a VM written in JavaScript | the npm package as published, no wasm, run by node's engine |

The two QuickJS releases share one small C embedding,
[`js/bench/engines/driver.c`](../../js/bench/engines/driver.c). monty runs the workloads
translated to Python by hand. Psychoscript runs the bodies as given, with a fresh
`Runtime` per run. Its isolation is of another kind: a program reaches only the host
functions it is given, but it runs on the host's thread and in the host's heap, where the
wasm engines keep everything inside their instance's memory. Engines other than djs get
the TypeScript workload with its types stripped by the host.

## The workloads

The workloads ([`tests/bench/codemode/`](../../tests/bench/codemode/)) come from about
three thousand codemode bodies of agent sessions, grouped into clusters by what they do.
Each cluster got one synthetic body of its typical size and mix of operations, with
invented tool data.

| workload | share of bodies | what it does |
| --- | ---: | --- |
| `sequential` | 30% | a read, an edit batch with large literal arguments, two commands |
| `fanout` | 22% | twelve reads and three checks with `Promise.all`, joined and cut to an output budget |
| `media` | 13% | render a view, read the image, hand a 200 KB data URL to the host |
| `inspect` | 9% | no tools: group and search the tool catalog |
| `loop` | 8% | eight searches one after another, each result formatted with a regular expression |
| `text` | 8% | parse grep-like output, group by file, scan files for markers and definitions |
| `json` | 7% | group 600 query rows, rewrite a package manifest |
| `ts` | 2% | the `json` shape in TypeScript (djs runs it as is; the other engines get it with the types stripped by the host) |
| `heavy` | the largest 1% | 97 calls: 96 file reads in batches with per-file regular expression work |

## Download size

<!-- gen:status engines-size -->
![Module size per engine, raw and with gzip, in KB on a logarithmic scale](gen/chart-engines-size.svg)

| engine | wasm | gzip | brotli | JS glue, gzip | npm tarball | unpacked |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| djs | 995 KB | 431 KB | 364 KB | none | 575 KB | 1,458 KB |
| quickjs-wasi | 637 KB | 287 KB | 247 KB | 28 KB | 569 KB | 1,524 KB |
| QuickJS | 966 KB | 332 KB | 262 KB | none | - | - |
| QuickJS-NG | 1,087 KB | 371 KB | 295 KB | none | - | - |
| quickjs-emscripten | 503 KB | 231 KB | 199 KB | 8 KB | 438 KB | 1,524 KB |
| quickjs-emscripten (NG) | 529 KB | 247 KB | 212 KB | 8 KB | 454 KB | 1,550 KB |
| monty | 24,593 KB | 7,628 KB | 4,804 KB | 55 KB | 8,179 KB | 26,870 KB |
| Psychoscript | none | | | 303 KB | 401 KB | 1,734 KB |

Module bytes as shipped; gzip -9, brotli quality 11. Psychoscript has no wasm: its
column of JS is what its import loads, its package's modules and acorn's as published
(1,199 KB raw, 254 KB with brotli). npm tarball: what `npm install` downloads, the
packages with their dependencies (monty's without the native build npm also fetches for
the platform), and their size unpacked; djs's is the package this repository builds;
measured at ad446f4a79, 2026-11-28; c81310b606, 2026-11-21; c9c7cd537f, 2026-11-28;
d0bc2eef16, 2026-11-21, load 3.1 (Psychoscript: 2.9).
<!-- /gen -->

Compressed, djs's module is the largest of the JavaScript engines. It carries the
TypeScript front end and the base image of an initialized realm (every builtin object,
coded to <!--n wasm/base-coded kb-->45 KB<!--/n-->), which spares each new VM from
building them. monty's module is a Python interpreter with a standard library subset and
a type checker. Installed from npm, djs's package is
<!--n engines/djs/tarball-bytes kb-->575 KB<!--/n-->, about quickjs-wasi's size;
Psychoscript's is the smallest at <!--n engines/psychoscript/tarball-bytes kb-->401 KB<!--/n-->,
as plain JavaScript compresses well.

## Starting a VM

A host that gives every call a fresh VM pays this on every call.

<!-- gen:status engines-startup -->
![Compiling the module, starting a VM and an idle VM's memory, per engine](gen/chart-engines-startup.svg)

| engine | compile, ms | new VM, ms | idle VM memory, MiB |
| --- | ---: | ---: | ---: |
| djs | 1.14 | 0.07 | 0.4 |
| quickjs-wasi | 5.27 | 0.24 | 1.3 |
| QuickJS | 5.16 | 0.20 | 0.3 |
| QuickJS-NG | 1.99 | 0.26 | 0.4 |
| quickjs-emscripten | 1.15 | 0.24 | 16.0 |
| quickjs-emscripten (NG) | 6.82 | 0.28 | 16.0 |
| monty | 31.7 | 0.56 | 3.9 |
| Psychoscript | 17.5 | 0.00 | 0.0, V8 heap |

Compile: the module, once per process (Psychoscript: importing its JavaScript). New VM:
a new instance and VM, ready to evaluate (median; Psychoscript: a `Runtime`, which
builds the realm in each run). Memory: linear memory (Psychoscript: the V8 heap a
`Runtime` keeps alive, which holds only its options); measured at c9c7cd537f,
2026-11-28; d0bc2eef16, 2026-11-21, load 3.1 (Psychoscript: 2.9).
<!-- /gen -->

A new djs VM is ready in <!--n engines/djs/startup-ms .2-->0.07<!--/n--> ms, against
<!--n engines/quickjs/startup-ms .2-->0.20<!--/n--> ms for QuickJS and
<!--n engines/quickjs-ng/startup-ms .2-->0.26<!--/n--> ms for QuickJS-NG: creating a VM
copies the base image instead of running the code that builds every builtin (see
[Images](images.md)). The emscripten builds start at 16 MiB, emscripten's initial heap.
Psychoscript's *new VM* only creates an object that holds the options; it builds the
realm when a run starts, so that cost is part of its run times below.

## Run time

The time from handing a fresh VM the script and its tool answers to having the result:
compiling the body, the tool calls through the bridge, and the script's work.

<!-- gen:status engines-run -->
![Run time per workload and engine, in ms on a logarithmic scale](gen/chart-engines-run.svg)

| workload | djs | quickjs-wasi | QuickJS | QuickJS-NG | quickjs-emscripten | quickjs-emscripten (NG) | monty | Psychoscript |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| sequential | 0.38 | 0.37 | 0.37 | 0.38 | 0.41 | 0.37 | 0.61 | 0.57 |
| fanout | 0.84 | 1.57 | 1.22 | 1.13 | 1.78 | 1.65 | 1.43 | 1.03 |
| media | 0.20 | 0.47 | 0.91 | 0.43 | 1.49 | 0.98 | 0.81 | 0.45 |
| inspect | 0.24 | 0.23 | 0.20 | 0.19 | 0.29 | 0.31 | 0.65 | 0.46 |
| loop | 0.70 | 2.60 | 0.83 | 2.10 | 1.11 | 4.38 | 1.66 | 0.73 |
| text | 1.24 | 1.65 | 1.49 | 1.44 | 1.90 | 2.39 | 2.90 | 1.64 |
| json | 1.39 | 2.12 | 1.79 | 1.88 | 2.65 | 2.74 | 3.54 | 2.33 |
| ts | 1.75 | 2.31 | 1.97 | 2.10 | 2.94 | 2.99 | 2.74 | 3.20 |
| heavy | 8.87 | 15.6 | 15.0 | 16.3 | 19.0 | 29.4 | 11.9 | 20.3 |
| relative to djs | 1.00× | 1.60× | 1.38× | 1.42× | 1.90× | 2.27× | 2.12× | 1.61× |

Milliseconds per run (median), in a warm process; the last row is the geometric mean of
each engine's time over djs's; measured at c9c7cd537f, 2026-11-28; d0bc2eef16,
2026-11-21, load 3.1 (Psychoscript: 2.9).
<!-- /gen -->

djs leads most where a body moves data: `fanout`, `json` and `media` pass large tool
results through `JSON.parse` and strings, and `heavy` spends its time splitting, matching
and scanning file texts. On `loop`, a regular expression replace in a loop, Bellard's
QuickJS is close and QuickJS-NG and quickjs-wasi are far behind. djs is behind on the
shortest bodies, `sequential` and `inspect`, by a few hundredths of a millisecond: what
they do besides compiling is a handful of small builtin calls, each dearer in djs (see
[Operation by operation](#operation-by-operation)). On `ts` djs compiles the TypeScript
itself, while the others get JavaScript stripped outside the timing.

Psychoscript is about as fast as quickjs-wasi over the set. It is second to djs on
`fanout` and `loop`, as node's JIT compiles its interpreter and its regular expressions
run on node's matcher, and it is behind the QuickJS releases on the bodies that do the
most work in the interpreter, `json`, `ts` and `heavy`.

## Memory

<!-- gen:status engines-memory -->
![Linear memory after the run per workload and engine (Psychoscript: V8 heap peak), in MiB on a logarithmic scale](gen/chart-engines-memory.svg)

| workload | djs | quickjs-wasi | QuickJS | QuickJS-NG | quickjs-emscripten | quickjs-emscripten (NG) | monty | Psychoscript, V8 heap |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| sequential | 0.5 | 1.4 | 0.4 | 0.4 | 16.0 | 16.0 | 5.1 | 1.1 |
| fanout | 1.4 | 2.5 | 1.6 | 1.6 | 16.0 | 16.0 | 5.6 | 2.0 |
| media | 0.8 | 2.1 | 1.1 | 1.1 | 16.0 | 16.0 | 5.5 | 1.4 |
| inspect | 0.4 | 1.3 | 0.4 | 0.4 | 16.0 | 16.0 | 5.1 | 1.4 |
| loop | 0.6 | 1.5 | 0.5 | 0.6 | 16.0 | 16.0 | 5.1 | 2.3 |
| text | 0.9 | 1.6 | 0.6 | 0.7 | 16.0 | 16.0 | 7.1 | 3.9 |
| json | 1.2 | 2.2 | 1.1 | 1.3 | 16.0 | 16.0 | 5.9 | 5.9 |
| ts | 1.3 | 2.2 | 1.1 | 1.2 | 16.0 | 16.0 | 5.8 | 8.5 |
| heavy | 3.9 | 3.4 | 2.4 | 2.4 | 16.0 | 16.0 | 7.2 | 29.6 |
| relative to djs | 1.00× | 1.99× | 0.89× | 0.94× | 16.45× | 16.45× | 5.92× | 3.50× |

Linear memory after the run, MiB (Psychoscript: the V8 heap's peak above the start of
the run, median of nine separate runs); the last row is the geometric mean of each
engine's over djs's; measured at c9c7cd537f, 2026-11-28; d0bc2eef16, 2026-11-21, load
3.1 (Psychoscript: 2.9).
<!-- /gen -->

Over the set djs needs about a tenth more memory than the QuickJS releases built here,
about half of quickjs-wasi's, and a fraction of monty's and the emscripten builds'. Where
a body holds large tool results (`fanout`, `media`) djs needs less than the QuickJS
releases. The gap on `text` and `heavy` comes from the garbage collector: djs's traces
the heap once the allocation since the last collection is about as large as what
survived it, so garbage stays until then, while QuickJS counts references and frees most
garbage the moment it is dropped ([Garbage collector](gc.md)).

Psychoscript's peak grows with the work a body does: on `heavy` it is
<!--n engines/psychoscript/heavy/memory mib-->29.6 MiB<!--/n--> of the host's heap,
against <!--n engines/djs/heavy/memory mib-->3.9 MiB<!--/n--> of linear memory for djs,
as V8 lets short-lived objects pile up in its young generation before collecting them.

## Operation by operation

Single operations on data shaped like the workloads', each in a loop, against the faster
of the two QuickJS releases. Above 1, djs is slower.

<!-- gen:status engines-ops -->
![djs's time over the best QuickJS build's, per operation, on a logarithmic scale around parity](gen/chart-engines-ops.svg)

| operation | djs, ms | QuickJS, ms | djs / QuickJS |
| --- | ---: | ---: | ---: |
| `JSON.parse` of 600 query rows | 1.10 | 3.00 | 0.37 |
| `JSON.stringify` of 600 query rows | 0.94 | 3.11 | 0.30 |
| `split("\n")` of file texts | 1.90 | 2.84 | 0.67 |
| `join("\n")` of their lines | 0.61 | 0.88 | 0.69 |
| `includes` per line | 2.15 | 2.60 | 0.83 |
| template literal appends | 4.85 | 4.45 | 1.09 |
| `trim` | 4.45 | 3.78 | 1.18 |
| `slice` | 4.56 | 3.98 | 1.15 |
| `padStart` | 3.95 | 3.12 | 1.27 |
| `toLowerCase` | 5.18 | 10.6 | 0.49 |
| `charCodeAt` loop | 7.39 | 6.48 | 1.14 |
| `String(i)` | 4.23 | 3.45 | 1.23 |
| `toFixed` | 3.62 | 3.18 | 1.14 |
| `Math.max` | 0.54 | 0.56 | 0.96 |
| `Math.floor` | 2.65 | 2.82 | 0.94 |
| `match(/function \w+/g)` | 1.78 | 5.25 | 0.34 |
| `replace(/\s+/g, " ")` | 7.91 | 8.19 | 0.97 |
| `exec` of a line pattern | 9.90 | 13.7 | 0.73 |
| `matchAll` with `/gm` | 3.67 | 5.49 | 0.67 |
| `new RegExp` | 1.60 | 1.90 | 0.84 |
| `map` | 3.07 | 3.58 | 0.86 |
| `sort` with a comparator | 7.61 | 6.03 | 1.26 |
| `sort` of strings | 2.27 | 2.43 | 0.93 |
| `push` | 8.05 | 7.87 | 1.02 |
| `Map.set` with string keys | 15.6 | 10.2 | 1.53 |
| `Set.add` with string keys | 9.74 | 6.92 | 1.41 |
| object spread | 1.07 | 4.50 | 0.24 |
| `Object.entries` and `fromEntries` | 0.00 | 0.11 | - |
| `await` of a value | 5.95 | 17.1 | 0.35 |
| `Promise.all` of 20 | 4.49 | 8.01 | 0.56 |

Milliseconds per loop of the operation (js/bench/engines/ops.ts), the setup's time
subtracted; QuickJS: the faster of the two latest releases; measured at d0bc2eef16,
2026-11-21, load 2.9.
<!-- /gen -->

JSON, splitting and joining, `toLowerCase`, regular expression matching, object spread,
`await` and `Promise.all` are clearly faster in djs. Where djs is behind on a tiny
string or number builtin (`trim`, `slice`, `String(i)`, `toFixed`), the gap is mostly the
call itself: leaving the interpreter's loop for a builtin costs more than QuickJS's call
of a C function. `sort` with a comparator pays for calling a script function per
comparison, and `Map.set` and `Set.add` with string keys take more work per call. These
show in loops of tens of thousands of calls; in the workloads they are a small part of
the time.

## Passing data through the bridge

Moving data between host and sandbox is what [cheap data
passing](goals.md#cheap-data-passing) is about: a tool result going in, a result or a
tool call's arguments coming out. Here each engine uses the best path its embedding
offers ([`js/bench/engines/bridge.ts`](../../js/bench/engines/bridge.ts)).

| engine | value in | value out | a tool call |
| --- | --- | --- | --- |
| djs | the host encodes the value in the wire format, the VM decodes it into cells; a long ASCII string is copied straight into a string the VM reserved | the host reads the value out of the VM's memory in place; the VM does nothing | the call's record names the arguments, which the host reads; the result goes in as above |
| QuickJS, QuickJS-NG | `JSON.stringify` on the host, `JS_ParseJSON` in the VM; strings by `JS_NewStringLen`, bytes as a copied `ArrayBuffer` | `JS_JSONStringify` in the VM, `JSON.parse` on the host; strings as their UTF-8, bytes by pointer | a C function serializes its argument with `JS_JSONStringify` and calls the host |
| quickjs-wasi | JSON text parsed in the VM, or its handle walk (`hostToHandle`) | `JSON.stringify` in the VM, or its handle walk (`dump`) | `newFunction` with the same conversions |
| quickjs-emscripten | JSON text parsed in the VM, or objects built through handles | `dump`: `JSON.stringify` in the VM, `JSON.parse` on the host | `newFunction` with the same conversions |
| monty | JSON text and `json.loads`, or its value arena | `json.dumps`, or the value arena | an external function: the run stops, the host answers with a value arena |
| Psychoscript | a host function's result, copied into the interpreter's values; strings are the host's own and are not copied | a run's result, copied out; bytes come out as base64 text | a sync host function: the argument copied out, the result copied in |

Where an engine has two paths, each number is the faster one's. Every value must read
back equal to what went in. Psychoscript keeps no VM between runs, so its times are
differences of whole runs (with the value and without), and the geometric means leave it
out; its strings show as *no copy*.

### In

<!-- gen:status bridge-in -->
![Putting a value into the VM, per payload and engine, in ms on a logarithmic scale](gen/chart-bridge-in.svg)

| payload | size | djs | quickjs-wasi | QuickJS | QuickJS-NG | quickjs-emscripten | quickjs-emscripten (NG) | monty | Psychoscript |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| call arguments | 102 B | 0.002 | 0.002 | 0.001 | 0.001 | 0.003 | 0.003 | 0.025 | 0.001 |
| JSON, 1 KB | 1 KB | 0.006 | 0.009 | 0.008 | 0.008 | 0.015 | 0.022 | 0.053 | 0.006 |
| JSON, 100 KB | 100 KB | 0.317 | 0.763 | 0.645 | 0.699 | 1.09 | 1.17 | 0.828 | 0.425 |
| JSON, 1 MB | 1,000 KB | 3.14 | 7.35 | 6.4 | 6.95 | 11 | 11.9 | 7.86 | 4.76 |
| JSON, 10 MB | 10,000 KB | 31.5 | 81.6 | 72.6 | 78.4 | 118 | 128 | 98.4 | 57.9 |
| ASCII, 1 MB | 1,000 KB | 0.141 | 0.413 | 0.382 | 0.387 | 3.7 | 3.71 | 2.26 | no copy |
| ASCII, 10 MB | 10,000 KB | 1.21 | 4.19 | 3.79 | 3.84 | 36.6 | 37 | 23.8 | no copy |
| non-ASCII, 1 MB | 1,000 KB | 1.96 | 5.04 | 2.67 | 3.27 | 5.41 | 6.16 | 2.31 | no copy |
| 100k numbers | 1,076 KB | 1.01 | 3.45 | 8.82 | 19.5 | 8.43 | 13.8 | 6.54 | 2.86 |
| bytes, 1 MiB | 1,049 KB | 0.232 | 0.14 | 0.134 | 0.148 | 0.084 | 0.088 | 0.089 | 0.021 |
| nested 100 deep | 4 KB | 0.02 | 0.036 | 0.029 | 0.032 | 0.051 | 0.053 | 0.088 | fails |
| relative to djs | | 1.0× | 2.0× | 1.8× | 2.0× | 3.8× | 4.2× | 4.2× | n/a |

Milliseconds per value put into a fresh VM (median), each engine's best path
(Psychoscript: a run that takes the value from a host function, less the same run
without it); the last row is the geometric mean of each engine's time over djs's;
measured at c9c7cd537f, 2026-11-28; d0bc2eef16, 2026-11-21, load 3.3 (Psychoscript:
3.8).
<!-- /gen -->

djs takes JSON-like values in about half the time of the fastest QuickJS path: a 1 MB
search result in <!--n engines/bridge/djs/json-1m/in-ms .1-->3.1<!--/n--> ms against
<!--n engines/bridge/quickjs/json-1m/in-ms .1-->6.4<!--/n--> ms for QuickJS. The host
writes the value once in the [wire format](host.md) and the VM builds every object at
its final size in one pass, where the others serialize to JSON text on the host and parse
it again in the VM. Numbers gain more, as they cross as binary values instead of decimal
text. A long ASCII string is one copy
(<!--n engines/bridge/djs/text-10m/in-ms .1-->1.2<!--/n--> ms for 10 MB, against
<!--n engines/bridge/quickjs/text-10m/in-ms .1-->3.8<!--/n--> ms for QuickJS); non-ASCII
text gains less, as it is transcoded. Bytes are where djs is behind: a `Uint8Array` is
copied three times on the way in (into the wire buffer, into the module's memory, into
the heap), where the others copy it twice.

### Out

<!-- gen:status bridge-out -->
![Reading a value out of the VM, per payload and engine, in ms on a logarithmic scale](gen/chart-bridge-out.svg)

| payload | size | djs | quickjs-wasi | QuickJS | QuickJS-NG | quickjs-emscripten | quickjs-emscripten (NG) | monty | Psychoscript |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| call arguments | 102 B | 0.001 | 0.004 | 0.002 | 0.002 | 0.004 | 0.005 | 0.022 | 0.002 |
| JSON, 1 KB | 1 KB | 0.003 | 0.017 | 0.011 | 0.015 | 0.036 | 0.044 | 0.027 | 0.004 |
| JSON, 100 KB | 100 KB | 0.128 | 1.31 | 0.901 | 1.21 | 2.76 | 3.4 | 0.531 | 0.214 |
| JSON, 1 MB | 1,000 KB | 1.24 | 12.6 | 8.58 | 12.1 | 28.8 | 35 | 5.21 | 1.25 |
| JSON, 10 MB | 10,000 KB | 13.3 | 128 | 90.4 | 123 | 287 | 354 | 52.5 | 32.7 |
| ASCII, 1 MB | 1,000 KB | 0.075 | 1.2 | 0.322 | 0.265 | 0.675 | 0.909 | 0.216 | no copy |
| ASCII, 10 MB | 10,000 KB | 0.146 | 11.5 | 2.64 | 2.65 | 6.47 | 8.94 | 1.4 | no copy |
| non-ASCII, 1 MB | 1,000 KB | 0.124 | 2.58 | 1.76 | 1.72 | 2.01 | 2.27 | 0.814 | no copy |
| 100k numbers | 1,076 KB | 0.459 | 8.07 | 17.9 | 19.5 | 52.8 | 101 | 8.83 | 0.791 |
| bytes, 1 MiB | 1,049 KB | 0.073 | 0.033 | 0.03 | 0.03 | 0.092 | 0.095 | 0.201 | 0.247 |
| nested 100 deep | 4 KB | 0.011 | 0.077 | 0.059 | 0.07 | 0.18 | 0.233 | 0.053 | fails |
| relative to djs | | 1.0× | 9.1× | 5.8× | 6.6× | 15.3× | 19.4× | 6.4× | n/a |

Milliseconds per value read out of a VM (median), each engine's best path (Psychoscript:
a run that returns the value, less the run that only takes it in); the last row is the
geometric mean of each engine's time over djs's; measured at c9c7cd537f, 2026-11-28;
d0bc2eef16, 2026-11-21, load 3.3 (Psychoscript: 3.8).
<!-- /gen -->

Reading out is where the designs differ most. The host reads a djs value straight out of
the VM's memory and the VM does no work, while every other engine writes the value as
JSON text in the VM for the host to parse. A 1 MB search result comes out of djs in
<!--n engines/bridge/djs/json-1m/out-ms .2-->1.24<!--/n--> ms, against
<!--n engines/bridge/quickjs/json-1m/out-ms .1-->8.6<!--/n--> ms for QuickJS. A string
comes out at the speed of a memory copy. Psychoscript's copy is level with djs for 1 MB
(<!--n engines/bridge/psychoscript/json-1m/out-ms .2-->1.25<!--/n--> ms) and falls behind
for 10 MB (<!--n engines/bridge/psychoscript/json-10m/out-ms .0-->33<!--/n--> ms against
<!--n engines/bridge/djs/json-10m/out-ms .0-->13<!--/n--> ms).

### Throughput and memory

<!-- gen:status bridge-rate -->
| engine | JSON 1 MB, in | out | JSON 10 MB, in | out | ASCII 10 MB, in | out | non-ASCII 1 MB, in | out | bytes 1 MiB, in | out |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| djs | 319 | 807 | 317 | 753 | 8,256 | 68,587 | 510 | 8,045 | 4,522 | 14,404 |
| quickjs-wasi | 136 | 80 | 123 | 78 | 2,388 | 869 | 199 | 388 | 7,495 | 31,969 |
| QuickJS | 156 | 117 | 138 | 111 | 2,641 | 3,789 | 375 | 569 | 7,837 | 34,953 |
| QuickJS-NG | 144 | 83 | 127 | 81 | 2,601 | 3,767 | 306 | 582 | 7,104 | 34,493 |
| quickjs-emscripten | 91 | 35 | 85 | 35 | 273 | 1,546 | 185 | 498 | 12,424 | 11,361 |
| quickjs-emscripten (NG) | 84 | 29 | 78 | 28 | 270 | 1,118 | 162 | 441 | 11,970 | 11,049 |
| monty | 127 | 192 | 102 | 190 | 420 | 7,127 | 432 | 1,229 | 11,782 | 5,230 |
| Psychoscript | 210 | 801 | 173 | 306 | no copy | no copy | no copy | no copy | 50,171 | 4,242 |

MB per second: the payload's size over the median time; measured at c9c7cd537f,
2026-11-28; d0bc2eef16, 2026-11-21, load 3.3 (Psychoscript: 3.8).
<!-- /gen -->

<!-- gen:status bridge-memory -->
| engine | idle | JSON 10 MB in | and out | ASCII 10 MB in | and out |
| --- | ---: | ---: | ---: | ---: | ---: |
| djs | 0.4 | 42.2 | 42.2 | 14.6 | 14.6 |
| quickjs-wasi | 1.3 | 42.2 | 52.0 | 20.4 | 20.4 |
| QuickJS | 0.3 | 36.7 | 56.6 | 19.4 | 19.4 |
| QuickJS-NG | 0.4 | 41.3 | 51.1 | 19.4 | 19.4 |
| quickjs-emscripten | 16.0 | 42.0 | 83.1 | 24.2 | 24.2 |
| quickjs-emscripten (NG) | 16.0 | 50.4 | 83.1 | 24.2 | 24.2 |
| monty | 5.0 | 82.6 | 108.6 | 14.5 | 32.6 |
| Psychoscript, V8 heap | 0.0 | 90.7 | 115.3 | 0.8 | 0.7 |

Linear memory, MiB: of a fresh VM, after putting the value in, and after reading it back
out (Psychoscript: the V8 heap's peak above the start of a run that takes the value in,
and of one that takes it in and returns it); measured at c9c7cd537f, 2026-11-28;
d0bc2eef16, 2026-11-21, load 3.3 (Psychoscript: 3.8).
<!-- /gen -->

After a 10 MB value goes in, each engine's memory is mostly the value itself. Reading it
out adds nothing in djs, while the engines that go through JSON text need room for the
text, which doubles the emscripten builds' memory.

### End to end

Three whole runs, each in a fresh VM, with a host function `tool` that every engine calls
synchronously: a 1 MB search result of which the script returns one path, a 1 MB file
that the script edits with one `replace` and passes to a second call, and a thousand calls
with small arguments and results.

<!-- gen:status bridge-e2e -->
![Whole runs that pass data through a tool, per engine, in ms on logarithmic scales](gen/chart-bridge-e2e.svg)

| case | djs | quickjs-wasi | QuickJS | QuickJS-NG | quickjs-emscripten | quickjs-emscripten (NG) | monty | Psychoscript |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| one field of 1 MB | 3.26 | 7.36 | 6.69 | 7.45 | 11.8 | 12.8 | 29.8 | 5.75 |
| edit a 1 MB file | 0.37 | 1.7 | 4.04 | 5.56 | 11.8 | 11.8 | 2.89 | 0.175 |
| 1,000 small calls | 3.22 | 3.05 | 1.69 | 2.05 | 5.28 | 5.6 | 20.1 | 1.73 |

Milliseconds per run in a fresh VM (median): compiling and running the script, its tool
calls through each engine's host function; measured at c9c7cd537f, 2026-11-28;
d0bc2eef16, 2026-11-21, load 3.3 (Psychoscript: 3.8).
<!-- /gen -->

Reading one field of a 1 MB result is decided by putting the result in, since every
engine builds the whole value first. Editing a 1 MB file shows both directions: djs takes
<!--n engines/bridge/djs/e2e/edit-1m-ms .2-->0.37<!--/n--> ms against
<!--n engines/bridge/quickjs/e2e/edit-1m-ms .1-->4.0<!--/n--> ms for QuickJS, whose host
function writes the megabyte as JSON text and parses it again on the host. Psychoscript,
whose strings are the host's own, is fastest here at
<!--n engines/bridge/psychoscript/e2e/edit-1m-ms .2-->0.18<!--/n--> ms.

A thousand small calls are where djs is behind:
<!--n engines/bridge/djs/e2e/calls-1000-ms .1-->3.2<!--/n--> ms against
<!--n engines/bridge/quickjs/e2e/calls-1000-ms .1-->1.7<!--/n--> ms for QuickJS. With
small values the call itself dominates: a djs run returns to the host at every call and
is run again with the result ([Suspension](suspension.md)), while the C embedding calls
the host function from inside the interpreter. quickjs-wasi is slightly ahead of djs
too; the emscripten builds and monty, which stops and resumes its run for every call,
are behind.

## Runaway scripts

A host runs scripts it did not write, and some never end or allocate until memory runs
out. [`js/bench/engines/traps.ts`](../../js/bench/engines/traps.ts) runs nine such
scripts on every engine, each in a child process that is killed after 10 s or at 4 GiB
resident. Every engine gets the same budget through its own limits: one second of run
time and a 64 MiB heap. Each script runs inside a `try` that returns what it caught, and
afterwards the same process runs a small script in a fresh VM. djs's limits are on
[Limits](limits.md).

| engine | time | memory | stack |
| --- | --- | --- | --- |
| djs | an `AbortSignal` that times out, checked between fuel slices | `memoryLimit` | its frames live in the heap: a fixed depth limit |
| quickjs-wasi | `interruptHandler` with a deadline | `memoryLimit` | `maxStackSize`, 48 KiB |
| QuickJS, QuickJS-NG | an interrupt handler with a deadline (`JS_SetInterruptHandler`) | `JS_SetMemoryLimit` | `JS_SetMaxStackSize`, 48 KiB |
| quickjs-emscripten | `setInterruptHandler(shouldInterruptAfterDeadline(...))` | `setMemoryLimit` | `setMaxStackSize`, 48 KiB |
| monty | its run time limit | its memory limit | its default recursion limit |
| Psychoscript | `timeoutMs` | none | its own, and fixed caps: strings of 2^24 characters, arrays of ten million elements, values 32 levels deep across the boundary |

The QuickJS builds get a 48 KiB stack limit because the releases built here have a
64 KiB stack; with a larger limit, deep recursion overflows the host's native stack and
the run ends in a wasm trap instead of an error inside the script.

| case | what the script does |
| --- | --- |
| endless loop | `for (;;) {}` |
| endless promise jobs | a promise job that queues itself again, while the run awaits a promise that never settles |
| growing an array | pushes small objects until memory runs out |
| a 1 GiB string | `"x".repeat(2 ** 30)` |
| a doubling string | `s += s` until it fails |
| unbounded recursion | a function that calls itself |
| `JSON.parse`, 10⁶ deep | arrays nested a million deep |
| `JSON.stringify`, 10⁵ deep | objects nested a hundred thousand deep |
| `/(a+)+$/` backtracking | the pattern on forty `a`s and a `!`: exponential for a backtracking matcher |

monty runs the same scripts in Python.

<!-- gen:status traps -->
| case | djs | quickjs-wasi | QuickJS | QuickJS-NG | quickjs-emscripten | quickjs-emscripten (NG) | monty | Psychoscript |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| endless loop | stopped (time), 1.0 s | stopped (time), 1.0 s | stopped (time), 1.0 s | stopped (time), 1.0 s | stopped (time), 1.0 s | stopped (time), 1.0 s | stopped (time), 1.0 s | stopped (time), 1.0 s |
| endless promise jobs | stopped (time), 1.0 s | stopped (time), 1.0 s | no result, 1.0 s | stopped (time), 1.0 s | no result, 1.0 s | stopped (time), 1.0 s | stopped (time), 1.0 s | stopped (time), 1.0 s |
| growing an array | caught InternalError (memory), 0.2 s | caught InternalError (memory), 0.2 s | caught (memory), 0.1 s | caught `null`, 0.1 s | caught InternalError (memory), 0.6 s | caught InternalError (memory), 0.7 s | stopped (memory), 0.2 s | stopped (time), 1.0 s |
| a 1 GiB string | caught RangeError (length), 0.01 s | caught RangeError (length), 0.00 s | caught RangeError (length), 0.00 s | caught RangeError (length), 0.01 s | caught RangeError (length), 0.00 s | caught RangeError (length), 0.00 s | stopped (memory), 0.01 s | caught RangeError (length), 0.02 s |
| a doubling string | caught RangeError (length), 0.01 s | caught InternalError (length), 0.00 s | caught InternalError (length), 0.00 s | stopped (length), 0.00 s | caught InternalError (length), 0.00 s | caught InternalError (length), 0.00 s | stopped (memory), 0.02 s | caught RangeError (length), 0.02 s |
| unbounded recursion | caught RangeError (stack), 0.01 s | caught RangeError (stack), 0.00 s | caught InternalError (stack), 0.00 s | caught RangeError (stack), 0.01 s | caught InternalError (stack), 0.00 s | caught RangeError (stack), 0.00 s | caught RecursionError (stack), 0.02 s | caught RangeError (stack), 0.03 s |
| `JSON.parse`, 10⁶ deep | caught SyntaxError (stack), 0.01 s | caught RangeError (stack), 0.01 s | caught SyntaxError (stack), 0.01 s | caught RangeError (stack), 0.01 s | caught SyntaxError (stack), 0.01 s | caught RangeError (stack), 0.01 s | caught JSONDecodeError (stack), 0.02 s | caught RangeError (stack), 0.07 s |
| `JSON.stringify`, 10⁵ deep | caught RangeError (stack), 0.02 s | caught RangeError (stack), 0.03 s | caught InternalError (stack), 0.03 s | caught RangeError (stack), 0.03 s | caught InternalError (stack), 0.04 s | caught RangeError (stack), 0.05 s | caught RecursionError (stack), 0.06 s | caught RangeError (depth), 0.04 s |
| `/(a+)+$/` backtracking | stopped (time), 1.0 s | stopped (time), 1.0 s | stopped (time), 1.0 s | stopped (time), 1.0 s | stopped (time), 1.0 s | stopped (time), 1.0 s | completed, 0.02 s | hangs, killed at 10.1 s |

What ended each run and when, under a 1 s time budget and a 64 MiB heap cap, by each
engine's own mechanisms; caught: the script caught the error; stopped: the engine ended
the run, the script could not catch it; measured at 08a272dbba, 2026-11-28; f662483e75,
2026-11-28, load 4.0 (Psychoscript: 4.0).
<!-- /gen -->

<!-- gen:status traps-memory -->
| case | djs | quickjs-wasi | QuickJS | QuickJS-NG | quickjs-emscripten | quickjs-emscripten (NG) | monty | Psychoscript, V8 heap |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| endless loop | 0.5 | 1.3 | 0.3 | 0.4 | 16.0 | 16.0 | 5.0 | 6.2 |
| endless promise jobs | 0.8 | 1.3 | 0.3 | 0.4 | 16.0 | 16.0 | 5.0 | 37.0 |
| growing an array | 62.1 | 65.2 | 64.2 | 64.8 | 357.5 | 357.5 | 72.3 | 1337.3 |
| a 1 GiB string | 0.5 | 1.3 | 0.3 | 0.4 | 16.0 | 16.0 | 5.0 | 7.3 |
| a doubling string | 0.5 | 1.3 | 0.3 | 0.4 | 16.0 | 16.0 | 68.5 | 7.3 |
| unbounded recursion | 15.2 | 1.3 | 0.4 | 0.4 | 16.0 | 16.0 | 5.0 | 8.2 |
| `JSON.parse`, 10⁶ deep | 3.2 | 5.3 | 4.1 | 4.4 | 16.0 | 16.0 | 9.8 | 59.8 |
| `JSON.stringify`, 10⁵ deep | 8.2 | 8.6 | 7.6 | 7.7 | 16.0 | 16.0 | 32.7 | 34.2 |
| `/(a+)+$/` backtracking | 0.5 | 1.3 | 0.3 | 0.4 | 16.0 | 16.0 | 5.0 | 102.2 RSS |

MiB: linear memory after the run (Psychoscript: the V8 heap's peak above the start of
the run, or where the process was killed its resident size then); - where the process
was killed; measured at 08a272dbba, 2026-11-28; f662483e75, 2026-11-28, load 4.0
(Psychoscript: 4.0).
<!-- /gen -->

Every engine stops the endless loop and the endless promise jobs at the budget, and all
but monty and Psychoscript stop the backtracking expression there too; the script cannot
catch these stops. Bellard's QuickJS, in both builds, drops an interrupted promise job,
and the run ends without a result. monty's matcher finishes the backtracking case at
once. Psychoscript cannot interrupt a match, which runs on node's own matcher, so its
host's thread stays blocked until the outer kill.

Out of memory differs most. djs reaches its cap with a catchable
`InternalError: out of memory`, and a reserve it holds back lets the handler run.
quickjs-wasi does the same. QuickJS-NG throws `null`, and Bellard's QuickJS leaves the
handler no room to build a message. The emscripten builds overshoot their 64 MiB limit
and reach out of memory at
<!--n traps/quickjs-emscripten/grow/memory mib.0-->358 MiB<!--/n-->. monty ends the run
when its limit is passed. Psychoscript has no memory limit: the growing array takes
<!--n traps/psychoscript/grow/rss mib.0-->1,420 MiB<!--/n--> of the host's memory before
the time budget ends the run.

Huge single allocations are refused up front with a catchable error, except in monty,
whose memory limit ends the run, and for the doubling string in QuickJS-NG, which ends
the run. Recursion and deep nesting are a catchable error everywhere. After every case,
each engine ran a fresh VM in the same process, except Psychoscript after the blocked
match.

## Re-running

```sh
scripts/bench-engines.sh          # fetch and build the engines, run, print the tables
scripts/bench-engines.sh --setup  # fetch and build only
scripts/status.py engines         # three runs; record the medians for this page
scripts/status.py bridge          # only the bridge benchmark
scripts/status.py engines --engines psychoscript  # one engine's numbers, the rest kept
scripts/status.py traps           # the runaway scripts (node js/bench/engines/traps.ts)
cargo run -q -p djs-docs -- regen # rewrite the tables
```

The engines go into `vendor/engines` of the primary checkout, pinned: the npm packages by
[`js/bench/engines/package-lock.json`](../../js/bench/engines/package-lock.json), wasi-sdk
and the QuickJS sources by SHA-256 in
[`scripts/bench-engines.sh`](../../scripts/bench-engines.sh). Record numbers on a quiet
machine (load below about 4); the harness prints the load it started at.

## Where to look

- [`js/bench/engines/run.ts`](../../js/bench/engines/run.ts): the harness, what it times and how
- [`js/bench/engines/engines.ts`](../../js/bench/engines/engines.ts): each engine behind one
  interface, with its paths in and out for the bridge benchmark
- [`js/bench/engines/bridge.ts`](../../js/bench/engines/bridge.ts): the bridge benchmark, its
  payloads and end-to-end cases; [`driver.c`](../../js/bench/engines/driver.c): the C embedding
  of the two QuickJS releases
- [`js/bench/engines/ops.ts`](../../js/bench/engines/ops.ts): the single operations
- [`js/bench/engines/traps.ts`](../../js/bench/engines/traps.ts): the runaway scripts, each
  engine's limits (`limited` in engines.ts) and the child processes that contain them
- [`js/bench/engines/prelude.js`](../../js/bench/engines/prelude.js),
  [`prelude.py`](../../js/bench/engines/prelude.py): the stub tools inside the engines
- [`tests/bench/codemode/`](../../tests/bench/codemode/): the workloads, their Python
  translations and [`tools.ts`](../../tests/bench/codemode/tools.ts), the invented tool data
- [`scripts/bench-engines.sh`](../../scripts/bench-engines.sh): fetching and building the engines

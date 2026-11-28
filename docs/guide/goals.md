# Goals

Every unusual choice in djs serves one of the goals below. Five are ranked: when two
pull in different directions, the one listed first wins. Four requirements hold under
all of them. Each section says what the goal means for a user, why djs chose it, how it
is met and what it costs.

> **In short.** In priority order: **cheap data passing** between the sandbox and its
> host, **fast startup in wasm**, compiling with **no syntax tree**, **persistence** of a
> waiting run, and the ability to **suspend anywhere**. Under all of them: **isolation**,
> **determinism**, **wasm32 first** and **QuickJS's behavior**.

## The ranked goals

### Cheap data passing

**For you:** tool results go into a script, and its output comes back to the host, with
little copying or converting. A large ASCII string goes in as a memory copy, without a
serializer and a parser.

**Why:** a codemode script exists to combine tool results: long strings, arrays of
similar objects, base64 images. For many scripts, moving that data is most of the work.

**How:** a value encoding the host can decode ([values](values.md)), a heap in one byte
array the host reads in place ([the arena](arena.md)), and a compact binary format for
values going in ([the wasm boundary](host.md)). [The JavaScript
API](js-api.md#values-in-and-out) says what crosses and how.

**The cost:** the host's reader depends on the engine's heap layout, so it is generated
from the engine's own tables. What comes out is a tree of plain values, not live objects.

### Fast startup in wasm

**For you:** a new sandbox is ready in well under a millisecond, the wasm module is
small to download and compile, and a sandbox takes a few hundred KB of memory.

**Why:** a codemode script runs once, for milliseconds. Everything before its first
instruction is latency, and every sandbox's memory counts when a host runs many.

**How:** the initialized realm ships as a prebuilt image, so creating a VM is a copy
([the base image](images.md#the-base-image)). The compiler works in one pass (next
goal), and most builtins are compact bytecode rather than Rust ([builtins](builtins.md)).

**The cost:** every builtin grows the base image that each VM starts with, so each one
is weighed for size, and code that would be faster as native Rust often stays bytecode.

### No syntax tree

**For you:** scripts compile fast and in little memory, and TypeScript runs directly,
with no separate transpile step.

**Why:** scripts are written fresh every time, so compile time is part of every run, and
models often write TypeScript.

**How:** like QuickJS, the parser emits bytecode as it parses ([the
compiler](compiler.md)), and the same pass erases types ([TypeScript](typescript.md)).

**The cost:** the parser must settle every ambiguity before it emits code, which makes
arrow functions, destructuring and TypeScript's generics harder to compile. Optimizations
that need a whole function's tree are out of reach.

### Persistence

**For you:** a run that waits for a tool, for minutes or days, can be written out, its
sandbox thrown away, and the run continued later in another process, also by a later
build of djs that compiles the waiting functions the same way.

**Why:** a script may wait for a slow tool or a person. Keeping its sandbox in memory
all that time is wasteful, and a restart would lose it.

**How:** at an **idle point**, where the run only waits for its tools, djs writes it as a
[snapshot](snapshots.md): its objects by kind and field names, builtins by name, and its
code by its place in the script, compiled again on load and checked by bytecode hash.
An [image](images.md), a copy of the arena, captures any stop, but it loads only into
the build that made it, so it stays inside one process.

**The cost:** a run can be persisted only while it waits, not in the middle of a
computation. A build that compiles a waiting function differently refuses the snapshot,
and a few values (weak references, changed builtins) cannot be written.

### Suspend anywhere

**For you:** the host keeps control. A script that loops forever, runs too long or is
cancelled stops between two instructions, also inside a `map` callback, a getter or a
promise job, and can continue later in the same process.

**Why:** scripts are untrusted and may be wrong, and the thread that runs them belongs
to the host.

**How:** the interpreter keeps no JavaScript state on the Rust stack
([interpreter](interpreter.md)), fuel measures work ([limits](limits.md),
[suspension](suspension.md)), and builtins can stop in the middle
([builtins](builtins.md)).

**The cost:** every call goes through frames in the heap instead of the native stack,
and every builtin that runs user code must be written so that it can stop.

## Under every goal

### Isolation

**For you:** a script reaches nothing its host did not give it. It has no file system,
network, clock or randomness of its own, and it cannot take more memory, time or stack
than the host allows.

**Why:** the scripts are written by a model, from inputs that may be hostile, and run
inside the host's process.

**How:** the engine does no I/O: the clock, the random seed and every tool are inputs
from the host ([the language](language.md#what-is-left-out-and-why)). Fuel, a memory cap
and a stack limit bound a run ([limits](limits.md)). Each sandbox is its own wasm
instance with no imports, so an engine bug can at worst corrupt that one VM. Native
builds, which lack that boundary, bounds-check every heap access instead
([offsets, not pointers](arena.md#offsets-not-pointers)).

**The cost:** everything a script may do outside its memory is a host function the host
writes, and the engine has no timers or event loop of its own.

### Determinism

**For you:** the VM reads nothing from its environment, so the same script with the same
inputs, delivered in the same order, does the same thing however it was sliced, stopped
and resumed. In deterministic mode a run can be recorded and replayed, and a waiting run
whose snapshot a newer build refuses can be run again to where it was.

**Why:** it makes suspension testable (a run stopped a thousand times must equal a run
in one go), makes a misbehaving script reproducible, and gives a host a way back when a
newer build refuses a snapshot.

**How:** the clock, the time zone, the random seed and weak references are inputs the
host sets, tool results take effect one at a time in the order they were settled, and
the heap is laid out as a function of the program ([determinism](determinism.md)).

**The cost:** some common engine techniques are ruled out (hashing by address, weak
shape transitions, collections whose timing depends on the machine), and weak references
are strong in deterministic mode.

### wasm32 first

**For you:** djs is at its best as a WebAssembly module inside a JavaScript host: node, a
browser or another wasm runtime.

**Why:** that is where codemode sandboxes run.

**How:** memory and speed are judged in V8's wasm tier. Layouts assume a 32-bit address
space, memory grows in 64 KiB pages and never shrinks, and code size matters as much as
speed.

**The cost:** the native build works and is tested, but is not tuned, and a heap is
limited to what 32-bit offsets reach.

### QuickJS's behavior

**For you:** what a script prints, including the text of error messages, is what
QuickJS prints for it. The language is current ECMAScript in strict mode.

**Why:** djs takes the place of QuickJS in agents' codemode, and both the models and the
hosts' tests read what the engine prints.

**How:** where the specification leaves room, djs does what QuickJS does, and every
deliberate difference is declared in the tests ([testing](testing.md)).

**The cost:** some messages and formats follow QuickJS where another engine's would be
clearer.

## Non-goals

djs is always strict. It has no `with`, no direct `eval`, no `Intl`, `Temporal`,
`SharedArrayBuffer` or workers, and no JIT. A codemode body may import the host's modules
but is not a module itself, and `import()` in it rejects; native hosts can load
[modules](language.md#modules). Each of these would cost size or complexity for scripts
that do not need them ([the language](language.md) lists what is left out and why). The
conformance target is the part of test262 that codemode scripts can reach.

djs is not a general-purpose runtime: it has no event loop, timers, file system or
network of its own.

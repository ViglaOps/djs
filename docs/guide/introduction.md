# Introduction

> **Experimental.** djs is under active development. Expect bugs and changes to APIs
> and behavior.

djs is a small JavaScript and TypeScript engine written in Rust. It runs the short
scripts that call tools, written by a language model or a person, inside a WebAssembly
sandbox. It can stop such a script at any instruction, write it out while it waits for a
tool, and continue it later in another process.

> **In short.** djs is an engine for an agent's *codemode*: small programs that call a
> host's tools and return what matters. All of a run's state lives in one byte array, so
> a run can stop anywhere, the host reads results straight out of that memory, and a run
> that waits for tools can be saved as a snapshot.

## A codemode script

Instead of calling tools one at a time, a model writes a small program that calls them,
combines their results and returns what it wants to show. The program runs in a
sandbox: the host decides which tools exist, and nothing else of the outside world is
reachable.

```js live
// A stand-in for a tool the host provides, such as `tools.search`.
const search = async (q) => [
  { name: "djs", stars: 120, lang: "Rust" },
  { name: "quickjs", stars: 9000, lang: "C" },
];
const hits = await search("small js engines");
const rust = hits.filter((h) => h.lang === "Rust");
console.log(`${rust.length} of ${hits.length} in Rust:`, rust.map((h) => h.name).join(", "));
return rust;
```
<!-- gen:run -->
```text
1 of 2 in Rust: djs
```
<!-- /gen -->

A script is the body of an async function: `await` and `return` work at the top level,
and the returned value is the result the host reads. Each trait of such scripts led to
one of djs's [goals](goals.md):

| A codemode script | Goal |
| --- | --- |
| receives tool results: long strings, arrays of similar objects, base64 images | [cheap data passing](goals.md#cheap-data-passing) |
| runs for milliseconds, once, then is thrown away | [fast startup in wasm](goals.md#fast-startup-in-wasm) |
| is written fresh every time | [no syntax tree](goals.md#no-syntax-tree) |
| waits for tools that may take minutes | [persistence](goals.md#persistence) |
| may loop forever, hog the host or be cancelled | [suspend anywhere](goals.md#suspend-anywhere) |

Under all of them, a script is [isolated](goals.md#isolation), a run is
[deterministic](goals.md#determinism), [wasm32 comes first](goals.md#wasm32-first), and
behavior [matches QuickJS](goals.md#quickjss-behavior), down to the error messages.

## The shape of the system

![The parts of djs and the arena they share](img/overview.svg)

- The **compiler** turns JavaScript or TypeScript into bytecode in a single pass,
  without a syntax tree ([compiler](compiler.md)).
- The **interpreter** runs the bytecode. JavaScript calls do not recurse on the Rust
  stack, so it can return to the host after any instruction
  ([interpreter](interpreter.md), [suspension](suspension.md)).
- The **arena** holds all VM state: objects, strings, bytecode, frames, the job queue,
  pending tool calls. References are `u32` offsets, so the arena can be copied and read
  from outside ([the arena](arena.md)).
- The **garbage collector** compacts the arena in place, so the heap stays small and is
  laid out the same way on every run ([garbage collector](gc.md)).
- The **builtins** (`Array.prototype.map`, `JSON.parse`, ...) are written in a subset of
  TypeScript, compiled to bytecode in the base image or, for a few hot ones, to Rust
  ([builtins](builtins.md)).
- **Snapshots** write a waiting run as data, which a fresh sandbox loads to continue it
  ([snapshots](snapshots.md)).
- The **host** loads the djs-wasm module, sends values in through a compact wire format
  and reads results from the arena in place ([wasm boundary](host.md)). The
  `@earendil-works/djs` package wraps this in one class, `Sandbox`.

## What it looks like from a host

The host package is on npm (`npm install @earendil-works/djs`, see
[installing](js-api.md#installing)). A host creates a sandbox with the tools a script may
call, and runs the script:

```ts
import { Sandbox } from "@earendil-works/djs";

const sandbox = await Sandbox.create({
  asyncFunctions: { "tools.search": async (q) => searchTheWeb(q as string) },
  maxFuel: 50_000_000,
});
const result = await sandbox.runAsync(
  `const hits = await tools.search(query); return hits.slice(0, 3);`,
  { query: "small js engines" },
);
```

[The JavaScript API](js-api.md) covers the rest, up to runs that are saved as a snapshot
and continued in another process.

## How to read this guide

*Using djs* describes what a user sees: the [goals](goals.md), the
[language](language.md) and its [TypeScript](typescript.md) support, the
[JavaScript](js-api.md) and [Rust](rust-api.md) APIs, [snapshots](snapshots.md),
[limits](limits.md), [determinism](determinism.md), [benchmarks](benchmarks.md) and the
[CLI and REPL](cli.md). Its last page shows how [one agent host](pi.md) uses djs.

*How it works* goes bottom up: the [arena](arena.md), [values](values.md), [the
heap](heap.md), the [compiler](compiler.md), the [interpreter](interpreter.md),
[suspension](suspension.md), the [garbage collector](gc.md), [images](images.md),
[builtins](builtins.md), the [wasm boundary](host.md) and [testing](testing.md). Each
chapter states what its design costs.

The *Reference* lists the [opcodes](ref-opcodes.md), [cell layouts](ref-cells.md) and
[intrinsics](ref-intrinsics.md), generated from the engine's own tables, and the project's
[status](status.md) in numbers.

On the docs site, examples marked *live* run in djs-wasm in your browser and run again
as you edit them. The output under each example was produced by this build of djs. An
example with a `debugger;` statement pauses there and shows the run's snapshot.

# djs

<p class="lead">A small JavaScript and TypeScript engine for the scripts an agent writes:
programs that call tools, combine their results and return what matters. djs runs them
in a WebAssembly sandbox. It can stop a run at any instruction, write it out while it
waits for a tool, and continue it later, somewhere else.</p>

> **Experimental.** djs is under active development. Expect bugs and changes to APIs
> and behavior.

<p class="cta"><a class="button" href="introduction.html">Read the guide</a><a class="button secondary" href="https://github.com/earendil-works/djs">Source on GitHub</a></p>

```ts
import { Sandbox } from "@earendil-works/djs";

const sandbox = await Sandbox.create({
  asyncFunctions: { search: async (q) => mySearch(q as string) },
});
const count = await sandbox.runAsync(
  "const hits = await search(q); return hits.length",
  { q: "small js engines" },
);
```

<div class="features">

- **[One arena](arena.md)** All of a run's state lives in one byte array addressed by
  offsets. A new VM is a copy of a prebuilt image, made in microseconds.
- **[Suspend anywhere](goals.md#suspend-anywhere)** JavaScript calls never recurse on
  the native stack, so a run can stop between any two instructions, also inside a
  getter or a `map` callback, and resume.
- **[Persistence](goals.md#persistence)** A run that waits on its tools can be written
  out as a [snapshot](snapshots.md) and continued in another process.
- **[Cheap data passing](goals.md#cheap-data-passing)** Tool results go in through a
  compact wire format, and the host reads results straight from the VM's heap.
- **[No syntax tree](goals.md#no-syntax-tree)** A single pass turns source into stack
  bytecode, the way QuickJS does. TypeScript's types are erased while parsing.
- **[Determinism](goals.md#determinism)** Time, randomness and weak references are
  inputs from the host, so in deterministic mode the same inputs give byte-identical
  heaps, natively and in wasm.

</div>

djs is written in `no_std` Rust and behaves like QuickJS, down to its error messages. It
passes <!--n test262/passed-->39,325<!--/n--> of the <!--n test262/active-->39,365<!--/n-->
test262 tests it targets, and its wasm module is <!--n wasm/brotli kb-->418 KB<!--/n-->
with brotli. Start with the [introduction](introduction.md);
[the JavaScript API](js-api.md) shows how to embed it.

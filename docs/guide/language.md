# Language

djs runs the JavaScript of the current ECMAScript specification, with its standard
library, in strict mode.

> **In short.** Code is always strict. A host runs a script as the body of an async
> function, so `await` and `return` work at the top level. Left out are sloppy mode,
> direct `eval`, `Intl`, `Temporal`, shared memory, timers and I/O. A body may import the
> host's modules; module code runs only in Rust hosts. The rest of the standard library is there, with QuickJS's behavior and
> error messages.

## Always strict

Every piece of code djs compiles is strict mode code, with or without a `"use strict"`
directive. There is no sloppy mode to fall back to: assigning to an undeclared name is a
`ReferenceError`, `this` in a plain function call is `undefined`, octal literals and
`with` are syntax errors, and writing to a read-only property throws.

```js live
function whoAmI() { return this; }
console.log(typeof whoAmI());
try {
  undeclared = 1;
} catch (e) {
  console.log(String(e));
}
try {
  Object.freeze([1, 2]).push(3);
} catch (e) {
  console.log(String(e));
}
```
<!-- gen:run -->
```text
undefined
ReferenceError: 'undeclared' is not defined
TypeError: object is not extensible
```
<!-- /gen -->

One exception: a function made by the `Function` constructor without a `"use strict"`
directive gets the sloppy binding of `this` (the global object when called plainly), and
nothing else of sloppy mode.

> **Trade-off.** Strict only. Sloppy mode doubles the semantics of scopes, `arguments`,
> `this` and assignment, and each path would need the same care for suspension, snapshots
> and determinism. The cost: an old snippet that relies on sloppy semantics (an implicit
> global, `arguments.callee`) throws instead of running.

## Codemode bodies and Scripts

A host runs a script as a **codemode body**: the body of an async function, with
top-level `await` and `return`. The values the host passes (`params` in the
[JavaScript API](js-api.md#running-code)) are its parameters. What the body returns is
the run's result; an exception it does not catch is the run's error.

```js live
const sizes = await Promise.all(["a", "bb", "ccc"].map(async (s) => s.length));
if (sizes.length === 0) return "nothing";
const total = sizes.reduce((a, b) => a + b);
console.log(sizes, total);
return total;
```
<!-- gen:run -->
```text
[1,2,3] 6
```
<!-- /gen -->

A body's declarations are local to it: two runs in the same sandbox share only what the
first one put on `globalThis`.

The second kind of code is a **Script** in the specification's sense: top-level `var`
and function declarations become properties of the global object, `let`, `const` and
`class` go into a global lexical scope that later Scripts see, and there is no top-level
`await`. [`djs run`](cli.md#djs-run) without `--body`, the [REPL](cli.md#the-repl) and
the test suites run Scripts.

### Imports in a body

A body may start with import declarations of **host modules**, whose exports are the
host's functions and objects, such as a tool server's functions
([host modules](js-api.md#host-modules)).

```js
import { search_issues } from "@mcp/github";
import * as linear from "@mcp/linear";
const hits = await search_issues({ q: "snapshots" });
return await linear.create_issue({ title: hits[0].title });
```

Every form of import declaration works: named, renamed and string names (`"get issue"
as get`), a namespace (`* as linear`), a default import, a bare `import "spec"`, and in
TypeScript `import type` and `type` specifiers, which are erased. An unknown module or
export is a `SyntaxError` before any of the body runs.

A body that imports is still a body, not a module:

- the imports come before its first other statement; an import later in the body is a
  `SyntaxError`;
- each imported name is a parameter of the body, bound when the run starts: assignable,
  and not a live binding;
- there is no `export`, and the body still returns its result;
- `import()` does not reach host modules: it returns a rejected promise, as below;
- import attributes (`with { type: "json" }`) are not supported.

A run that imported functions [snapshots](snapshots.md) like any other: the snapshot
names the imported functions and namespaces as the host's values.

## Modules

The third kind is **module code**, for Rust hosts that embed djs: a policy written as a
module that imports libraries the host provides. How the host loads modules is on the
[Rust API](rust-api.md#modules) page; the engine itself does no I/O.

Every form of `import` and `export` works, including re-exports, `export * as` and
string names, and so do `import.meta` (whose `url` is the module's key), top-level
`await` and `import()`. Imports are live bindings, and cycles and namespace objects work
as specified. A module's whole graph is linked before any of it runs, so a missing or
ambiguous import is a `SyntaxError` up front; an error a module throws stays its result
for every later import. In TypeScript modules, type-only imports and exports are erased,
and an import that no value refers to is dropped, as tsc does without type information.

A host can also define **synthetic modules**, whose exports are values it made (host
functions, configuration) and can change later; importers see the new value.
**JSON modules** are imported `with { type: "json" }` and have the parsed text as their
default export. An import with `type: "json"` loads only a JSON module and one without
it never does (a `TypeError` either way), so a policy that expects data cannot be handed
code. Any attribute other than `type` is a `SyntaxError`.

`TextEncoder` and `TextDecoder` (UTF-8 only, with `fatal`, `ignoreBOM` and `stream`) come
with the same build. The wasm modules and the [CLI](cli.md) leave all of this out: there
`export` and any import declaration but a body's leading ones are syntax errors,
`import()` returns a rejected promise, and a use of `TextEncoder` is a `ReferenceError`
that names the build.

## What is left out, and why

| Left out | Why |
| --- | --- |
| Sloppy mode, `with` | One set of semantics (above). `with` is a syntax error. |
| Direct `eval` | It can see and change the caller's locals, so every function containing one would need its scopes kept by name. `eval(x)` is always an indirect eval: it compiles `x` as a strict global Script, so its `var`s stay its own. The `Function` constructors work, unless a Rust host built the image with `dynamic_code(false)` ([Rust API](rust-api.md)). |
| ES modules | Only for [Rust hosts](#modules). Hosts give scripts their functions as globals or [imports of host modules](#imports-in-a-body) ([host functions](js-api.md#host-functions)). |
| `Intl` | Locale data is megabytes. `toLocaleString` and friends use a fixed, locale-independent form. |
| `Temporal` | Not needed by the scripts djs runs; `Date` is there. |
| `SharedArrayBuffer`, `Atomics`, `ShadowRealm` | A sandbox is one thread and one realm. |
| Annex B extras | Most of the web-compatibility annex: `__defineGetter__`, `RegExp.$1`, HTML methods such as `"".anchor()`, `RegExp.prototype.compile`. `escape`, `unescape`, `substr` and `getYear` are there. |
| Proper tail calls | They need a different call design. |
| Timers, `fetch`, file access, `structuredClone` | The engine does no I/O and has no event loop: everything outside the script is a host function the host chose to give it. |
| A JIT | wasm and a small module come first; the interpreter is fast enough for scripts that mostly move data. |

A few host-like globals are there because scripts use them and they need no outside
world: `atob`, `btoa`, `queueMicrotask`, `DOMException`, `performance` and `console`,
whose methods the host provides. `performance` is a frozen object with `now()` and
`timeOrigin`, for scripts that time their own work: `performance.now()` is the ms since
the run began, with the host clock's precision. The engine reads no clock of its own, so
it is the time the host gave it: it moves between fuel slices and at host calls, not
within one slice ([determinism](determinism.md)).

```js live
console.log(typeof Intl, typeof setTimeout, typeof atob, typeof queueMicrotask);
try {
  await import("./tools.js");
} catch (e) {
  console.log(String(e));
}
console.log(eval("typeof globalThis"), (1234.5).toLocaleString());
```
<!-- gen:run -->
```text
undefined undefined function function
ReferenceError: could not load module './tools.js'
object 1234.5
```
<!-- /gen -->

## The builtins

Everything else of the standard library is there, including recent additions:

- the fundamentals: `Object`, `Function`, `Symbol`, `Error` and its subclasses (with
  `Error.isError`), `Proxy`, `Reflect`, `globalThis`;
- numbers and text: `Number`, `Math` (with `sumPrecise` and `f16round`), `BigInt`,
  `String`, `RegExp` with named groups, lookbehind, the `d`, `s`, `u` and `v` flags,
  Unicode property escapes and `RegExp.escape`;
- collections: `Array` (with `toSorted`, `with` and the other change-by-copy methods),
  typed arrays including `Float16Array`, `ArrayBuffer` (resizable, transferable and
  immutable), `DataView`, `Map` and `Set` (with the set operations and `getOrInsert`),
  `WeakMap`, `WeakSet`, `WeakRef`, `FinalizationRegistry`, `Object.groupBy` and
  `Map.groupBy`;
- control: `Promise` with its combinators, `withResolvers` and `try`, generators, async
  functions and async generators, the `Iterator` helpers (`map`, `filter`, `take`,
  `Iterator.concat`, `Iterator.zip`, ...), `Array.fromAsync`;
- data: `JSON` (with `rawJSON` and source access in revivers), `Date`,
  `Uint8Array.fromBase64`, `toBase64` and the hex methods, the URI functions;
- resource management: `using` and `await using`, `DisposableStack` and
  `AsyncDisposableStack`;
- classes with private fields and methods, static blocks, and decorators.

```js live
const words = ["fuel", "frames", "arena", "image", "fuel"];
const byLength = Map.groupBy(new Set(words), (w) => w.length);
console.log([...byLength.keys()].toSorted().join(" "));
console.log(/(?<word>a\w+)/v.exec("the arena").groups.word, "image".at(-1));
const it = Iterator.from(words).filter((w) => w.startsWith("f")).map((w) => w.toUpperCase());
console.log(it.toArray().join(" "));
{
  using _ = { [Symbol.dispose]() { console.log("disposed at the end of the block"); } };
  console.log("in the block");
}
```
<!-- gen:run -->
```text
4 5 6
arena e
FUEL FRAMES FUEL
in the block
disposed at the end of the block
```
<!-- /gen -->

Where the specification leaves room, builtins and their error messages follow QuickJS,
because models read those messages and the tests compare them. [Status](status.md)
gives the conformance figures.

## Frozen builtins

A host can make a sandbox with **frozen builtins** (`frozenBuiltins` in the [JavaScript
API](js-api.md#creating-a-sandbox)). The builtin objects (prototypes, constructors,
`Math`, `JSON`, ...) then behave as frozen: writing to them throws a `TypeError`, and
`Object.isFrozen(Array.prototype)` is true. Assigning over an inherited builtin property,
as in `obj.toString = f` or `this.name = "MyError"` in an `Error` subclass, defines an
own property instead of failing, as after a "lockdown" in hardened JavaScript.
`globalThis` itself stays ordinary, so a script can still add globals.

```js
Array.prototype.sum = function () {};   // TypeError: the builtins are frozen
class MyError extends Error {
  constructor(m) { super(m); this.name = "MyError"; }   // fine: an own property
}
```

Frozen builtins protect the host's helpers from a script that patches a prototype. They
also keep every run [snapshottable](snapshots.md): a snapshot names the builtins instead
of storing them, so it refuses a run that changed one, and with frozen builtins the
script fails at the write instead. The mode is fixed when the sandbox is created.

## Where to look

- [`builtins/`](../../builtins/): the builtins, written in a strict subset of
  TypeScript ([builtins](builtins.md)).
- [`crates/djs-core/src/compiler/`](../../crates/djs-core/src/compiler/): the compiler,
  including what it rejects.
- [`tests/test262/expected-failures.txt`](../../tests/test262/expected-failures.txt):
  the test262 tests djs fails, with reasons.

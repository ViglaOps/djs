# Builtins

A codemode script spends most of its time in the standard library: `Array.prototype.map`,
`JSON.stringify`, `Promise.all`. In djs almost none of it is hand-written Rust. The
builtins are written in a small subset of TypeScript and compiled by djs-bgen, mostly to
bytecode and, for a few hot ones, to Rust. [The language](language.md#the-builtins)
lists what a script can use.

> **In short.** Hand-written Rust never calls back into JavaScript: it provides only
> *leaf intrinsics*, which cannot run user code. Every builtin that may run user code is
> written in a TypeScript subset. djs-bgen compiles each one to bytecode, which runs at
> build time to make the base image, or to Rust that keeps its state in the arena
> (`@native`, `@rust`). A few have a hand-written fast entry (`@fast`).

## The leaf rule

Almost any builtin can run user code. `[1, 2, 3].map(f)` calls `f`, but even
`Array.prototype.includes` reads `length` and the elements through `Get`, which calls
getters, and converts `fromIndex` with `ToIntegerOrInfinity`, which may call `valueOf`.
Proxies make every property read a possible call.

A conventional engine writes such a builtin in C or Rust and calls the interpreter
recursively when it reaches user code. djs cannot: a script must be able to stop after
any instruction, including one inside a `map` callback ([suspend
anywhere](goals.md#suspend-anywhere)), and when it stops, all of its state must be in the
arena ([persistence](goals.md#persistence)). A Rust function halfway through its loop
has state on the Rust stack, which cannot be saved. So:

> **The leaf rule.** Hand-written Rust never calls back into JS. It is limited to leaf
> intrinsics (`%ArrayPush`, `%StringIndexOf`, `%DefineOwnPropertyFromRecord`, ...),
> which never run user code. Every builtin that may run user code is written in the
> builtin language.

## The builtin language

The builtins live in [`builtins/`](../../builtins/): about a thousand functions, of which
<!--n builtins/all-->458<!--/n--> are installed as builtins and the rest are the spec's
abstract operations and helpers. A builtin does the conversions and checks in spec order,
where user code can run, and hands the work to leaf intrinsics. Here is
`Array.prototype.includes` from [`builtins/array.ts`](../../builtins/array.ts):

```ts
/**
 * Array.prototype.includes ( searchElement [ , fromIndex ] ), 23.1.3.16.
 * @builtin Array.prototype.includes
 * @fast
 */
function ArrayPrototypeIncludes(this: Value, searchElement: Value, fromIndex?: Value): boolean {
  const o: Obj = ToObject(this);
  const len: f64 = LengthOfArrayLike(o);
  if (len === 0) {
    return false;
  }
  let n: f64 = ToIntegerOrInfinity(fromIndex);
  if (n < 0) {
    n = len + n;
    if (n < 0) {
      n = 0;
    }
  }
  const found: f64 = ArraySearchDense(o, searchElement, n, len, 2);
  if (found !== -2) {
    return found !== -1;
  }
  for (let k: f64 = n; k < len; k++) {
    if (SameValueZero(Get(o, k), searchElement)) {
      return true;
    }
  }
  return false;
}
```

`LengthOfArrayLike`, `ToIntegerOrInfinity` and `Get` may run user code.
`ArraySearchDense` is a leaf: it searches the array's dense storage in one go, and
returns `-2` when it cannot answer (a hole, an accessor, an object that is not an Array),
so the spec loop below handles the general case.

The subset is small on purpose:

- Only top-level functions with explicit types: `Value`, `Obj`, `Fn`, `Str`, `Sym`,
  `boolean`, and the numbers `i32`, `u32` and `f64`. Numeric types never mix
  implicitly, so every backend computes the same results.
- Statements are declarations, assignments, `if`, loops, `try` and `throw`. Conditions
  are booleans: there is no truthiness.
- No property access, object or array literals, closures, `new`, classes, `switch`,
  `typeof` or generators. `o.x` is `Get(o, "x")`, user functions are called through
  `Call(f, thisArg, ...)`, and state kept between calls lives in records whose fields an
  `enum` names. What is awkward without these gets a new intrinsic.

The intrinsics are declared in
[`builtins/intrinsics.d.ts`](../../builtins/intrinsics.d.ts), each tagged `@leaf` (never
runs user code) or `@reentrant` (may call one user function whose result completes the
operation, as `Get` calls a getter): <!--n intrinsics/leaf-->297<!--/n--> leaves and
<!--n intrinsics/reentrant-->30<!--/n--> reentrant ones. Builtins tagged `@intrinsic` join
them, so that the interpreter and other builtins can call them as `%Name(...)`; the
[intrinsics reference](ref-intrinsics.md) lists them all.

A call of a reentrant intrinsic or of a reentrant builtin is a **resume point**, where
the builtin may stop and resume later. djs-bgen lists every one in
[`builtins/gen/resume-points.txt`](../../builtins/gen/resume-points.txt), which is checked
in, so a review shows when a builtin starts calling user code.

djs-bgen is a Rust crate without dependencies, with its own parser and type checker for
the subset, so regenerating the builtins needs only cargo. Editors type-check the same
files with plain `tsc`.

> **Trade-off.** A TypeScript subset over hand-written Rust builtins. Every builtin stays
> resumable, since its state lives in frames in the arena, and it reads like the spec it
> implements. The cost: a compiler to maintain, a style without property syntax or
> closures, and builtins that run as interpreted bytecode unless compiled to Rust.

## Three backends, one implementation each

djs-bgen compiles each builtin one way: to bytecode by default, to a Rust state machine
when it is tagged `@native`, and to straight-line Rust when it is tagged `@rust`. A
builtin compiled to Rust has no bytecode body: the prelude keeps an empty function for it,
so that its function object, `name` and `length` exist, and calling it runs the Rust.

### Bytecode: the prelude

For bytecode, djs-bgen erases the types and writes
[`builtins/gen/prelude.js`](../../builtins/gen/prelude.js): plain JavaScript with
`%Name(...)` intrinsic calls and an installation call per builtin (`%InstallMethod`,
`%InstallConstructor`, ...). djs compiles it in *privileged mode*, the only mode in which
`%Name(...)` compiles, to `call_intrinsic`:

<!-- gen:ops call_intrinsic -->
| opcode | byte | immediates | size | pop → push | cost | description |
| --- | ---: | --- | ---: | --- | --- | --- |
| `call_intrinsic` | 157 | Intrinsic, Argc | 5 | imm1 → 1 | Call | `a1 .. an -> r`: privileged code only. |
<!-- /gen -->

Privileged functions reach each other through one table of the realm (`get_builtin`)
instead of captured variables, and djs-bgen inlines the shortest internal helpers into
their callers, which saves a frame per call; neither shows in stack traces. The prelude
runs once, at build time: the realm with every builtin installed becomes the [base
image](images.md#the-base-image), and every VM starts as a copy of it, so no VM ever
compiles the prelude.

### Rust: `@native` state machines

A builtin tagged `@native` becomes a Rust state machine in
[`crates/djs-core/src/builtins/gen/natives.rs`](../../crates/djs-core/src/builtins/gen/natives.rs).
There are <!--n builtins/native-->8<!--/n-->: `Array.prototype.push`, `sort` and its
comparison loop, and the five functions of `JSON.stringify`'s serializer. djs-bgen splits
the function into basic blocks, each one arm of a `match` on the state; a resume point
ends a block. Here is the loop of `push` for several items, whose source is
`for (let i = 0; i < argCount; i++) { Set(o, len, Get(items, i)); len++; }`:

<!-- gen:excerpt crates/djs-core/src/builtins/gen/natives.rs "fn native_ArrayPrototypePush(" "7 => {" 18 -->
[`crates/djs-core/src/builtins/gen/natives.rs`](../../crates/djs-core/src/builtins/gen/natives.rs#L95-L112), lines 95–112:

```rust
7 => {
    if (l4f < l2f) { st = 8; continue; } else { st = 10; continue; }
}
8 => {
    // resume point: Set
    match { let a0 = ex.n_slot(0); let a1 = ex.n_slot(1); let a2 = { let a0 = ex.n_slot(4); ex.n_rest_get(0, a0) }; ex.n_set(&[a0, a1, a2], 11) }? { Flow::Inline => { st = 11; continue } Flow::Leave(s) => return Ok(s) }
}
9 => {
    let rv = (l4f + 1.0_f64); l4f = rv; ex.n_set_slot(4, num(rv));
    if ex.n_backedge(7) { return Ok(None); } st = 7; continue;
}
10 => {
    // resume point: Set
    match { let a0 = ex.n_slot(0); let a1 = ex.n_str("length")?; let a2 = ex.n_slot(1); ex.n_set(&[a0, a1, a2], 12) }? { Flow::Inline => { st = 12; continue } Flow::Leave(s) => return Ok(s) }
}
11 => {
    ex.n_result();
    let rv = (l1f + 1.0_f64); l1f = rv; ex.n_set_slot(1, num(rv));
```
<!-- /gen -->

A native builtin runs in a **native frame**: an ordinary frame in the arena with a header
bit set, its state in place of the program counter and its locals in the frame's slots.
A typed local such as `i` (`l4f`) also lives in a Rust variable, but every write goes to
the slot too, so the frame always holds the whole state. On an Array, `Set` completes
inline (`Flow::Inline`). When a call needs a JavaScript frame (a setter, a proxy trap),
the native writes the callee's frame and returns to the interpreter (`Flow::Leave`),
which runs it and re-enters the state machine at the resume state. A back-edge
(`n_backedge`) charges 4 fuel and is a safepoint, so a native loop over a million
elements can stop and be saved in the middle, like bytecode ([fuel](limits.md#fuel)).

An allocation inside a state arm never collects; it sets a pending flag, and the
collector runs at state transitions, where every value the builtin holds is in a frame
slot.

The callback loops of `forEach`, `map`, `filter`, `reduce` and their like stay bytecode.
Their dense part is one intrinsic, `%EachDense`: it enters the callback's frame once and,
on each return, completes the step (store, test, accumulate) and enters the same frame
again for the next element. `sort`'s comparisons run the same way. No builtin frame runs
per element, and the spec loop takes over at the first hole, proxy or other kind of
object.

### Rust: `@rust` straight-line builtins

Most hot builtins never loop over user code: `s.trim()`, `Math.floor(x)`,
`s.slice(a, b)`. They meet user code only while converting an argument or reading one of
its properties. A builtin tagged `@rust` is compiled to one plain Rust function in
[`crates/djs-core/src/builtins/gen/leaves.rs`](../../crates/djs-core/src/builtins/gen/leaves.rs)
that runs with no frame. djs-bgen refuses one with a loop, a `try`, a rest parameter or a
call that could run user code anywhere but at its *conversion sites*: `ToPrimitive` of an
object and `Get`.

At a site the Rust stops and asks: the interpreter runs the operation as bytecode in a
frame of its own, puts the result in the site's slot, and calls the builtin again, which
this time takes the value from the slot. Everything before a site only computes, so
running it again changes nothing. While the operation runs, a stack trace shows the
builtin as `(native)`:

```js live
try {
  "abc".startsWith({ get [Symbol.match]() { throw new Error("from the getter"); } });
} catch (e) {
  console.log(e.message);
}
console.log(Math.floor({ valueOf() { console.log("valueOf ran"); return 4.5; } }));
console.log(String.prototype.trim.call({ toString() { return null; } }));
```
<!-- gen:run -->
```text
from the getter
valueOf ran
4
null
```
<!-- /gen -->

## `@fast`: entries for everyday calls

Some hot builtins rarely meet user code but loop over their arguments:
`"a,b".split(",")`, `xs.indexOf(3)`, `xs.push(v)`, `m.get(k)`. For them, entering a frame
and running `ToObject` and `LengthOfArrayLike` costs more than the work. A builtin tagged
`@fast` has a hand-written Rust entry of the same name in
[`crates/djs-core/src/builtins/fast.rs`](../../crates/djs-core/src/builtins/fast.rs),
<!--n builtins/fast-->50<!--/n--> in all. A call runs the entry first, which either
returns the result or *declines*, and then the builtin runs as usual. An entry answers
only when nothing observable can happen: primitive arguments, dense arrays of plain data,
no proxies. Every case that would throw declines, so errors always come from the builtin.
Getters such as `map.size` have entries too, and constructors can answer `new Map()` or
`new Array(n)` when `new.target` is the constructor itself. The interpreter finds the
most called ones without a property lookup ([the known
builtins](interpreter.md#making-it-fast)).

Here the array has a getter at index 1, so `includes` can use neither its entry nor its
dense leaf and runs the getter from its spec loop, and the `map` callback's stack trace
shows the builtin's frame:

```js live
const arr = [1, 2, 3];
Object.defineProperty(arr, 1, { get() { console.log("getter ran"); return 2; } });
console.log(arr.includes(2));
const doubled = [1, 2, 3].map((x) => {
  if (x === 2) console.log(new Error("in the callback").stack.trimEnd());
  return x * 2;
});
console.log(doubled);
```
<!-- gen:run -->
```text
getter ran
true
    at <anonymous> (example.js:5:37)
    at map (native)
    at <eval> (example.js:4:30)
[2,4,6]
```
<!-- /gen -->

> **Trade-off.** Hand-written entries over a faster generic path. An entry does in a few
> Rust instructions what the builtin does in dozens of steps. The cost: it duplicates
> its builtin's logic for the cases it accepts, and only tests (against QuickJS,
> including every decline) keep the two in step. Where a builtin fits `@rust`,
> generating it removes the duplicate.

## Which builtins run as Rust

Rust is several times the size of the same builtin as bytecode, in every wasm module,
and module size is part of startup ([fast startup in
wasm](goals.md#fast-startup-in-wasm)). A `@rust` builtin costs about fifty bytes of
gzipped module, so the hot ones that fit are generated (the one-argument `Math`
functions, `trim`, `slice`, `indexOf`, `startsWith`, `toFixed`, `parseInt` and a few
dozen more). A `@native` state machine or a `@fast` entry is larger and stays only where
a benchmark shows it pays for its bytes; `scripts/native-sizes.sh` prints each one's
size. On the benchmark workloads, forEach callbacks run
<!--n native/foreach-x .1-->2.1<!--/n--> and array methods
<!--n native/arrays-x .1-->3.7<!--/n--> times as fast as with every builtin as bytecode.

Each builtin has one implementation, with no bytecode twin of its Rust. The TypeScript
of every builtin, the ones compiled to Rust included, also runs in QuickJS in djs-bgen's
own test, against QuickJS's native builtins; the generated Rust is checked by the
differential corpus and test262.

## The builtin registry

Offsets and intrinsic ids change from build to build, so snapshots and tools such as the
heap report name builtins by a path in the spec's style: `Array.prototype.map`,
`get Map.prototype.size`, `%ArrayIteratorPrototype%`, `%prelude:SameValueZero%` for a
helper no property reaches. A new builtin gets the first path a breadth-first walk from
`globalThis` finds. The table is committed as
[`tests/builtins/registry.tsv`](../../tests/builtins/registry.tsv), so a change that adds
or removes a builtin shows in review; `scripts/registry-update.sh` updates it, and tests
fail when a builtin has no entry or an entry does not resolve.

## Frozen builtins

A host can ask for builtins that a script cannot change: `frozen_builtins` in
[`VmOptions`](../../crates/djs-core/src/vm/mod.rs), `frozenBuiltins` in the
[Sandbox](js-api.md#creating-a-sandbox), flag 1 of `vm_new` in wasm ([the
language](language.md#frozen-builtins) shows what a script sees). A lockdown at startup,
which walks and freezes every builtin, would turn hundreds of compact objects into
dictionaries and take milliseconds per VM. djs freezes nothing. Every VM's builtins lie
in the [builtin prefix](gc.md#the-builtin-prefix) of its arena, below a known offset, and
with the option on the property operations treat every object below it as frozen: not
extensible, every property non-writable and non-configurable. The global object lies
above the prefix, so scripts can still define globals. With the option off, the offset
is 0, and the check costs one compare per property write.

A frozen prototype chain has the *override mistake*: an inherited read-only property
stops an assignment to another object, so `o.toString = f` on a plain object would
throw. Like Node's `--frozen-intrinsics`, the option defines an own property on the
receiver instead. That deviates from the spec, which is why the mode is opt-in.

A [snapshot](snapshots.md) names the builtins a run refers to instead of copying them,
which is only right if the run left them as the base has them. A snapshot of a run that
wrote into the prefix is refused; with frozen builtins such a write fails where the
script makes it.

## Where to look

- [`builtins/`](../../builtins/): the builtins;
  [`builtins/intrinsics.d.ts`](../../builtins/intrinsics.d.ts): the types and intrinsic
  declarations ([reference](ref-intrinsics.md)).
- [`crates/djs-bgen/`](../../crates/djs-bgen/): the parser, checker, resume-point
  analysis ([`crates/djs-bgen/src/analysis.rs`](../../crates/djs-bgen/src/analysis.rs))
  and the three emitters
  ([`crates/djs-bgen/src/emit_js.rs`](../../crates/djs-bgen/src/emit_js.rs),
  [`crates/djs-bgen/src/emit_rust.rs`](../../crates/djs-bgen/src/emit_rust.rs),
  [`crates/djs-bgen/src/emit_leaf.rs`](../../crates/djs-bgen/src/emit_leaf.rs)).
- [`builtins/gen/`](../../builtins/gen/): the generated preludes (with and without the
  embed-only builtins) and the resume-point report;
  [`crates/djs-core/src/builtins/gen/natives.rs`](../../crates/djs-core/src/builtins/gen/natives.rs)
  and [`crates/djs-core/src/builtins/gen/leaves.rs`](../../crates/djs-core/src/builtins/gen/leaves.rs):
  the generated Rust, the latter called by `own_call` in
  [`crates/djs-core/src/interp/run/fastpath.rs`](../../crates/djs-core/src/interp/run/fastpath.rs).
- [`crates/djs-core/src/interp/run/native.rs`](../../crates/djs-core/src/interp/run/native.rs):
  native frames, their fuel and their safepoints.
- [`crates/djs-core/src/builtins/fast.rs`](../../crates/djs-core/src/builtins/fast.rs):
  the `@fast` entries;
  [`crates/djs-core/src/builtins/dense.rs`](../../crates/djs-core/src/builtins/dense.rs):
  the dense leaves;
  [`crates/djs-core/src/interp/run/each.rs`](../../crates/djs-core/src/interp/run/each.rs):
  `%EachDense`.
- [`crates/djs-core/src/heap/frozen.rs`](../../crates/djs-core/src/heap/frozen.rs): the
  frozen-builtins check; the override fix is in `ordinary_set`
  ([`crates/djs-core/src/interp/run/intrinsics.rs`](../../crates/djs-core/src/interp/run/intrinsics.rs)).
- [`crates/djs-core/src/vm/registry.rs`](../../crates/djs-core/src/vm/registry.rs): the
  builtin registry.

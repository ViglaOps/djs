# Interpreter

The interpreter runs the bytecode [the compiler](compiler.md) writes. To
[suspend anywhere](goals.md#suspend-anywhere), execution must be able to stop between any
two instructions and continue later. An interpreter that calls itself recursively for
every JavaScript call keeps part of the program's state on the Rust stack, where no image
can reach it. djs's interpreter never recurses.

> **In short.** The interpreter is one loop. A JavaScript call writes a frame record onto
> a value stack in the arena and continues the loop. An instruction that needs user code
> (a getter, `valueOf`, an iterator) pushes a frame with a *continuation* that says what
> to do with the result, and finishes. The Rust stack stays flat, and the arena alone
> describes where execution is.

## One loop

In outline, `run` is this:

```text
loop {
    if fuel <= 0 { save the registers to the arena; return OutOfFuel }
    decode the instruction at pc; charge its fuel; execute it
}
```

The registers are a few indexes: `bp` and `hp` (the current frame's base and header) and
`sp` (the top) into the value stack, and `pc` into the current function's bytecode.
Whenever `run` returns, they are written into the `Interp` cell, next to the rest of the
run's state: the host call the VM is parked on, the job queue's head, the result of the
last call, the fuel debt.

<!-- gen:cell Interp -->
![The Interp cell](gen/cell-Interp.svg)

<!-- /gen -->

What makes `run` return and how the host continues is in
[suspension](suspension.md#what-a-stop-looks-like).

## Frames on the value stack

The value stack is a growable array of values in the arena (`Roots::STACK`), addressed
by index, so growing it moves nothing the interpreter holds. A call frame is a stretch
of it:

```text
bp      callee            the function object
bp+1    this
bp+2    arg0 .. arg(n-1)  n = max(argc, declared parameters), padded with undefined
hp      prev_bp           int32
hp+1    prev_hp           int32
hp+2    ret_pc            int32: the caller's pc to resume
hp+3    argc              int32: actual argument count
hp+4    flags             int32: continuation | native bit
hp+5    new_target        Value: undefined for a call
lp      locals            lp = hp + 6, filled with undefined
sb      operand stack     sb = lp + locals
```

A call instruction finds the callee, `this` and the arguments on the operand stack in
this order, so they become the new frame's first slots without copying. The call writes
the six header words, fills the locals with `undefined`, and jumps to the callee's first
instruction. A return reads the header, puts the result where the continuation says, and
restores the caller's registers.

Every header word is an ordinary value, so the collector traces the stack as a plain
array and an image needs no frame serializer. A frame holds no pointer into another
frame either, because closures capture boxes instead of stack slots
([the compiler](compiler.md#names-are-resolved-after-parsing)). So a generator or an
async function can park its frame by copying its slice of the stack into a heap object
and resume it later at any depth
([generators and async functions](suspension.md#generators-and-async-functions)).

```js live
function depth(n) { return n === 0 ? 0 : 1 + depth(n - 1); }
console.log(depth(10000));
```
<!-- gen:run -->
```text
10000
```
<!-- /gen -->

Ten thousand nested JavaScript calls use ten thousand frames in the arena and one Rust
stack frame. The limit is the size of the value stack, 2²⁰ slots by default; beyond it a
call throws `RangeError: Maximum call stack size exceeded`
([limits](limits.md#stack-depth)).

> **Trade-off.** A stackless interpreter over a recursive one. A recursive interpreter
> gets its frames for free from the native stack and can call JavaScript from anywhere in
> Rust. djs pays a few stores per call to write the frame into the arena and gives up
> calling JavaScript from Rust. In return, every instruction boundary is a complete,
> copyable state, so suspension, images and fuel limits cost nothing extra.

## What a call does

Every call instruction ends in one routine that dispatches on the callee:

| callee | what happens |
| --- | --- |
| a closure of bytecode | a frame is pushed and the loop continues at its first instruction |
| a builtin with a `@fast` entry | the entry runs in Rust and either completes the call or declines, and the call goes on as below |
| a `@rust` builtin | its generated Rust function runs without a frame; at a conversion site it has the interpreter run `ToPrimitive` or `Get` in a frame and is called again ([builtins](builtins.md#rust-rust-straight-line-builtins)) |
| a `@native` builtin | a **native frame** is pushed: a Rust state machine runs in it |
| a bound function or a Proxy | the frame is rewritten (the target, the bound `this` and arguments, or the trap) and dispatched again |
| a builtin closure | the frame is rewritten to call the builtin it names, with its data as `this` |
| a host function | the call is recorded in the heap for the host |

Most builtins are ordinary closures, bytecode compiled from TypeScript and installed in
the base image ([builtins](builtins.md)), so calling `Array.prototype.map` is the same
frame push as calling a script's own function. Their bytecode reaches Rust through
`call_intrinsic`, an instruction only privileged code can contain, which runs a leaf
operation that never runs user code, or pushes a frame where it must. Builtin closures
cover the small functions the specification creates on the fly, such as a promise's
resolving functions: an object that names a builtin and holds one data value.

A **native frame** is the same record with a bit set in its flags, a state number where
a bytecode frame keeps its `pc`, and the builtin's locals in the frame's slots. When
`sort` calls its comparator, it writes the callee's frame on top of its own, saves the
state to resume at, and returns to the loop, which runs the comparator like any closure.
A native builtin in the middle of its loop is therefore as suspendable as bytecode.
[Builtins](builtins.md#rust-native-state-machines) shows the generated code.

A **host function** never runs inside the loop. A synchronous one parks the VM: the
call copies its arguments into a pending-call cell, sets `pc` past the call, and `run`
returns to the host, which later resolves the call with a value that lands where a return
value would. An asynchronous one returns a new promise at once and the run goes on.
[Host calls](suspension.md#host-calls) describes both from the host's side.

## Instructions that call user code

Many instructions can run user code: `get_field` on a getter, `+` on an object with
`valueOf`, `for-of` on a user iterator, `instanceof` with `Symbol.hasInstance`, anything
on a Proxy. In djs **an instruction never resumes in the middle**:

1. It runs its fast path, plain Rust that runs no user code.
2. If user code is needed, it pushes a frame for the callee, with a continuation in the
   frame's flags, and is finished.
3. When that frame returns, the continuation completes the instruction's job.

The continuations:

| continuation | on return |
| --- | --- |
| `PushResult` | push the value on the caller's operand stack (calls, getters) |
| `DiscardResult` | drop it (setters) |
| `ConstructResult` | use it if it is an object, else the frame's `this` (plain functions under `new`; class and builtin constructors return their object themselves and get `PushResult`) |
| `Entry` | the bottom frame of the embedder's call: `run` returns `Done` |
| `Job` | the bottom frame of a promise job: drop it and run the next job |
| `Replace(slot)` | store it in a stack slot of the caller and continue after the instruction |
| `Retry(slot)` | store it in a stack slot and run the same instruction again |
| `RetryCall(slot)` | a `@rust` builtin's conversion: store the result for the builtin and call it again |
| `Each` | a callback of `%EachDense`: complete the loop's step, then enter the same frame again for the next element, or hand the builtin the index its own loop goes on from |

`Retry` is how conversions work. When `+` finds an object operand, it calls the builtin
`%ToPrimitive` on it with `Retry` aimed at the operand's stack slot. When `%ToPrimitive`
returns, the primitive replaces the object and the `+` runs again from the start, on
primitives. The multi-step logic (`Symbol.toPrimitive`, then `valueOf`, then `toString`)
lives in a builtin, where stopping is free, and the interpreter needs no per-instruction
state machines.

```js live
const price = { valueOf() { console.log("valueOf runs"); return 40; } };
const order = { get total() { console.log("getter runs"); return price + 2; } };
console.log(order.total);
```
<!-- gen:run -->
```text
getter runs
valueOf runs
42
```
<!-- /gen -->

Here `get_field total` pushes a frame for the getter with `PushResult`. Inside it, `add`
pushes a frame for `%ToPrimitive` with `Retry`, which calls `valueOf` with `PushResult`.
That is three frames deep, the Rust stack never grew, and the VM could have stopped and
been copied at each of those calls.

> **Trade-off.** Re-entry through frames over per-instruction resume states. An
> instruction could keep a numbered state and pick up in the middle, but every such state
> would have to be saved where an image can see it, and tested at every point it can
> stop. The cost of frames is speed on the slow path: an object operand to `+` takes a
> call into a builtin and a second execution of the instruction. The fast path covers the
> common cases.

## Exceptions

Each function template has a **handler table** of `(start, end, handler, depth)`
entries, innermost first. A throw at `pc` finds the first entry covering `pc`, cuts the
operand stack to `depth`, pushes the exception and jumps to the handler. Without one, the
frame is popped and the search continues in the caller, at the call instruction. An
`Entry` frame without a handler makes `run` return `Threw(value)`.

Errors raised in Rust, such as a TypeError from a property access on `undefined`, take
the same path. A Rust operation returns a fault; the loop turns it into an error object,
with a stack trace read from the frame records and the templates' line tables, and
throws it at the instruction that failed. A frame shows its function's own `name` when
that is a string data property, else the name the compiler gave it. An allocation that
hits the heap cap is a fault too: for instructions that allocate before they change
anything, the loop collects and runs the instruction once more before it gives up
([out of memory](gc.md#out-of-memory)).

`finally` blocks are compiled once and entered with a plain jump. Normal exit,
`return`, `break`, `continue` and a throw all reach the same code after storing their
**completion** in two hidden locals: a kind (0 normal, 1 throw, 2 return, or a number
naming the target of a `break` or `continue`) and a value. The end of the block reads the
kind and goes on past the `try`, rethrows, returns or jumps, through the next `finally`
out if there is one:

```js
let log = [];
try {
  log.push("try");
} finally {
  log.push("finally");
}
return log;
```

<!-- gen:disasm -->
```text
function 0 <anonymous>: params=0 locals=4 stack=3 captures=0
  handler [7, 19) -> 40 depth 0
  handler [3, 49) -> 49 depth 0
    0  async_start loc0 (<state>)
    3  array_from 0
    6  put_loc1 (log)
    7  get_loc1 (log)  ; 3:3
    8  get_method "push" ic0  ; 3:6
   15  push_const8 #0 ("try")
   17  call1  ; 3:11
   18  drop
   19  push0
   20  put_loc2 (<temp>)
   21  get_loc1 (log)  ; 5:3
   22  get_method "push" ic1  ; 5:6
   29  push_const8 #1 ("finally")
   31  call1  ; 5:11
   32  drop
   33  get_loc2 (<temp>)
   34  jump_if_false8 -> 45
   36  get_loc3 (<temp>)
   37  undefined
   38  put_loc3 (<temp>)
   39  throw
   40  put_loc3 (<temp>)
   41  push1
   42  put_loc2 (<temp>)
   43  jump8 -> 21
   45  get_loc1 (log)  ; 7:8
   46  async_return loc0 (<state>)
   49  async_reject loc0 (<state>)
```
<!-- /gen -->

The completion is in locals, so a function stopped inside a `finally` block holds nothing
an image or a snapshot has to interpret. Closing a `for-of` loop's iterator when a jump
or a `return` leaves the loop works the same way.

> **Trade-off.** Handler tables over a stack of catch offsets. QuickJS pushes catch
> offsets onto the value stack and scans for them while unwinding. A table keeps the
> stack plain, so the collector and images never need to know about `try`. The cost is
> a table lookup per frame while unwinding, which only happens on a throw.

## Making it fast

A loop that decodes an instruction, dispatches through a large `match` and returns a
`Result` from every arm spends more time on bookkeeping than on simple instructions. djs
keeps that general path (`step`) for the full semantics and puts a faster loop in front
of it.

**The tier-0 loop** (`run_hot`) keeps `pc`, `sp`, the fuel and the current frame's data
in Rust locals and handles the hottest cases itself: locals, constants, int32 and float
arithmetic, comparisons, jumps, calls of plain closures and returns, inline-cache hits,
dense array elements, `@fast` builtin calls and the builtins' pure leaf intrinsics.
Anything else, and any case it declines (an int overflow, an object operand), goes to
`step_once`, which runs that one instruction on the general path after the locals have
been written back. A few common declined cases (`+` of a string with a primitive,
template literals, `<` of two strings, the instructions of `new`) are finished by one
out-of-line call instead of a full trip through `step`. Nothing the tier-0 loop does
itself can collect or run user code, which is why it may hold the state in locals. It
charges the same fuel and stops at the same safepoints as the general path, so turning it
off changes no result, no fuel count and no image.

**Cheap dispatch.** Every arm shares the fetch, the dispatch and the fuel check, so
that shared path is kept short. An instruction is fetched as one 8-byte word with its
operands. The loop does not compare `pc` with the end of the code: every function's code
is validated when its template is made, so execution cannot run off its end and every
jump lands on an instruction. The register allocation V8 gives this loop is fragile: a
value that stays live across a heap call in any arm makes V8 spill it for every
instruction. So the arms extract their own immediates and reread the opcode after a call,
and every change to the loop is measured in wasm under V8. The loop also returns to the
outer loop at a backward jump every 131,072 units of fuel, because V8 moves wasm code to
its optimizing tier only between calls.

**Inline caches.** Property and global accesses carry a cache slot number (the `ic0` in
the disassembly), and the slots live with the function's template. A slot remembers where
a property was found: a shape and a table index, or a prototype holder validated by an
epoch. A hit is a compare and a load; a stale slot is a miss and is refilled, so caches
never change what a program does. Slots also remember a key that nothing on the chain
has (so `o.missing ?? 1` skips the lookup), an accessor (the getter is called directly,
and a builtin getter such as `map.size` is answered inside the loop), and a string or
number method such as `s.trim` while the builtins are untouched. The collector empties
the slots that hold heap offsets, so a VM restored with warm caches behaves like one with
cold caches.

**Known builtins.** For `Math.floor(x)`, `String(x)`, `Number.isInteger(x)` and a few
other names that loops call, the compiler emits `get_builtin k`, which reads the
function from a table, followed by the ordinary lookup it can fall back to. The table is
valid in a VM made from the base image while the builtins are the base's: the first write
to a builtin, a change to one of these globals, or a global `let`, `const` or `class` of
the same name shortens it for good. From then on, `get_builtin` declines and the general
path rewrites the instruction into a jump to the ordinary lookup. The list is in
[`crates/djs-core/src/interp/known.rs`](../../crates/djs-core/src/interp/known.rs).

**Iteration without result objects.** `for-of` and array destructuring over arrays,
strings, Maps and Sets step the iterator inside the interpreter when `next` is the
original builtin, without allocating `{value, done}` objects (`iter_next`,
`iter_next_loc`). Spreading an array or a Map or Set iterator, and `Array.from` of one,
moves the values in one intrinsic step (`%IteratorFastDrain`).

**Callbacks in one frame.** `map`, `forEach`, `filter` and the other callback loops hand
their dense part to the intrinsic `%EachDense`, which keeps the loop's state below the
callback's frame and pushes that frame once, with the `Each` continuation. When the
callback returns, the loop completes the step and rewrites the same frame for the next
element.

## Where to look

- [`crates/djs-core/src/interp/frame.rs`](../../crates/djs-core/src/interp/frame.rs):
  the frame layout and the continuations.
- [`crates/djs-core/src/interp/run.rs`](../../crates/djs-core/src/interp/run.rs): the
  run loop, `step`, and `call` with its dispatch on the callee.
- [`crates/djs-core/src/interp/run/hot.rs`](../../crates/djs-core/src/interp/run/hot.rs):
  the tier-0 loop; [`run/ic.rs`](../../crates/djs-core/src/interp/run/ic.rs): inline
  caches; [`run/iter.rs`](../../crates/djs-core/src/interp/run/iter.rs): iteration
  without result objects.
- [`crates/djs-core/src/interp/run/native.rs`](../../crates/djs-core/src/interp/run/native.rs):
  native frames; [`run/fastpath.rs`](../../crates/djs-core/src/interp/run/fastpath.rs):
  calls of `@fast` builtins; [`run/each.rs`](../../crates/djs-core/src/interp/run/each.rs):
  `%EachDense`.
- [`crates/djs-core/src/interp/run/stack.rs`](../../crates/djs-core/src/interp/run/stack.rs):
  stack traces and throwing faults.
- [`crates/djs-core/src/bytecode/handlers.rs`](../../crates/djs-core/src/bytecode/handlers.rs):
  the handler table.
- [`crates/djs-core/src/bytecode/ops.rs`](../../crates/djs-core/src/bytecode/ops.rs):
  every instruction's cost and stack effect ([reference](ref-opcodes.md)).

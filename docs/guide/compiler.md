# Compiler

A codemode script is compiled once, run once and thrown away, so the time before its
first instruction runs is latency the user waits for. djs compiles the way QuickJS does
([no syntax tree](goals.md#no-syntax-tree)): a recursive-descent parser writes bytecode
*while* it parses, with no tree in between.

> **In short.** The parser writes stack-machine bytecode as it reads tokens. Every
> ambiguity (arrow heads, destructuring, TypeScript generics) is settled by scanning
> ahead or rewinding the lexer, never by undoing emitted code. Names are resolved in one
> pass after the whole unit is parsed, and each function becomes a template cell in the
> heap.

## The pipeline

```text
source text
  │  lexer: tokens with spans, rescanned on the parser's request
  ▼
parser + emitter: recursive descent, one function state per function
  │  phase-1 bytecode: name placeholders, symbolic labels, scope markers
  ▼  (the whole compilation unit parsed)
resolution, per function, children before parents
  │  local / argument / box / capture / global storage, TDZ checks, hoisting,
  │  peepholes, one linear re-emit, jump fixups, stack depths, line table
  ▼
function template cells in the heap
```

Parsing reads every token once and emits **phase-1 code**, in which a variable is still a
name and a jump target a label. **Resolution** runs when the whole unit has been read,
so it knows every declaration: it decides where each variable lives and writes the final
code. Apart from the atoms and string constants that parsing interns, only that last
step touches the arena; the code under construction, scope trees and fixup lists are
Rust state, dropped when `compile` returns.

Each function becomes a **function template** cell: its bytecode, constants, capture
descriptors, handler table and inline cache slots. Compiled code is part of the heap and
of every image.

<!-- gen:cell FuncTemplate FuncInfo -->
![The FuncTemplate cell](gen/cell-FuncTemplate.svg)

![The FuncInfo cell](gen/cell-FuncInfo.svg)

<!-- /gen -->

The builtins are most of the templates in every heap, and they shape the layout. The
bytecode, capture descriptors and handler table sit inline at the end of the template,
so a call finds its code at a fixed offset. What a builtin never has, child templates
and debug information (the script, the source span for `toString`, the line table,
local names), lives in a separate `FuncInfo` cell: a builtin costs 48 bytes plus its
code.

The functions of one compilation unit share one constant pool, so a string or number
that many of them use is stored once. The top level gets a pool of its own, since its
constants need not live as long as the functions it creates. Indexes are handed out in
emit order, so the short `push_const8` form covers the first 256 constants. When the
base image is built, the entries no live template uses are dropped, keeping the order,
so every index only gets smaller and the code is patched in place.

## Emitting while parsing

Expressions are parsed by precedence climbing, and each operator is emitted after its
operands, the order a stack machine wants:

```js
const price = 12, qty = 3, discount = 5;
return price * qty - discount;
```

<!-- gen:disasm -->
```text
function 0 <anonymous>: params=0 locals=4 stack=2 captures=0
  handler [3, 19) -> 19 depth 0
    0  async_start loc0 (<state>)
    3  push_i8 12
    5  put_loc1 (price)
    6  push3
    7  put_loc2 (qty)
    8  push_i8 5
   10  put_loc3 (discount)
   11  get_loc1 (price)  ; 2:8
   12  get_loc2 (qty)  ; 2:16
   13  mul  ; 2:14
   14  get_loc3 (discount)  ; 2:22
   15  sub  ; 2:20
   16  async_return loc0 (<state>)
   19  async_reject loc0 (<state>)
```
<!-- /gen -->

A codemode body is an async function, hence `async_start` and `async_return`; the
`handler` line is the region that turns an exception into a rejected promise. The
[opcode reference](ref-opcodes.md) lists every instruction; this page uses these:

<!-- gen:ops get_loc put_loc mul sub new_box get_box put_box get_cap_chk fclosure -->
| opcode | byte | immediates | size | pop → push | cost | description |
| --- | ---: | --- | ---: | --- | --- | --- |
| `get_loc` | 39 | Loc | 3 | 0 → 1 | Basic | `-> v` |
| `put_loc` | 40 | Loc | 3 | 1 → 0 | Basic | `v ->` |
| `mul` | 123 | – | 1 | 2 → 1 | Basic | `a b -> a * b` |
| `sub` | 122 | – | 1 | 2 → 1 | Basic | `a b -> a - b` |
| `new_box` | 57 | Loc | 3 | 0 → 0 | Alloc | `loc = new Box(uninitialized)` |
| `get_box` | 51 | Loc | 3 | 0 → 1 | Basic | `-> v`: the value of the Box in local `loc`. |
| `put_box` | 52 | Loc | 3 | 1 → 0 | Basic | `v ->` |
| `get_cap_chk` | 63 | Cap | 3 | 0 → 1 | Basic | `-> v` with a TDZ check. |
| `fclosure` | 13 | Child | 5 | 0 → 1 | Alloc | `-> function`: create a closure of child template `child`. |
<!-- /gen -->

## Ambiguity without backtracking

JavaScript's grammar often says what a token starts only much later: `(a, b)` may be a
parenthesized expression or an arrow's parameters, `[a, b]` an array literal or a
destructuring target. A parser that builds a tree can parse a "cover" form and
reinterpret it; a parser that emits as it goes has already committed to bytecode. So in
djs **speculation never emits bytecode**: every ambiguity is decided before anything is
emitted for it.

- **Token scans.** For `(`, a scan on a copy of the lexer skips the balanced parentheses
  and checks for `=>`. It bails out at the first token that cannot be in a parameter
  list, so `(a + b) * c` costs a token or two. For `[` and `{`, a scan checks whether
  the matching closer is followed by `=`, and remembers the answer for every nested
  bracket it passed, so a large data literal is scanned once, not once per nesting
  level.
- **Rewinding the lexer.** A checkpoint is the lexer state plus the current token.
  TypeScript's `f<T>(x)` versus `f < T > (x)` is decided by skipping a type argument
  list speculatively and looking at what follows; if it was not one, the lexer is put
  back. Nothing else changed, so nothing else needs restoring.
- **Deferred patterns.** In `let [a, b] = pair`, the pattern comes before its value, but
  its code must run after. The parser skips the pattern with a bracket scan, parses and
  emits the value, rewinds the lexer to the pattern and emits it, then jumps forward
  past the value again.

Emitted code is rewritten in one place, assignment: `a.b.c = v` has already emitted
`get_field c` when the parser sees `=`, so it turns that last instruction into the
matching store.

> **Trade-off.** Lexer-only speculation over checkpoints that truncate emitted code.
> Rolling back to a saved point would let the parser guess and retry, but every piece
> of compiler state (child functions, captures, handler entries, line entries) would
> have to be in the checkpoint, and forgetting one is a bug that shows only on unusual
> input. The cost: some constructs are scanned twice, once to decide and once to parse.

## Names are resolved after parsing

When the parser meets an identifier, it often cannot know what it refers to: `x` in an
inner function may be a `var` its parent declares further down, a `let` still in its
temporal dead zone, or a global. So it emits a placeholder and records the name and
scope. After the whole unit is parsed, resolution walks the functions in reverse
creation order, children before parents, and decides each name's storage:

| binding | storage |
| --- | --- |
| captured by an inner function | a local slot holding a heap **box** (`get_box`/`put_box`) |
| a parameter, not captured | its argument slot (`get_arg`) |
| any other local | a local slot (`get_loc`) |
| not found in any enclosing function | a global lookup (`get_global`) |

Then it re-emits the function's code in one linear pass: it replaces placeholders, drops
scope markers, inserts TDZ checks only where a read might come before the declaration
has run, patches jumps and computes the maximum stack depth.

A captured variable lives in a box from the moment its scope is entered, so a closure
holds the box, never a pointer into its parent's frame:

```js
let count = 0;
const bump = () => { count++; };
bump(); bump();
return count;
```

<!-- gen:disasm -->
```text
function 0 <anonymous>: params=0 locals=3 stack=2 captures=0
  handler [3, 29) -> 29 depth 0
    0  async_start loc0 (<state>)
    3  new_box loc1 (count)
    6  push0
    7  put_box loc1 (count)
   10  fclosure child0
   15  set_loc2 (bump)  ; 3:1
   16  undefined
   17  call0  ; 3:5
   18  drop
   19  get_loc2 (bump)  ; 3:9
   20  undefined
   21  call0  ; 3:13
   22  drop
   23  get_box loc1 (count)  ; 4:8
   26  async_return loc0 (<state>)
   29  async_reject loc0 (<state>)
function 0.0 bump: params=0 locals=0 stack=1 captures=1
    0  get_cap_chk cap0 (count)  ; 2:22
    3  inc  ; 2:27
    4  put_cap_chk cap0 (count)  ; 2:22
    7  return_undef
```
<!-- /gen -->

`count` is captured, so the body keeps it in a box, and `fclosure` copies the box
reference into the closure, where `bump` reaches it as capture 0. Through a capture the
TDZ check stays (`get_cap_chk`), because a closure can run before the declaration it
captures; in the body the read comes after the declaration, so resolution dropped it.
`bump` is not captured, so it stays a plain local, and its store and load became one
`set_loc`.

> **Trade-off.** Boxes for every captured binding over closing over the stack. QuickJS's
> closures point into the frame until it returns, then copy the variables out. djs pays
> an allocation per captured binding per scope entry instead. In return no closure
> points into a frame, so a frame can be suspended, copied into a generator object or
> written into an image as plain values ([the interpreter](interpreter.md)), and each
> loop iteration's `let` binding simply gets a new box.

## TypeScript in the same pass

TypeScript is a compile flag. With it on, the parser calls a **type skipper** wherever a
type may appear, which consumes the type without emitting anything; constructs with
run-time meaning (enums, namespaces, parameter properties) compile straight to bytecode.
[TypeScript](typescript.md) says what is erased and what runs.

## The bytecode

The bytecode is stack-based, with variable-length instructions: a `u8` opcode followed
by little-endian immediates (local slots, atom ids, constant indexes, relative jump
offsets). The instruction set is declared once, in the `ops!` table in
`bytecode/ops.rs`, with each instruction's immediates, stack effect, fuel cost and flags.
The emitter, decoder, disassembler, stack-depth checker, the opcode hash images are
checked against and the [opcode reference](ref-opcodes.md) are generated from it.

There are no general superinstructions, only a few layout changes and peepholes:

- loops are **rotated**: the condition is tested at the bottom, so an iteration costs
  one conditional jump;
- `i++` as a statement on a plain local becomes `inc_loc`;
- jumps to jumps are threaded, `not` before a conditional jump flips the jump, and a
  store followed by a load of the same local becomes `set_loc`.

The final code is then made **short**. Most operands are small (locals and constant
indexes below 256, calls with up to three arguments, jumps of a few dozen bytes), so the
most frequent instructions have short forms that the emitter picks when the operand
fits. `get_loc2` has the operand in its opcode, `get_loc8 12` a one-byte operand,
`call_intrinsic8` takes its argument count from the intrinsic's arity, and
`get_builtin_callee8` is `get_builtin; undefined` in two bytes. Jumps are emitted with
4-byte offsets, and the last step shortens every jump whose offset fits a byte,
repeating until no shortened jump pushes another out of range. Code after a `return`,
`throw` or `jump` up to the next label is dropped. A short form runs like its wide form.

```js
let sum = 0;
for (let i = 0; i < 10; i++) sum += i;
console.log(sum);
```

<!-- gen:disasm -->
```text
function 0 <anonymous>: params=0 locals=3 stack=3 captures=0
  handler [3, 43) -> 43 depth 0
    0  async_start loc0 (<state>)
    3  push0
    4  put_loc1 (sum)
    5  push0
    6  put_loc2 (i)
    7  jump8 -> 16
    9  get_loc1 (sum)  ; 2:30
   10  get_loc2 (i)  ; 2:37
   11  add  ; 2:34
   12  put_loc1 (sum)  ; 2:30
   13  inc_loc loc2 (i)  ; 2:26
   16  get_loc2 (i)  ; 2:17
   17  push_i8 10
   19  lt  ; 2:19
   20  jump_if_true8 -> 9  ; 2:30
   22  get_global "console" ic0  ; 3:1
   29  get_method "log" ic1  ; 3:8
   36  get_loc1 (sum)  ; 3:13
   37  call1  ; 3:12
   38  drop
   39  undefined
   40  async_return loc0 (<state>)
   43  async_reject loc0 (<state>)
```
<!-- /gen -->

The loop is entered with one jump to the condition at the bottom; each iteration is the
body, `inc_loc`, the comparison and one backward conditional jump. `console` is a global
the host defines, read through an inline cache like a property (`ic0`), and
`get_method "log" ic1` names its own cache slot, which [the
interpreter](interpreter.md#making-it-fast) fills.

> **Trade-off.** A stack machine over registers. A register VM executes fewer
> instructions, but allocating registers well needs a syntax tree or a much smarter
> single-pass allocator, and a stack machine is the natural target for code emitted in
> parse order. The cost is instruction count, which the peepholes, the interpreter's
> fast paths and inline caches win back where it matters.

## Every function compiles at load

All of a script's functions are compiled when it loads, also those that never run: every
early error is reported then, and every template exists from the start.

> **Trade-off.** Eager over deferring a function's second phase to its first call.
> Deferring helps libraries, where most functions never run, but codemode scripts are
> small and nearly all their callbacks run. Compiling one way also gives one layout of
> the code: a waiting function's bytecode is the same in every build and host, which
> lets [snapshots](snapshots.md) compare it by hash.

## What the missing tree costs

Without a tree there are no optimization passes over whole functions: no constant
folding across statements, no escape analysis, no inlining, and every ambiguity must be
answered before anything is emitted.

> **Trade-off.** No AST over an optimizing front end. For code that runs once, building
> and walking a tree is time the script waits and memory the sandbox holds. Compiling
> straight to bytecode keeps the compile to one read of the source plus one pass per
> function, and TypeScript adds no pass. The cost is the optimizations the bytecode
> cannot have.

The compiler, unlike the interpreter, recurses on the Rust stack: compilation is bounded
by its input and never suspends. A nesting limit turns pathological input (ten thousand
nested parentheses) into a SyntaxError instead of a stack overflow
([limits](limits.md#nesting-in-source)). Codemode scripts are always strict, with no
`with`, no direct `eval` and no `import`/`export`; `import()` compiles and returns a
rejected promise ([the language](language.md#what-is-left-out-and-why)). A Script goal,
with global `var` bindings and completion values, serves indirect `eval`, the REPL and
conformance tests, and a Module goal the [ES modules](language.md#modules) native hosts
load.

## Where to look

- [`crates/djs-core/src/lexer/`](../../crates/djs-core/src/lexer/): tokens, numbers,
  strings and regular expression literals.
- [`crates/djs-core/src/compiler/parser.rs`](../../crates/djs-core/src/compiler/parser.rs):
  the parser's state, checkpoints and the nesting limit;
  [`compiler/expr.rs`](../../crates/djs-core/src/compiler/expr.rs) and
  [`compiler/stmt.rs`](../../crates/djs-core/src/compiler/stmt.rs): expressions and
  statements.
- [`crates/djs-core/src/compiler/scan.rs`](../../crates/djs-core/src/compiler/scan.rs):
  the token scans that decide arrows and destructuring.
- [`crates/djs-core/src/compiler/resolve.rs`](../../crates/djs-core/src/compiler/resolve.rs):
  resolution, storage, the re-emit and constant pools;
  [`compiler/peephole.rs`](../../crates/djs-core/src/compiler/peephole.rs): the
  peepholes.
- [`crates/djs-core/src/compiler/ts.rs`](../../crates/djs-core/src/compiler/ts.rs): the
  type skipper.
- [`crates/djs-core/src/bytecode/ops.rs`](../../crates/djs-core/src/bytecode/ops.rs):
  the instruction table;
  [`bytecode/template.rs`](../../crates/djs-core/src/bytecode/template.rs): writing
  templates.
- `djs disasm file.js` prints the bytecode of any script, as the listings on this page
  show it ([the command line](cli.md#djs-disasm-and-djs-strip-types)).

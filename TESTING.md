# djs: Testing

There are three layers of tests:

1. **test262**, which checks conformance (pass/fail per test). It is the backbone of the
   hill-climb.
2. **Differential tests against dquickts**, which compare behavior that test262 does not
   check: `console.log` formatting, error messages, stack traces, TypeScript, and codemode
   scripts.
3. **Stress modes**, which re-run layers 1 and 2 under conditions that must not change the
   outcome: suspend and restore from the VM's image every N instructions, snapshot and
   load at every idle point, and the bytecode versus native builtin backend.

Plus ordinary Rust unit tests for internals (lexer, number conversion, heap, …).

## Oracle

`~/Development/dquickts` (read-only). `qjs` is the reference for differential tests.
`run-test262` is dquickts' own test262 runner. dquickts fails only about 41 tests at
the pinned test262 commit, mostly in `intl402` and `staging/sm`. So against the same
commit and filters, "dquickts passes it" is nearly "everything not skipped".

## test262

### Checkout

- Pinned to the commit dquickts uses: `7ab7fafa0003f73fc85c1b95d88094d33f7eb8bd`.
- `scripts/fetch-test262.sh` clones it into `vendor/test262` **of the primary checkout**
  (gitignored). It is idempotent and verifies the commit. Worktrees share that one copy:
  tools locate it from `git rev-parse --git-common-dir` (its parent directory is the
  primary checkout) or from `$DJS_TEST262`.
- We do not apply dquickts' `tests/test262.patch` unless a decision says otherwise (it
  only tweaks the Atomics timeouts and `regExpUtils.js`).

### Groups: skip / later / active

`tests/test262.toml` puts every test into exactly one group:

- **skip:** we will never implement this. It is excluded from the denominator, so the
  score stays honest.
- **later:** on the roadmap but outside the current milestone. Failures count, but they
  are reported separately so the headline number tracks the current phase.
- **active:** everything else.

Tests can be matched by `flags`, by directory prefix, by `features` (globs allowed), and by
a **source scan** for constructs that have no feature tag (direct `eval(`, the
`Function(` constructor). The scan is a cheap regex and is allowed to be conservative.

The skip set (from ARCH non-goals, and the module features djs does not have yet):

- flags: `noStrict` (djs is always strict).
- dirs: `intl402`, `annexB`, `staging`, `built-ins/Temporal`,
  `built-ins/SharedArrayBuffer`, `built-ins/Atomics`, `built-ins/ShadowRealm`,
  `built-ins/AbstractModuleSource`.
- features: `Intl-*`, `Intl.*`, `Temporal`, `SharedArrayBuffer`, `Atomics*`, `ShadowRealm`,
  `tail-call-optimization`, `IsHTMLDDA`, `cross-realm`, `caller`, `legacy-regexp`,
  `import-defer`, `import-text`, `import-bytes`, `source-phase-imports*`,
  `host-gc-required`. Top-level await, import attributes and JSON modules
  (`top-level-await`, `import-attributes`, `json-modules`) are active since 0248.
- Module tests (`flags: [module]`, language/module-code, language/import,
  language/expressions/dynamic-import, import.meta) are active since 0242 (D3171, D3230).
- direct eval (`direct-eval`, skipped, D014): `language/eval-code/direct` and every test
  whose source has an `eval(` call. djs treats `eval(x)` as indirect eval (0059). Indirect
  eval (`(0, eval)(`) and the Function constructors are active.

The initial `later` set covered everything in phases P3 to P5 (BigInt, Proxy, Reflect, typed
arrays, ArrayBuffer/DataView, generators, regexp features, WeakRef/FinalizationRegistry,
decorators, explicit-resource-management, Symbol-heavy features, …). Those phases are done
and their features are active. 0097 promoted the last 179 (immutable ArrayBuffers,
the error-stack accessor, Promise.allKeyed, Symbol.unscopables), so the later group is
empty. 0242 activated the module tests, 0248 top-level await, import attributes and JSON
modules: 39,365 active, 529 direct-eval and 13,703 skipped, of 53,597 tests
(`djs-test262 list`). Moving tests from `later` to
`active` is a coordinator decision; `tests/test262.toml` says why each rule exists.

### Execution model

- test262 tests are **Scripts**, except `module` tests (below). djs has a Script compile mode next to the codemode
  "async function body" mode: top-level `var` and function declarations create global
  object properties, top-level `let`/`const`/`class` go into the global lexical scope, and
  top-level `this` is the global object.
- Strict mode always. Tests without flags run once, strict (as if `"use strict";` were
  prepended). `onlyStrict` tests run as they are. `raw` tests run as they are, with no
  harness.
- Harness: `assert.js` and `sta.js`, plus the test's `includes:`, put in front of the
  test (`doneprintHandle.js` for `async` tests).
- `$262` host object: `global`, `evalScript(src)` (compiles and runs a Script in the same
  realm), `detachArrayBuffer`, `gc`. No `createRealm` and no `agent`. `print` for async
  tests.
- Negative tests: `negative: {phase: parse|resolution|runtime, type: X}`. A parse-phase
  negative must fail at compile time with the right error type, without running
  anything; a resolution-phase one when its module graph loads or links.
- **Module tests** (`flags: [module]`, D3230): the harness runs as Scripts first, then the
  test is the root module of a graph. Its key is its path relative to `test/`; a specifier
  names the file relative to the importing module's directory (`./x_FIXTURE.js`,
  `x_FIXTURE.js` and `../d/x_FIXTURE.js` alike), read from the checkout. djs compiles the
  test alone (the parse phase), then `Vm::load_module` loads and links the graph (an error
  there is the resolution phase: a missing or ambiguous import, a fixture that does not
  parse or does not exist), then evaluates it; a rejected evaluation promise is a runtime
  error. `import()` (modules and Scripts; a Script's referrer is its path) is answered
  through the same loader (`Vm::answer_import`). qjs runs in the test's directory and
  imports the test by its absolute path from a one-line module (`std.evalScript` with
  `compile_module`/`eval_module`); qjs loads a module's requests while it compiles it, so
  its driver tells the phases apart by where the error is.
- The runner's clock (`Vm::set_now`) moves between fuel slices: a fixture busy-waits on
  `Date.now()`.
- Async tests pass when `Test262:AsyncTestComplete` is printed and fail on
  `Test262:AsyncTestFailure`.
- Every test runs with a fuel limit and a memory limit. Hitting either one is a failure
  (`timeout` / `oom`), never a hang. For djs the fuel budget decides (`--fuel`), so a
  loaded machine cannot turn a pass into a timeout; the wall-clock `--timeout` is only a
  hang guard (D1790).

### Runner

`djs-test262` (a std crate). It has an engine abstraction so the same filters and harness
handling can run:

- `--engine qjs`: dquickts' `qjs` as a subprocess. This validates the runner and gives
  the oracle baseline before djs exists. Its results are cached in `vendor/qjs-cache/`
  next to the test262 checkout, keyed by the qjs binary, the test262 commit and the
  driver (each entry by test path, mode `strict`/`sloppy`/`module` and harness), so a repeated qjs run takes seconds; `--no-cache` runs everything (D1531).
- `--engine djs`: djs in-process. Its own `$262` implementation is provided by the
  runner.

Outputs:

- A summary table: pass/fail/total for active and later, per top-level directory and per
  feature.
- `tests/test262/expected-failures.txt`: the ratchet, checked in. One line per active
  test that is known to fail (`path: short reason`). `--update` rewrites it. The gate
  fails if an active test fails that is not in the file (a regression), and it reports
  tests that now pass but are still listed (a stale entry; run `--update`).
- `tests/test262/oracle-failures.txt`: tests that dquickts fails under our runner. These
  are reviewed by hand and are not automatic targets.

The runner is parallel (one test per worker) and fast enough to run the full active set
in the gate.

### How to run

```sh
scripts/fetch-test262.sh                 # once: vendor/test262 at the pinned commit
cargo build --release -p djs-test262
T=target/release/djs-test262

$T list                                  # counts per group and top-level dir
$T list --depth 2 --features             # finer dirs, plus the per-feature table
$T list --paths --group direct-eval      # each test with the rule that grouped it

$T run                                   # active + later with qjs (the default engine)
$T run built-ins/Array --failures        # a path prefix, with one-line failure reasons
$T run --engine djs --clusters           # djs in-process; failures grouped by reason
$T run --engine djs --group active --expected tests/test262/expected-failures.txt  # the gate
$T run 'language/**/S11*.js' -j 4        # globs: * within a segment, ** across
$T run --group skip language/statements/with  # run a skipped group explicitly

# the ratchet: exit 1 on failures not in the file; --update rewrites the entries of
# the tests that ran (entries outside the selection are kept)
$T run --expected tests/test262/oracle-failures.txt
$T run --expected tests/test262/oracle-failures.txt --update
```

The summary is printed as Markdown tables. `--fuel N` (djs), `--timeout SECS` (20 for qjs;
for djs a hang guard of 120, D1790) and `--memory-limit N` (default 512M) bound each test;
`--slowest N` lists the slowest tests. `--qjs PATH` / `$DJS_QJS` select the qjs binary
and `--test262 DIR` / `$DJS_TEST262` the checkout. qjs results are cached (D1531), so a
repeated qjs run of active + later (about 38,100 tests) takes seconds; djs runs the active
group in about a minute of CPU (release, `-j` workers).

Status at 0248: djs passes 39,325 of the 39,365 active tests (99.9%); the 40 failures are
listed with reasons in `tests/test262/expected-failures.txt`. qjs fails 17 active tests
under our runner (`tests/test262/oracle-failures.txt`; 13 of them module tests: string
export names after `export * as`, top-level await with a dynamic import, and JSON
modules and import attributes).

`cargo test -p djs-test262` includes a fixture suite run with qjs that checks failures
are detected (skipped if qjs is missing). `cargo test -p djs-test262 --test
frontmatter_all -- --ignored` parses the frontmatter of every test in the checkout.

### Milestones (reached)

The original order was: the harness, then `language/` and the negative syntax tests,
then `built-ins/` in the order codemode needs them. All three are done; what is left is
the ratchet's list.

## Differential tests (dquickts oracle)

`tests/corpus/**/*.{js,ts}`: each case is run by `qjs` and by djs in the codemode
execution model (async function body, strict). The expected output is checked in next to
the case (`case.expected`) and regenerated from qjs with a script. We compare the
output, the uncaught error (type + message) and the return value.

Sources (about 230 cases at 0095, in `builtins/`, `codemode/`, `console/`, `dquickts/`,
`errors/`, `language/`, `result/` and `ts/`):

1. Codemode-style scripts with fake tools (`codemode/`, `result/`, `console/`), and 300
   scripts models wrote in real pi sessions (`codemode-harvest/`, 0118, 0121, D2280,
   D2281, D2283, D2284), redacted: the harvester (`scripts/harvest/`, its README has the
   steps and the privacy rules) drops comments, replaces the text of tool arguments,
   shell commands and long literals, renames words that are not common English or
   programming terms, and gives each case synthetic tool results (the sessions do not
   record them): text for the string tools, values built from the session's declared
   result types for MCP tools, fakes for `models`, `image` and `load`.
   `codemode-harvest/REDACTION.md` lists what was redacted per case. Every case was
   reviewed by hand.
2. dquickts' `tests/test_language.js`, `test_builtin.js`, `test_closure.js`,
   `test_loop.js` and `test_typescript.ts`, split into one case per test function
   (D1102).
3. Hand-written cases for builtins, formatting, error messages and the engine's fast
   paths (each fast path's corpus case covers the cases where it must decline).

Error message texts: djs matches QuickJS's messages verbatim. A deliberate difference is
declared per case with `djs-expect` (below, D1540). Status at 0097: 224 of 230 pass, 1
known failure (`tests/corpus/expected-failures.txt`), 5 skipped as djs non-goals.

### The codemode model (D1100)

A case is what the model sees from a pi codemode script, so every engine runs the same
JS prelude (`tests/corpus/prelude.js`) first. It defines `console.*`, `text()`, `exit()`,
`store`/`load` and fake `tools` (`echo`, `fail`) with pi's formatting. The fake tools
(and the harvested cases' own fakes) answer through `host.later(value, rejected)` (D2590):
in djs an async host call that the runner settles at the next idle point, one per idle
point in call order, so every tool call is an idle point as with a real tool; under qjs
`Promise.resolve`/`Promise.reject`. The case source is
the body of a strict `async (tools, console) => {...}` evaluated in a global Script, as
in pi (D008): top-level `await` and `return` work, `this` is the global object, there
is no `arguments`. The
transcript in `<name>.expected` is:

- one entry per output item in order: `console.*` arguments joined by spaces, strings
  as they are, errors as `Name: message` plus stack, everything else
  `JSON.stringify` (falling back to `String()`); `text()` gives primitives as `String()`
  and objects as JSON;
- a status line, then its text: `=== return` and the value (a string as it is,
  anything else compact JSON); `=== completed` if there is no value to show (undefined,
  functions, `exit()`); or `=== throw` and the error (`Name: message` for errors,
  `Error: <console form>` for other thrown values). A value JSON cannot serialize fails
  the script with that TypeError, and waiting on a promise nothing can settle fails
  with pi's "can never settle" error.

Stack frame lines (`    at ...`) are dropped on both sides before comparing, except in
cases marked `// difftest: stacks` (D2032): there a frame in the case reads
`name (case:line:col)` for both engines, `(native)` frames stay and the harness's own
frames (prelude, qjs driver) are dropped, so names and positions are compared
(tests/corpus/errors/stack-positions.js, stack-trace-limit.js). Line 1 of a case is a
directive comment, so the wrappers' different first-line prefixes do not show. Leading
comment lines can carry directives:
`// difftest: skip-djs <reason>` (a djs non-goal, such as direct eval), `// difftest: ts` (a
`.js` file parsed as TypeScript),
`// difftest: fuel <n>`, `// difftest: timeout <secs>`,
`// difftest: djs-expect <oracle line> => <djs line>` (a deliberate difference from qjs, such
as D013's RangeError for stack overflow: with djs, that `.expected` line must read the
second text; D1540), `// difftest: no-stress <reason>` (the stress variants skip a
case that cannot finish under them, D1530).

### How to run difftest

```sh
cargo build --release -p djs-difftest
D=target/release/djs-difftest

$D                                   # every case with qjs (the default engine)
$D console errors/type-errors.js     # path prefixes relative to tests/corpus
$D 'dquickts/*/test_try*'            # globs
$D --no-diff                         # failures as one line each instead of diffs
$D --update [filter...]              # record .expected from qjs (never from djs)
$D --ratchet                         # exit 1 on failures not in expected-failures.txt
$D --update-ratchet                  # rewrite tests/corpus/expected-failures.txt
                                     # (reasons: an excerpt around the first difference, D2282)

scripts/difftest-import-dquickts.py  # re-split the dquickts tests (then --update dquickts)

$D --engine djs --clusters           # djs in-process; failures grouped by error
$D --engine djs --ratchet --suspend-every 97 --gc-stress --determinism
                                     # what the gate runs (--suspend-every 97 also runs 1009)
$D --engine djs --update-ratchet     # after fixing cases: rewrite expected-failures.txt
$D --engine djs --idle-points codemode   # the idle points per case (the total always prints)
```

With `--engine djs` the case runs exactly as with qjs: djs evaluates the shared prelude
and the case Script in-process, and only `host.output`/`host.done` are host functions,
plus the async `host.later` (D1440, D2590). A case waits on `later` only where it awaits a
tool, so djs and qjs differ only for a case whose output depends on whether a tool's
answer comes before or after other promise jobs (none in the corpus at 0173; the glue
test's `later.js` shows the difference). A stressed run must also pass the same number
of idle points as the plain run. `--suspend-every N` and `--gc-stress` run
every case a second (third) time; a transcript that differs from the plain djs run is a
hard failure, separate from the oracle comparison and the ratchet (D1161). Stressed runs
get three times the case's time limit, and a stressed run that still times out is a
failure too: mark such a case `no-stress` with the measured reason (D1530).
`--determinism` adds a second suspension slice (1009) and requires the suspended runs to
leave the same heap image as the plain run, both the raw image and its canonical hash
(the graph alone, computed by a copying collection of a copy; D1720, D1725, D2040). The e2e
test compares its plain and suspension modes the same way, and
`scripts/determinism/native-vs-wasm.sh` compares native and wasm builds image for image
and stop for stop (both in the gate).

`--update` refuses to record timeouts and crashes. Every case must pass with qjs: it is
the oracle, so a failure there means the case or the runner is wrong. The importer
writes `tests/corpus/dquickts/<file>/<test>.{js,ts}`, leaves out tests that cannot work
in the codemode model (listed with reasons in the script), turns each one-line
`assertSyntaxError` of `test_typescript.ts` into its own parse-error case, and marks
the cases that need direct eval (a hand-kept list in the script) with `skip-djs`. The full corpus runs in well under a
second with qjs. `cargo test -p djs-difftest` checks the runner itself on a scratch
corpus.

## Builtin backends (0063, D3260, D3261)

Builtins in the builtin language compile to exactly one of: bytecode (the prelude), a
Rust state machine (`@native`, `crates/djs-core/src/builtins/gen/natives.rs`, ARCH
"Generated state machines"), or straight-line Rust (`@rust`, the leaf backend,
`crates/djs-core/src/builtins/gen/leaves.rs`). A builtin with Rust has no bytecode body,
so there is no second backend to compare against (D3261 superseded D1635): the generated
code is checked against QuickJS by the corpus and against test262 like everything else.

- bgen's behavior test (`crates/djs-bgen/tests/it/behavior.rs`) runs the TS body of every
  builtin, the generated ones included, in qjs against qjs's natives.
- `tests/corpus/builtins/generated-conversions.js` and `latin1-case-trim.js` cover the
  leaf backend's conversion sites (replay, errors after a replay, stack frames) and its
  one-byte fast paths; `vm::tests::generated_builtins_collect_at_the_cap` its retry at
  the heap cap (scripts/determinism/js/oom_generated.js).
- `@fast` entries (D1850, D1910) always run; the corpus checks every case where they
  must decline (`tests/corpus/builtins/fast-paths.js`, `fast-entries-*.js`).
- Unit tests: `interp::run::native::tests` (plain, suspension and GC stress modes, fuel;
  `modes_agree` samples the modes in about a second, the exhaustive
  `modes_agree_in_every_mode` is `#[ignore]`d), bgen's golden fixture
  `crates/djs-bgen/tests/golden/native.ts` → `native.rs.txt`, and
  `scripts/native-sizes.sh` for the wasm code size per native function.

## TypeScript

- Runtime TS behavior (enums, namespaces, parameter properties) is covered by
  differential cases.
- **The type skipper** has a parse-only oracle. djs can dump its erased source with type
  ranges replaced by whitespace (`djs strip-types`), which must match `ts-blank-space` byte
  for byte on a large TS corpus (for example TypeScript's own sources). This tests erasure
  without any TS runtime test suite.

### How to run the strip-types oracle

```sh
djs strip-types file.ts               # the source with its types blanked
scripts/strip-types/oracle.sh         # the full comparison (fetches on first use)
scripts/strip-types/update-cases.sh   # regenerate tests/strip-types/*.js
```

`scripts/strip-types/fetch.sh` installs ts-blank-space 0.9.0 with TypeScript 5.9.3 (npm)
and extracts TypeScript 5.9.3's `src/` and `tests/cases/conformance/` into
`vendor/strip-types` of the primary checkout. The oracle runs ts-blank-space once over
every `.ts` file (not `.d.ts`), skipping files TypeScript reports syntax errors for and
files ts-blank-space cannot erase (enums, namespaces with values, parameter properties,
`<T>x`), then `djs strip-types --compare` over the rest. Every file djs accepts must
match byte for byte; the files djs rejects are listed by message (decorators, `using`,
`accessor`, and the conformance tests' deliberate errors that TypeScript only reports in
its checker, such as `with` or duplicate parameters). In strip mode the parser also
accepts module syntax (`import`/`export`), since the corpus is modules. The gate runs
the small curated set in `tests/strip-types/` (compiler test `ts_strip_corpus`).

At 0048: 4053/4802 compared files match, 0 differ, 749 are djs syntax errors.

## Known differences (0082)

What is left in the ratchets (`tests/test262/expected-failures.txt`, 40 active tests at
0248; `tests/corpus/expected-failures.txt`, 1 case at 0097) and why. Everything else in the active
group passes. Update this list when an entry goes away or a new one is accepted.

**By design** (no fix planned; 40 test262 tests):

- *Always strict* (ARCH "Semantics stance", D014, D015). djs has no sloppy mode, so
  code that needs sloppy semantics fails:
  - `Function()` with duplicate or `eval`/`arguments` parameter names:
    built-ins/Function/15.3.2.1-11-* (9) and built-ins/Function/length/S15.3.5.1_A*_T3
    (4).
  - Sloppy code from `Function()` or indirect eval that assigns to `eval` or
    `arguments` or declares them: language/statements/variable/12.2.1-* (8) and
    language/statements/function/13.0-12-s, 13.0_4-17gs (2).
  - Indirect eval is strict eval code, whose declarations stay local to the eval
    (D1581). The spec's eval code is sloppy, so its `var`s and functions would become
    global properties with CanDeclareGlobal* checks: language/eval-code/indirect (12).
- *Annex B `__lookupGetter__` / `__lookupSetter__`* are not implemented. The
  `__getter__`/`__setter__` features are skipped, but these 4 tests use them without
  the tag: {expressions,statements}/class/elements/private-{getter,setter}-is-not-a-own-property.
- *Same as qjs*: language/identifier-resolution/assign-to-global-undefined.js expects
  `undeclared = (this.undeclared = 5)` to throw, because the reference is resolved
  before the right side runs. djs resolves it at the store, as qjs does (also in
  tests/test262/oracle-failures.txt).

Fixed in 0090: the 3 typed-array tests on resizable buffers (Array.prototype.fill with an
object value, Object.freeze of a non-fixed-length view, subarray of an out-of-bounds view).

**Non-goal** (1 difftest case): dquickts/builtin/test_immutable_array_buffer.js needs
SharedArrayBuffer and Atomics (ARCH non-goals) and sloppy `Function` code. The immutable
ArrayBuffer proposal itself is implemented (0097, D1970): the same test without those
lines is tests/corpus/builtins/immutable-arraybuffer.js, and test_typed_array.js passes.

**Oracle bug** (5 difftest cases): codemode-harvest/h075, h082, h084, h124 and h150
spread a tool's string result into an object (`{query, ...await tools.bash(...)}`). The
spec's CopyDataProperties copies a string primitive's characters as index properties,
as djs and V8 do; qjs copies nothing (`{...'ab'}` is `{}`). No fix in djs (0118, D2280).

Fixed since 0082 (0084, D1840): Function.prototype is a function (9 tests), [[Set]] of
an array's `length` converts non-Number values (4), and `atob`/`btoa` and
`DOMException` are native globals as in qjs (2 difftest cases).

## Instruction ratios to quickjs-wasi (0129)

`scripts/perf/wmeasure.py` reports wasm instructions for djs-wasm and quickjs-wasi in
node, minus an empty run of each. That subtraction removes startup but not V8's tier-up.
Once a script runs long enough, V8 recompiles the hot functions of the module with
TurboFan, and those instructions count too.

A nearly trivial script (one `Array.from` of 120 template strings) measures about 525 M
for djs and 322 M for quickjs-wasi. Nearly all of that is compilation, and every longer
workload carries it.

So when reading a ratio:
- for small workloads it is mostly the two modules' compile cost;
- for the larger ones (pi-like ~7 G) the engine-only ratio is a little better for djs
  than the printed one (0129: pi-like 0.94x printed, ≈0.91x without the compile).

Compare djs builds with each other (same baseline) for decisions. Use the quickjs-wasi
ratio as the user-visible figure, a process that runs one script.

## Measuring the tier-0 loop (0268, D3391)

`run_hot` is one wasm function that V8 compiles twice: Liftoff first, TurboFan once the
function is hot (about 7 ms of compiling on another thread, during which the Liftoff
code, 1.75x slower, keeps running). What ships is the TurboFan code made **after
Liftoff ran**. Three things follow for anyone who measures the loop:

- **Not `--no-liftoff`.** Without Liftoff's call counts V8 inlines callees into `run_hot`
  and produces another function: 32.9 KB of arm64 with 142 calls instead of 21.4 KB with
  41, every arm about two instructions longer, other moves on the shared path. A twin
  that is 1.5% faster under default tiering measured −0.1% there. Use
  `--wasm-sync-tier-up` when the run must be deterministic: it compiles the same code,
  at the same point in every run (`wmeasure.py --node-flag=--wasm-sync-tier-up`;
  `slope.py` does it by itself).
- **Totals contain what happens once.** A `tight` run is 7.3 G instructions, of which
  2.0 G are node's start and the module's compilation (`wmeasure.py` subtracts an empty
  run) and about 2% are the Liftoff phase. `scripts/perf/slope.py` measures the steady
  state instead: the same body at N and 2N iterations, the difference divided by N. With
  N = 10M two identical builds agree to 0.05%, which resolves one machine instruction
  per bytecode. A difference of two single runs carries ±6 M instructions of noise each,
  so per-statement numbers from a few hundred thousand iterations are ±2 instructions.
- **Read the code.** `scripts/perf/hotcode.sh NAME` builds the module with names, prints
  V8's TurboFan code of `run_hot` and summarizes it with `v8arm.py`: the dispatch block,
  the tail every arm jumps to, the moves on the back edge, and the path of each opcode.
  A trivial bytecode (`drop`) is 21 machine instructions: 14 of dispatch (V8's interrupt
  check, the fetch, the table jump), 3 of its own, 4 of tail. One more move, stack load
  or store on the shared path is 5% of that for every bytecode, and that is how an edit
  to the loop slows code it never touches: do this before and after every change to
  `run_hot`, and diff the two summaries.

What moves the shared path (measured with twin builds, D3391): edits that change which
values are live around the inner loop, such as a second way from the exit path back into
it, a value kept across a call in an arm (D2441), or a per-instruction value used after a
call. A new arm, with or without an out-of-line call, left it unchanged.

An arm with data-dependent branches (`get_field`) has many paths, and the summary shows
one. `v8arm.py code-NAME.txt --paths GetField SIG` lists the length and the stack
traffic of every call-free path of the arm; with a signature of the hit you mean (its
tag constants) you see what that hit costs. D3550 found a spill of `ip` on every
own-property read that way (66 → 72 instructions), which the summary's line did not show.

Ratios to QuickJS: `slope.py --qjs2` counts the same body in Bellard's QuickJS as the
engine comparison builds it (the fastest QuickJS build, which the ops table's ratios are
against); `--qjs` is quickjs-wasi, which is 15–35% slower on builtin calls.

## The prefix write barrier (D2065)

The builtin prefix (the base image's cells below `Roots::BASE_END`, D022) must not change
in a VM with frozen builtins, and in no VM unless a script changes a builtin itself. Debug
builds check that with a barrier: armed, any write below `BASE_END` (past the roots cell)
panics, in `Arena::write` and its siblings, and a comparison of the whole prefix after
every `Vm::run` and collection catches the writes through raw slices (the interpreter's
hot loop). Release builds have no barrier.

One switch arms it, `VmOptions::prefix_barrier` (`Heap::force_prefix_barrier`), and frozen
builtins (D2304) arm it always. Armed in the gate:
- every VM with frozen builtins (`vm/frozen_tests.rs`, and any suite that turns the mode
  on);
- difftest's `codemode/` and `codemode-harvest/` areas (`ARMED_AREAS` in
  crates/djs-difftest/src/djs.rs), in every mode the gate runs them (plain, suspension,
  GC stress, determinism).

Not armed: the rest of the corpus, e2e and test262, whose cases change builtins on purpose
(`defineProperty` on prototypes, Proxy and BigInt tests).

## Images (D3641)

Images do not persist runs (snapshots do, below; D2700, D3700) and never leave the process
that made them: the base image every VM is copied from, a native host's images of its
setup, the stress and determinism checks. A VM image carries the engine build hash (`vm::BUILD_HASH`,
`Roots::BUILD`) and loads only into that build (`LoadError::OtherBuild`), so a change of
what an image means needs no bump of anything. `vm::tests::images_load_only_into_their_build`
checks the refusal.

## Logical snapshots (0301-0303, D3700-D3704, D3710-D3712, D3720-D3722)

Snapshots (`crates/djs-core/src/vm/snapshot/`, docs/heap-snapshots-revisited.md) are
tested in four places:
- **The gate leg "snapshots"**: `vm::snapshot::tests::snapshot_harvest` and
  `snapshot_programs` (ignored unless `DJS_SNAP=1`) export, import and continue at every
  idle point of tests/corpus/codemode-harvest and of the tests/snapshot/programs, each idle
  point alone and all of them chained; every run must continue like the uninterrupted one,
  and nothing may be refused. `DJS_SNAP_MEASURE=1 DJS_SNAP_OUT=file DJS_SNAP_DIR=dir` adds
  sizes and times per idle point (with the image beside them) and writes
  the snapshots; `snapshot_import_dir` (`DJS_SNAP_IMPORT=dir`) loads another build's.
- **Hosts' runs** (D3720, D3722): `vm::snapshot::host_tests` (in `test`: host values and
  functions by name, other function ids in the loading host, named handles, refusals);
  js/test/snapshot.test.ts (the Sandbox API with pi's code mode setup, js/test/pi-setup.ts)
  and js/test/snapshot-harvest.test.ts (every harvest case in that setup, moved to a fresh
  sandbox through a snapshot at every idle point: the output and outcome must be the
  uninterrupted run's), both in the "js tests" leg; the CLI's
  `snapshot_after_every_idle_point`, `debugger_pauses_snapshot_and_resume` and the REPL's
  `snapshot_a_waiting_session`.
- **Re-runs, the fallback for refused snapshots** (D3746): js/test/determinism.test.ts
  (in "js tests") runs every harvest case deterministically in pi's setup, then begins it
  again from its script with the first k deliveries, on another fuel slice, for every
  idle point k: output, open calls, canonical hash and snapshot bytes must be the
  original's there. A whole re-run must end the same way, a snapshot loaded in the middle
  and continued with the recorded results (and clocks) must make the same calls and
  output, and re-runs that do something else must report `diverged` with the first
  difference.
- **The negative control** (`negative_control_catches_a_broken_import`, in `test`): with an
  importer that loses dense elements, the corpus runs must differ.
- **Malformed snapshots** (`malformed_snapshots_refuse`, in `test`: 400 deterministic
  truncations and bit flips; `malformed_snapshots_refuse_long` with `DJS_SNAP_FUZZ=N`):
  each refuses, or loads and runs to its end, and none panics.
- **The frame bytecode pin** (`frame_bytecode_pin`, in `test`): tests/snapshot/frame-bytecode.txt
  lists the normalized bytecode hash of every corpus function that can hold a frame. A
  snapshot waiting in a function loads only into a build that compiles it alike, so a
  compiler change that alters one shows here; regenerate it deliberately with
  `DJS_UPDATE_FRAME_PIN=1 cargo test -p djs-core --lib frame_bytecode_pin`. It is no
  compatibility promise (D024 applies): it makes the change a visible decision.
- **Records and constants by name** (0302, D3710, D3712; in `test`):
  `records_and_constants_travel_by_name` holds every kind of builtin record at idle points
  and continues it from snapshots written as another build would (fields and constant
  members in reverse order); `a_missing_or_renamed_field_refuses` checks that a field or
  a constant member the build does not have refuses, naming the record kind and field.
- **The perturbation leg** (full-only, `scripts/snapshot-perturb.sh`): this build's
  snapshots of the corpus and the programs load into a copy whose builtins list record
  fields in another order and give state constants other values
  (scripts/snapshot-perturb.py); the copy must pass the difftest corpus itself, and every
  snapshot must continue as its own run does or refuse, never differ.

The programs in tests/snapshot/programs/ (`NAME.src.js` Scripts, `NAME.body.js` codemode
bodies) cover one operand role sequence each (call,
spread call, new, member, object, array, binary, assignment, template, nested), loop
kinds (for-of over array/Map/generator, for-await), promise reactions and combinators,
iterators, generators, activations and class cases. `snapshot_programs` runs them, and
the CLI's tests run them through `djs run --snapshot-every-idle`.

## Peak memory claims (D2048)

Peak wasm memory (`wasm memory` in `scripts/perf/wasm-run.ts`) is deterministic for one
build and input, but sensitive to where the allocator places blocks. Before djs-wasm's
page allocator (D2053) a shift of a few KB in the live heap could move a workload's peak
by 3–6 MiB, in either direction; it is less sensitive now, but not insensitive. A single run per build shows the placement, not the policy. Any claim
that a change makes peak memory better or worse is backed by
`scripts/perf/mem-perturb.sh`: 24 runs per workload, run k with a kept string of
k × 1000 bytes allocated first. Compare the distributions (mean and max) against main,
with `--root` pointing at a main checkout for builds whose heap layout differs. A workload
is worse than main if its distribution is, not if one run is.

## Cross builds of djs-embed (0246, D3220)

Rust hosts build djs-embed for their own targets (Gondolin: aarch64/x86_64-apple-darwin and
-unknown-linux-musl). `scripts/cross-check.sh` builds `crates/djs-embed/examples/cross_check.rs`
for those four, runs each where the machine can (darwin natively, x86_64 under Rosetta with
`arch -x86_64`, linux-musl in `docker run --platform linux/arm64|amd64 alpine:3`) and fails
unless every target prints the same lines: a script with sync and async host functions
through an async entry, numbers whose bits depend on djs-libm and the number formatting, and
whether the base image the binary embeds (made by djs-prelude's build script on the build
machine) equals the one it makes at run time. It also lists the runtime crates per target
(`cargo tree -e normal`: djs-embed, djs-core, djs-prelude, djs-libm). The musl linker is
`zig cc` through `scripts/cross/zigcc*` (zig 0.17 on PATH). `--release` uses the release
profile; `--consumer REV` builds a scratch project outside the workspace that depends on the
crates by `git = "file://<repository>"` and `rev = REV`, with a fat-LTO release profile like
Gondolin's, which also checks that a git dependency builds.

It is not a gate leg (zig, the rustup targets and docker are not guaranteed on the gate
machine): run it by hand after a change that could make a build target dependent, such as
djs-prelude's build script, djs-libm's `arch` code, the heap's byte encoding, or a new build
dependency. About 2 minutes cold in dev, 3 for `--release --consumer`.

## The gate

`scripts/gate.sh` must pass before anything merges into `main` (`scripts/merge-to-main.sh`
runs it in the shared gate worktree after rebasing, D1792, and fast-forwards `main` only
to a commit that passed it, rebasing and gating again when `main` moved meanwhile,
D2666). It runs `scripts/gate.py`: a
set of **legs**, the checks, and the **builds** they need (D2660). `scripts/gate.sh
--list` prints them. The legs: fmt; clippy (workspace, and wasm32 release for djs-core
and djs-wasm), and on the other feature combinations that ship (D2668: djs-core with
only `unicode`; the shipped wasm module in release); the workspace's unit and integration tests (djs-docs's apart; djs-bgen's
`builtins_gen_is_fresh` is what `scripts/bgen.sh --check` checks); the no_std wasm32 build
of djs-core; the guide (`djs-docs
check`); the JS host package's tests on the dev modules; the npm package (below); the
codemode workloads on djs (below); native versus wasm heap images;
the wire and reader cross-language checks; difftest on djs with the ratchet, suspension,
GC stress and heap-image determinism; snapshots at every idle point; the unsafe-heap build, which the shipped module uses (D3100;
verifier and e2e in debug, the corpus in release, without the stress variants, D3753); the test262 active group against its ratchet;
the size budget (below);
the merge drivers of derived files (below).
The `test` and `test262` legs print the slowest tests. The always-run `targets` leg
keeps what the manifests leave out of `cargo test` empty (D2790): no library has doctests
(`doctest = false` everywhere; a doctest fails the leg, so whoever adds one turns its
crate's doctests back on and gives the gate a doctest leg), and the programs with
`test = false` have no unit tests. Each package's integration tests are one binary,
`tests/it/main.rs` with a module per former file (djs-core's e2e stays its own:
`cargo test -p djs-core --test e2e`; the others are `--test it`, filtered by module, e.g.
`--test it slices::`), D2791. Issues that add a test suite add a
leg (`jobs()` in scripts/gate.py: its command, the builds it needs, its input class);
agents do not run the gate's steps by hand (AGENTS.md).

### How it runs (D2661)

Every cargo configuration the gate builds (a package and feature set, a profile, a
target) has its own target directory (`target/` for the workspace, `target/gate-core`,
`gate-difftest`, `gate-test262`, `gate-docs`, `gate-unsafe`, `clippy`,
`wasm-dev`, `size`, `clippy-combos`, `clippy-wasm-main`; the release unsafe-heap build in
`target/` under its own profile), because cargo locks a target directory while it builds:
so they all build at once. The commands are the ones the serial gate ran (the same
packages, features and profiles), split into a build and a run: legs run the built
binaries (hard links in `target/gate/bin/`) instead of `cargo run`, and the test binaries
of a `cargo test --no-run` in parallel, each the way `cargo test` runs it (in its
package's directory, through scripts/test-runner.sh). A leg starts when its builds are
done. The first failure stops the gate and prints that leg's output; every leg's output
is in `target/gate/log/`, the step times in `target/gate-steps.tsv`. One failure is not
the commit's: rustc's incremental cache going bad, so that a link fails on undefined
`_anon.*.llvm.*` symbols. A job that fails that way gets its target directory's
`incremental/` caches cleared and runs once more (D2896); the gate prints that, and the
failed run's log stays as `<leg>.log.corrupt`.

macOS scans every new executable on its first run (syspolicyd and XProtect, one at a time,
~0.1–2 s per binary); a gate after a Rust change links ~60 of them. The gate runs each new
test binary once (`--list`) as soon as cargo reports it, so the scans overlap the rest of
the build (D2665); a build ends when cargo does, and the runs still waiting go on beside
the legs (D2792). Fewer new executables is the other lever: no doctest binaries, no empty
test binaries, one integration-test binary per package (D2790, D2791). Builds that are not on the longest path
(everything but the workspace's test build) run at `nice 4`.

### The cache (D2662, D2663)

A leg that passed is not run again on the same inputs. Its key hashes the leg's name,
the committed tree restricted to the leg's **input class**, and what it reads outside the
repository. The classes, defined by what they leave out, so a new top-level directory is in
all of them:

| class | leaves out | legs |
|---|---|---|
| `all` | nothing | the guide, djs-docs's tests |
| `nodocs` | `docs/`, `work/`, `.github/`, the top-level `*.md` | js tests, the npm package, the codemode workloads, wire/reader cross-language, native vs wasm |
| `rust` | `nodocs`'s, and `js/` (but `js/src/layout.generated.ts`) and `examples/` | everything else |

`scripts/` is in every class, so a change to the gate reruns every leg. Outside the
repository, every leg's key has the toolchain (`rustc -vV`, `cargo -V`, node, python),
the qjs binary (size and mtime; `$DJS_QJS`), vendor/test262's commit and local changes
(`$DJS_TEST262`) and vendor/unicode's NormalizationTest.txt; the npm package's leg also
has npm's version. A leg that reads something new outside
the repository adds it to `EXTERNALS` in scripts/gate.py.

Why nothing the uncached gate caught can pass: a cached leg passed on a tree whose files
in its class are byte-identical, with the same tools and outside inputs, and a leg reads
nothing else, so it would pass again. The classes hold because only djs-docs reads
`docs/` and the top-level Markdown (its legs are `all`), nothing reads `work/` or
`.github/`, and of `js/` and `examples/` Rust reads only the layout file; the always-run
`paths` leg fails when Rust code outside djs-docs names a path outside the `rust` class
(`PATHS_ALLOWED` lists the exceptions with their reasons). Legs that depend on more than
the tree run every time: `fmt` and `paths`. Builds are
not cached (cargo's own incremental builds are); a build runs when a leg that needs it
runs.

The cache is `work/scratch/gate-cache/` of the primary checkout, one file per passed key
(`$DJS_GATE_CACHE` moves it). Entries are written only from a clean worktree (the keys
are the commit's), read entries that are missing, unreadable or corrupt mean "run the
leg", and entries unused for 14 days are pruned on every run. `scripts/gate.sh
--clear-cache` empties it; `--no-cache` runs every leg without reading it.

### Full runs (D2664)

`scripts/gate.sh --full` reads no cache and also runs the **full-only** legs, checks too
slow for every merge:
- **test262 under GC stress** (D3440): the active group, collecting at every safepoint (`djs-test262 run --gc-stress`) in the debug build, where
  the heap checks its invariants at each collection (the builtin prefix's, D3290). The
  regular legs collect too rarely to meet them: this run found an unlatched write to a
  builtin within minutes that every other leg missed. The tests that take seconds to
  minutes under stress are left out (`tests/test262/gc-stress-skip.txt`, `--exclude-from`);
  the rest take 2-3 min per mode with all cores. `--deadline 600` stops starting tests
  after 10 min on a loaded machine and still prints the summary (`deadline: N tests not
  run`), and the per-test `--timeout 60` is a hang guard well above the slowest remaining
  test (~14 s). Failures go against the regular ratchet: under stress a test must do what
  it does without. To run it alone: `scripts/gate.sh --full --only "test262 gc stress"`. It must run on main at least
daily (the coordinator) and before a release, in a worktree of its own: merge-to-main
fast-forwards main in the primary checkout, which would move the tree under the run, so
`scripts/gate.sh --full` started there runs in `.worktrees/full` (created on first use,
checked out at main; D2669); passes are recorded in
`work/scratch/gate-cache/full-passes.tsv`, and every other gate run reminds when the last
one is older than 24 hours. A full run also catches what the cache cannot see: a flaky test,
and a leg that reads a path outside its class without the `paths` leg noticing (a path
built at run time).

### Builtin registry (D2371, D3644)

tests/builtins/registry.tsv names every builtin object, function and symbol and every
intrinsic by a spec-style path. `cargo test -p djs-prelude` (registry test) checks that every builtin and intrinsic of this build has an
entry and every entry resolves. When it fails after adding or removing builtins, run
`scripts/registry-update.sh` and commit the file: removed builtins are dropped, new ones
appended. A merge keeps one side of the file and scripts/regen.sh
(run by merge-to-main after the rebase) runs the update on the merged tree.

### Derived files that merge by themselves (D1791, 0214)

Generated files have merge drivers (`.gitattributes`, registered by
`scripts/setup-merge-drivers.sh`, implemented in `scripts/merge-driver.py`): a
`djs-generated` file keeps one side and `scripts/regen.sh` (run by merge-to-main after the
rebase) rewrites it from the merged sources; `djs-intrinsics` resolves conflicts that lie
only in the intrinsics table. `scripts/merge-driver-test.py` (the gate leg "merge
drivers") runs scripted three-way merges through the drivers in a throwaway repository.

### The npm package (D3105–D3109)

`js/` is published as `@earendil-works/djs`. `scripts/npm-pack.sh` builds it (the one
release module, with snapshots, D3600, tsc's JavaScript and declarations from js/src, with
TypeScript pinned by js/package-lock.json) into target/npm/package and packs it;
`scripts/npm-test.sh TARBALL node bun deno js-tests esbuild bundlers browser` installs the
tarball in a clean directory and runs js/pkg-test/smoke.js (the package by its name: runs,
a snapshot and a resume) in each runtime, js/test's
tests and the sleep-snapshot example on the package, smoke.js bundled (D3930: the package
bundles with no host setup) by esbuild for node and browsers, by Bun (also
`--compile`), rolldown and Vite (SSR), each bundle run from an empty directory, and by
Wrangler for workerd, run in `wrangler dev`, and smoke.js in headless Chromium as native
modules and bundled by esbuild, Vite and webpack. The gate's `npm package` leg packs with
the gate's build of the module and runs the smoke test in node and the esbuild bundles
(esbuild is pinned in js/package-lock.json: no network), so main stays publishable;
.github/workflows/publish.yml runs everything on the release module (node 20, 22 and 24,
Bun with the other bundlers, Deno, Chromium) before it publishes.

### The engine comparison (D3110–D3114)

docs/guide/benchmarks.md compares djs with QuickJS builds and monty, all in wasm, on the
codemode workload set (tests/bench/codemode: nine synthetic bodies, one per cluster of real
codemode use, work/research/0229). `scripts/bench-engines.sh` fetches and builds the engines
(pinned by sha256 and js/bench/engines/package-lock.json) into vendor/engines of the primary
checkout and runs js/bench/engines/run.ts; `scripts/status.py engines` records the median of
three runs as `engines/*` keys, which the page's `gen:status engines-*` tables read. Every
engine's result must equal node's. The gate's `codemode workloads` leg runs the set once on
djs's dev modules (`run.ts --quick --engines djs`), so a workload
that stops working fails the gate, not the next recording.
`node js/bench/engines/ops.ts [FILTER...]` times single operations (string, number, regex,
array, collection and async builtins on workload-shaped data) on djs and the two QuickJS
releases, engines taking turns run by run, and prints djs over the best QuickJS build: the
tool for work on a gap the comparison shows.

### Size budget (D020)

The shipped module (`scripts/build-wasm.sh`: profile `wasm`, stripped) was to stay within
1.5x quickjs-wasi's size, gzip -9, plus an allowance of 3,072 bytes the owner added to
land speedups that had been parked for size (D3510) and the fuel fix (D3591). Since djs
shipped one module with snapshots (D3600, D3700), it is above that (about 1.74x of
quickjs-wasi's gzip): the owner accepted the growth (D3601), and the ceiling below is the
limit, lowered by every change that brings the size down. The gate builds it beside its other steps (in
`target/size`) and its last step runs `scripts/size/budget.py` on it, which compares its
gzip with `tests/scores/size.tsv`:

- `quickjs_wasi_gzip`: quickjs-wasi's module (3.6.2, pi's engine), recorded so that the
  gate needs no copy of it. Re-record it when pi moves to a new version.
- `budget_allowance_gzip`: the owner's allowance on top of 1.5x (D3510).
- `ceiling_gzip`: a ratchet while the module is above the budget. The gate fails when the
  module's gzip exceeds it. Once the module is within the budget, the budget itself is the
  limit as well. A batch that uses the allowance raises the ceiling by what it needs, with
  its decision.

`budget.py` also fails when the module contains a build-machine path (`/Users/`,
`/home/`, `.cargo/registry`, `.rustup/`): panic locations carry source file paths, and
every build of the shipped module takes its build environment from `scripts/wasm-build-env.sh`,
which remaps them (`--remap-path-prefix`, D2331).

An issue that makes the module smaller lowers the ceiling on its branch
(`scripts/size/budget.py MODULE --update`: this gzip plus 1 KB of slack, never higher).
Raising it is a trade, recorded as a decision with the size and what it buys. The
attribution tools are in `scripts/size/` (README there).


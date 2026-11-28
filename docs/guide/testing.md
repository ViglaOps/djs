# Testing

djs makes promises that ordinary tests rarely exercise. It behaves like QuickJS, down to
the text of error messages. It can stop after any instruction and continue in another
VM from a copy of its memory or from a snapshot. It gives the same result in a native
build and in wasm. Each promise has its own suite.

> **In short.** test262 checks conformance against a list of known failures that may
> only shrink. The difftest corpus runs codemode scripts in djs and QuickJS and compares
> what a model would see. Stress modes rerun the same cases while suspending, restoring,
> collecting and snapshotting, and must give identical results.

## The oracle

djs replaces QuickJS, so QuickJS is the reference: `qjs` from dquickts, a QuickJS with
TypeScript support, at a fixed build. Where the specification leaves room (console
formatting, error messages, stack traces, property order), djs does what `qjs` does
([QuickJS's behavior](goals.md#quickjss-behavior)), because models read error messages
and agent hosts' tests compare them.

The oracle is never rebuilt or patched, so its results are recorded once and checked in.
Where djs differs on purpose (it is always strict, it has no direct `eval`, a stack
overflow is a `RangeError`), the difference is declared in the test that sees it.

> **Trade-off.** QuickJS as the oracle over the specification alone. Matching an
> existing engine catches what test262 does not check and makes djs a drop-in
> replacement. The cost: QuickJS's quirks become targets too, so each deliberate
> difference needs a declaration and a reason.

## test262

test262 is the ECMAScript conformance suite. djs runs it at the commit dquickts uses,
<!--n test262/total-->53,597<!--/n--> tests, with its own in-process runner (`djs-test262`).
[`tests/test262.toml`](../../tests/test262.toml) sorts every test into a group:

- **skip**: features djs will never have (sloppy mode, `Intl`, Temporal,
  `SharedArrayBuffer`, direct `eval`, ...) and module features it does not have yet
  (deferred, text, bytes and source-phase imports). They do not count toward the score.
  A rule matches by frontmatter flag, directory, feature tag, or a scan of the source
  (such as a direct `eval(` call).
- **active**: everything else, <!--n test262/active-->39,365<!--/n--> tests.

A test runs as a strict Script with the harness files it asks for and a `$262` host
object (`evalScript`, `detachArrayBuffer`, `gc`). A test flagged `module` runs as the
root of a module graph, whose loader resolves specifiers against the importing module's
directory and reads the `_FIXTURE` files next to the tests, so negative tests can expect
failures at parse, resolution or link time.

djs passes all but a few dozen active tests ([status](status.md#conformance)). Those are
listed with a reason in
[`tests/test262/expected-failures.txt`](../../tests/test262/expected-failures.txt), the
**ratchet**: a failing test not in the file fails the run, and a listed test that starts
passing is reported so its entry can go. Every remaining entry is deliberate:

- **Always strict.** Most of the list: `Function()` with duplicate parameter names or
  parameters named `eval` or `arguments`, sloppy code that assigns to them, and indirect
  `eval` whose `var`s would become global properties (in djs, eval code is strict, so
  they stay local).
- **Annex B accessors.** `__lookupGetter__` and `__lookupSetter__` are not implemented,
  and a few class tests use them without declaring the feature.
- **Same as QuickJS.** One test expects an assignment to an undeclared global to throw
  before the right-hand side runs; djs resolves the reference at the store, as QuickJS
  does.

Every test runs with a fuel budget and a memory limit and fails as `timeout` or `oom`
when it exhausts one. Fuel counts the engine's work, not wall-clock time
([fuel](limits.md#fuel)), so a loaded machine slows a test down but cannot turn a pass
into a failure. A generous wall-clock limit guards only against hangs outside the
engine.

> **Trade-off.** A ratchet over requiring every test to pass. The whole active group
> runs on every change and catches a regression anywhere. The cost: a stale entry hides
> a regression of its test, so the list must be updated when a fix makes tests pass.

## Difftest: what the model sees

test262 checks pass or fail. It does not check what `console.log` prints, the text of an
error, or how a script that reads tool results behaves. The difftest corpus
([`tests/corpus/`](../../tests/corpus/), several hundred cases) checks that.

A case is a codemode script, the body of a strict async function. Both engines run it
with the same JavaScript prelude ([`tests/corpus/prelude.js`](../../tests/corpus/prelude.js)),
which defines `console`, fake `tools` and the formatting of results. The result is a
*transcript*: every output line, then how the script ended (`=== return` with the
value, `=== completed`, or `=== throw` with the error). A fake tool answers through an
asynchronous host call settled at the next idle point, as a real tool would. QuickJS's
transcript is checked in as `<case>.expected`, and the runner compares djs's with it.

The examples in this guide run the same way. This one could be a difftest case:

```js live
const r = await Promise.allSettled([Promise.resolve(1), Promise.reject(new TypeError("no"))]);
console.log(r.map((x) => x.status).join(", "));
try {
  null.x;
} catch (e) {
  console.log(e.name + ": " + e.message);
}
console.log({ ok: r[0].value, err: String(r[1].reason) });
```
<!-- gen:run -->
```text
fulfilled, rejected
TypeError: cannot read property 'x' of null
{"ok":1,"err":"TypeError: no"}
```
<!-- /gen -->

Stack frame lines are left out of the comparison, since the two harnesses differ below
the case; cases marked `// difftest: stacks` compare them with the frames normalized.
Other directives in a case's leading comments mark a TypeScript case (`ts`), a
deliberate difference (`djs-expect`, with the line QuickJS prints and the one djs prints
instead), a case only QuickJS runs because djs leaves the feature out (`skip-djs`), or a
case that cannot finish under the stress modes (`no-stress`, with the reason).

The cases come from four sources:

- dquickts' own tests, one case per test function;
- codemode-style scripts with fake tools;
- <!--n corpus/harvest-->300<!--/n--> scripts that models wrote in real agent sessions, redacted before they were
  committed;
- hand-written cases for builtins, formatting, errors and every fast path, including
  inputs where a fast path must decline.

The harvested scripts are the most realistic input: they read files and run commands in
parallel, slice and join the results, and print summaries. The sessions do not record
what the tools returned, so each case answers its tool calls with synthetic results of
the same kind. The calls' arguments and long string literals, where private paths,
commands and prompts were, are replaced. The harvester is
[`scripts/harvest/`](../../scripts/harvest/).

The corpus has its own ratchet,
[`tests/corpus/expected-failures.txt`](../../tests/corpus/expected-failures.txt): a
dquickts test that needs `SharedArrayBuffer`, and a few harvested scripts that spread a
string into an object (`{...await tools.bash(...)}`). The specification copies the
string's characters as index properties, as djs and V8 do; QuickJS copies nothing.

> **Trade-off.** Comparing transcripts with QuickJS over writing expected output by
> hand. A new case costs only its source: `--update` records the expected output from
> `qjs`, never from djs. The cost: every case must run on QuickJS, and a case can check
> only what shows up in the transcript.

## Stress modes: the same answer under any schedule

A run may stop after any instruction, out of fuel or waiting for a tool, and continue in
a fresh VM restored from its image ([suspend anywhere](goals.md#suspend-anywhere)). A
bug there shows only when a stop falls on the wrong instruction, which ordinary tests
almost never hit. So the stress modes make stops happen everywhere:

- **Suspension** (`--suspend-every 97`): every case runs in slices of that much fuel,
  and at every stop it continues in a new VM restored from the image.
- **GC stress** (`--gc-stress`): a collection at every safepoint, which exercises every
  place that holds a heap value across an allocation.
- **Determinism** (`--determinism`, which adds slices of 1009): the suspended runs must
  leave the same heap image as the plain run, byte for byte, and the same canonical
  hash, a hash of the object graph alone ([determinism](determinism.md)). Cached and direct compiles must also
  leave the same heap.
- **Native and wasm**: [`scripts/determinism/native-vs-wasm.sh`](../../scripts/determinism/native-vs-wasm.sh)
  runs the same programs in a native build and in djs-wasm and compares their images and
  fuel at every stop ([wasm32 first](goals.md#wasm32-first)).
- **The unchecked heap**: the shipped module skips the arena's bounds checks, so the
  corpus also runs on a release build without them, after the end-to-end tests have run
  that build's accessors in debug, where they assert their bounds.

In every mode the transcript must equal the plain run's, separately from the comparison
with QuickJS, and a stressed run must pass the same number of idle points. The
end-to-end tests of djs-core ([`tests/data/e2e/`](../../tests/data/e2e/), each with
QuickJS's output) run at a finer grain: plain, with one unit of fuel per slice and a
restore at every stop, and under GC stress.

> **Trade-off.** Rerunning whole suites under stress over targeted unit tests of
> suspension. Every feature, including new ones, is tested for resumability without
> anyone writing a test for it. The cost is CPU time: the stressed corpus and test262 are
> the slowest checks djs has.

## Snapshots: a fresh VM and another build

A [snapshot](snapshots.md) must continue in a fresh VM as the run would have gone on, and
a later build must either continue it the same way or refuse it. Four kinds of tests
check this:

- **A snapshot at every idle point.** Each codemode case of the corpus and each program
  of [`tests/snapshot/programs/`](../../tests/snapshot/programs/) (one per kind of state:
  activations, generators, classes, promise combinators, binary data, cycles) is
  snapshotted at every idle point and continued in a fresh VM, from each point alone and
  in a chain through all of them. The transcript must equal the uninterrupted run's, and
  nothing may be refused. The CLI's tests run the same programs through snapshot files,
  and the host package's tests suspend and resume through the `Sandbox`.
- **A negative control.** A loader made to lose an array's elements must make that check
  fail, which shows the check sees what it compares.
- **The waiting functions' bytecode.** [`tests/snapshot/frame-bytecode.txt`](../../tests/snapshot/frame-bytecode.txt)
  pins the bytecode hash of every corpus function that can hold a frame at an idle
  point, so a compiler change that would make waiting snapshots refused is a visible
  decision.
- **Another build.** [`scripts/snapshot-perturb.sh`](../../scripts/snapshot-perturb.sh)
  writes the corpus's snapshots, builds a copy of the tree whose builtins order their
  record fields differently and give their state constants other values, and loads
  every snapshot into it. Each must continue as the copy's own run does, or be refused.

## Other independent references

Several parts of djs are tested against a second implementation or an external
reference:

- **The builtins against QuickJS's natives.** djs-bgen's behavior test runs the
  generated prelude inside `qjs` next to QuickJS's own builtins and compares results,
  errors and the order of proxy traps.
- **The wire format and the reader across languages.** Values encoded in TypeScript are
  decoded in Rust, and heap images written by Rust are read in TypeScript
  ([the wasm boundary](host.md)).
- **The type eraser against ts-blank-space.** `djs strip-types` must blank out types
  exactly as ts-blank-space does, on a curated set
  ([`tests/strip-types/`](../../tests/strip-types/)) and, with
  [`scripts/strip-types/oracle.sh`](../../scripts/strip-types/oracle.sh), on
  TypeScript's own sources and conformance tests.
- **The image verifier against corrupt images.** A test flips, truncates and overwrites
  bytes of a heap image with most cell kinds in it; loading must return an error or a
  valid heap, never panic or read outside the arena.
- **Images of another build.** A test changes an image's build hash and expects every
  load path to refuse it ([what an image depends on](images.md#what-an-image-depends-on)).
- **The builtin prefix.** Debug builds can arm a write barrier that panics on any write
  to the base image's cells. It is armed for every VM with frozen builtins and for the
  corpus's codemode cases, whose scripts never change a builtin.

## The gate

Every change runs through one gate, [`scripts/gate.sh`](../../scripts/gate.sh), before
it reaches `main`. It runs formatting and clippy (natively, for wasm32 and on every
feature combination that ships), the unit and integration tests, the `no_std` wasm32
build, `djs-docs check` for this guide (which reruns its examples), the host package's
tests, native-versus-wasm images, the cross-language wire and reader checks, the
difftest corpus under the stress modes, the snapshots at every idle point, the active
test262 group against its ratchet, and the shipped module's size and memory budgets.
Checks too slow for every change, such as the snapshots loaded into another build and
test262 with a collection at every safepoint, run in a full pass daily and before a
release.

## Benchmarks

Speed and size are measured, not gated by timing, because a timed check on a shared
machine fails at random:

- **Instructions in wasm.** [`scripts/perf/wmeasure.py`](../../scripts/perf/wmeasure.py)
  runs codemode workloads ([`scripts/perf/w/`](../../scripts/perf/w/)) in djs-wasm and in
  quickjs-wasi under node and counts the machine instructions the process retires, minus
  an empty run. Instruction counts repeat closely on a loaded machine, where times do
  not. [Status](status.md#speed-in-wasm) shows the results.
- **Components and scripts.** [`scripts/bench.sh`](../../scripts/bench.sh) runs
  [`crates/djs-bench/`](../../crates/djs-bench/) in release: the lexer, number
  conversion, regular expressions, JSON, the collector, and whole scripts from
  [`tests/bench/`](../../tests/bench/), each checked against its expected result. With
  `--record` it appends to [`tests/scores/bench.tsv`](../../tests/scores/bench.tsv), and
  `--compare` flags changes beyond the noise; numbers compare only within one machine.
- **Size.** The gate builds the shipped module and compares its gzip size with a ceiling
  in [`tests/scores/size.tsv`](../../tests/scores/size.tsv); a change that would cross
  it has to make room elsewhere or raise the ceiling deliberately.

## Where to look

- [`tests/test262.toml`](../../tests/test262.toml),
  [`tests/test262/expected-failures.txt`](../../tests/test262/expected-failures.txt):
  the groups and the ratchet; [`crates/djs-test262/`](../../crates/djs-test262/): the
  runner.
- [`tests/corpus/`](../../tests/corpus/): the difftest cases, their expected output and
  the prelude; [`crates/djs-difftest/`](../../crates/djs-difftest/): the runner and its
  stress modes.
- [`crates/djs-core/tests/e2e.rs`](../../crates/djs-core/tests/e2e.rs) and
  [`tests/data/e2e/`](../../tests/data/e2e/): the end-to-end tests.
- [`crates/djs-core/src/vm/snapshot/tests.rs`](../../crates/djs-core/src/vm/snapshot/tests.rs)
  and [`tests/snapshot/`](../../tests/snapshot/): snapshots at every idle point, the
  negative control and the bytecode pin;
  [`scripts/snapshot-perturb.sh`](../../scripts/snapshot-perturb.sh): snapshots loaded
  into another build.
- [`crates/djs-core/tests/it/verify_fuzz.rs`](../../crates/djs-core/tests/it/verify_fuzz.rs):
  the verifier against corrupt images.
- [`scripts/gate.py`](../../scripts/gate.py): every check of the gate.
- [`scripts/bench.sh`](../../scripts/bench.sh), [`scripts/perf/`](../../scripts/perf/)
  and [`scripts/size/`](../../scripts/size/): benchmarks, instruction counts and size
  attribution.

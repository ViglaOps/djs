# CLI and REPL

The `djs` command runs scripts natively, outside any wasm host: to try code, to replay a
script's tool calls from a file, to look at bytecode, and to write, inspect and resume
snapshots of waiting runs. Its REPL is a workbench for the engine, with commands for
fuel, stepping, the heap and snapshots.

> **In short.** `djs run` runs a file as a Script or a codemode body, with tool calls
> answered from a file; `djs resume` continues a snapshot and `djs describe` explains
> one; `djs disasm` and `djs strip-types` show what the compiler makes of a file.
> `djs repl` runs inputs as Scripts, and its dot-commands expose the engine.

Build it from the `djs-cli` crate: `cargo run -p djs-cli -- run file.js`, or
`cargo build --release -p djs-cli` for a `djs` binary. It has the wasm modules' language:
no ES modules and no `TextEncoder` ([the language](language.md#modules)).

## `djs run`

```text
djs run [--body] [--ts] [--tools answers.json] [--bind NAME=IDENTITY]
        [--snapshot-after K OUT] [--snapshot-every-idle] [--debugger OUT]
        [--gc-stress] [--suspend-every N] file.js
```

`djs run file.js` runs the file as a Script: top-level declarations are globals, and
there is no top-level `await`. With `--body` it runs as a codemode body, the way hosts
run scripts, with `await` and `return` at the top level and the parameters `tools` and
`console`. `.ts` and `.mts` files are TypeScript; `--ts` makes any file TypeScript.

Besides `console`, the run has three host globals:

- `tools`: every `tools.name(...)` is an async host call, answered from `--tools`;
- `later(v, rejected)`: an async host call answered with `v` (or rejected with it), to
  make a run wait without a tools file;
- `print(...)`: prints like `console.log`, as a sync host call.

Whenever the run is idle, with only host calls open, the oldest open call that has an
answer gets it. A call with no answer ends the run with
`djs: no answer for #4 tools.read({"path":"x"})` on stderr. A host function is named by
its identity: `tools.read` for a tool, `later`, `print`. `--bind myTool=@sdk/x#myTool`
gives a `--body` one more parameter, `myTool`, the async host function of that identity,
answered from the answers file's entry for it: a stand-in for an import a host would
provide. The flag may be repeated.

`--gc-stress` collects garbage at every safepoint and `--suspend-every N` stops the run
every N fuel and goes on; a script's output must not change under either.

Exit codes: 0 when the run succeeds; 1 for an uncaught exception (printed as
`Uncaught TypeError: ...`), an unhandled rejection or a call without an answer; 2 for a
usage or compile error.

### The answers file

`--tools answers.json` maps host function identities to lists of answers, each
`{"value": v}` or `{"error": "message"}`, optionally with the `"args"` it answers:

```json
{
  "tools.glob": [{ "value": ["src/a.ts", "src/b.ts"] }],
  "tools.read": [
    { "args": [{ "path": "src/a.ts" }], "value": "// TODO" },
    { "value": "" },
    { "error": "ENOENT" }
  ]
}
```

A call gets the first entry whose `args` equal its arguments (compared as JSON, object
keys in any order), and such an entry answers every matching call. Otherwise it gets the
next entry without `args`, and the last one repeats. Entries with `args` give the same
answers however the calls are ordered or split across runs.

## Snapshots on the command line

Idle points are numbered from 1: every stop where the run has only host calls open,
before an answer is given. At any of them the CLI can write the run as a
[snapshot](snapshots.md), with the CLI's own host functions named, not stored.

- `djs run --snapshot-after K OUT file.js` writes the snapshot to `OUT` at idle point K
  and stops. `djs resume OUT`, with the same `--tools`, prints the rest, so the two
  together print what the uninterrupted run prints. A run that cannot be snapshotted (one
  whose script wrote a builtin, for instance) exits with 1 and the reason. A run that
  ends before idle point K says so on stderr.
- `djs run --snapshot-every-idle file.js` snapshots at every idle point and continues in
  a fresh VM that loaded the snapshot; the output must be the same as without it.
- `djs resume file.snapshot` loads a snapshot into a fresh VM, with frozen builtins if
  the run had them, and goes on to the end, like `run`. Its open calls keep their ids;
  the tools the run made and the answers it used travel with it, so a resumed run gets
  the answers the uninterrupted run gets. `resume` takes `run`'s flags except `--bind`.
  A file that is not a snapshot, or does not load (a waiting function whose bytecode
  differs in this build, a host value the CLI lacks), exits with 2 and
  `djs: cannot load FILE: ...`.
- `djs describe file.snapshot` says what a snapshot holds: each open call and the
  activations waiting on it, with their source lines and variables, then what a loading
  djs must have, the size, and every record. `--json` writes it as JSON for tools
  ([describing a snapshot](snapshots.md#describing-a-snapshot)).

### `debugger;` pauses

With `--debugger OUT`, a `debugger;` statement in an async function, or at the top level
of a `--body`, is a pause: the run waits there as on a tool call. At the first pause the
run is written to `OUT` and stops with exit code 0, what it printed so far on stdout and
where it paused on stderr. `djs resume OUT` goes on to the end; `djs resume --debugger
OUT OUT` goes on to the next pause and writes it to `OUT` again, so a run can be stepped
pause by pause:

```text
$ djs run --debugger p.snapshot loop.js
step 1 1
djs: paused at loop.js:6:5, wrote p.snapshot
$ djs resume --debugger p.snapshot p.snapshot
step 2 3
djs: paused at loop.js:6:5, wrote p.snapshot
$ djs resume p.snapshot
step 3 6
total 6
```

Without `--debugger`, `debugger;` does nothing.

A snapshot copied from one of this site's live examples at a pause (as base64, decoded
with `base64 -d > pause.snapshot`) loads in the CLI too, since those runs use only
`console` and `debugger` ([the same steps as host
code](snapshots.md#the-same-steps-as-host-code)). A snapshot of `djs run` does not load
on the site: it names `tools`, `print` and `later`.

## `djs disasm` and `djs strip-types`

`djs disasm [--body] file.js` prints the bytecode of a JavaScript file and of every
function in it, as the [compiler](compiler.md) emits it, with source positions and the
names of locals; it does not read TypeScript. `djs strip-types file.ts` prints a
TypeScript file with its types blanked out, the way the compiler sees it
([TypeScript](typescript.md#djs-strip-types)).

## The REPL

```text
djs repl [--ts] [--frozen] [--debugger] [--tools answers.json] [--gc-stress] [--no-history]
```

The REPL runs each input as a Script, so declarations persist from one input to the
next, and prints its value:

```text
> let o = {a: [1, 2], m: new Map([[1, 'x']])}
> o
{ a: [ 1, 2 ], m: Map(1) { 1 => 'x' } }
> await Promise.resolve(42)
42
```

**Inputs.** An incomplete line (an open bracket, template or comment) prompts `...` for
more; Ctrl-C drops it. Top-level `let`, `const` and `class` live in the global lexical
scope and `var` and functions on the global object, so declaring a `let` again is a
`SyntaxError`, as between two Scripts. An input prints its completion value, except the
`undefined` of a declaration. An input that starts with `{` is an object literal, as in
node. `--ts` (or `.ts on`) parses inputs as TypeScript.

**Top-level `await`.** An input with `await` that is not a valid Script runs as an async
body whose declarations become globals. The rewrite has gaps: a `const` stays assignable,
a statement with `await` prints no value, and a name declared by an input that throws
stays declared as `undefined`.

**Output.** Values print in the style of node's `util.inspect`, read straight from the
heap: no script code runs to print them, so getters show as `[Getter]` and proxies as
their target and handler. An uncaught error prints as `Uncaught Name: message` with its
stack.

**Editing.** The usual line-editing keys, history with Up and Down, and Tab, which
completes globals and properties after a dotted path. Completion reads data properties
from the heap and runs no getter or proxy trap. History is kept in `$DJS_HISTORY`, else
`~/.djs_history` (the last 1000 lines); `--no-history` turns it off. Ctrl-C stops a
running input at the end of its fuel slice of a million units, about a millisecond of a
tight loop, and the globals stay.
When stdin is not a terminal, the REPL reads lines with no prompt and prints only
results.

> **Trade-off.** A line editor of its own over a library. A thread hands keys to the
> REPL between fuel slices, so Ctrl-C arrives as a key while a script runs, and the CLI
> needs no dependency for it. The cost: characters count as one column each, long lines
> that wrap redraw imperfectly, and without `stty` the REPL falls back to line mode.

### Commands

| command | does |
| --- | --- |
| `.help`, `.exit` | the list; leave (Ctrl-D on an empty line too) |
| `.load <file>` | run a file as one input |
| `.ts [on\|off]` | parse inputs as TypeScript |
| `.disasm <code>` | the bytecode of the function `code` evaluates to, with its nested functions, or of `code` itself, compiled and not run, when it is not an expression |
| `.complete <text>` | the Tab completions for `text` |
| `.fuel [n\|off]` | the fuel the last input used and the limit; with `n`, stop inputs after `n` fuel |
| `.time [on\|off]` | print wall time and fuel after each input |
| `.suspend-every [n\|off]` | run inputs in slices of `n` fuel and print the fuel so far and the innermost frame at each stop |
| `.step [n\|off]` | pause running inputs every `n` fuel (default 1000) at a `step>` prompt: Enter runs the next slice, `c` to the end, `bt` prints the frames, `fuel` the fuel so far, `q` stops |
| `.gc` | collect garbage; the arena's size before and after |
| `.heap [sections]` | the heap report ([below](#the-heap-report)) |
| `.pending` | the open tool calls and `debugger;` pauses, with the input that made each and where it waits |
| `.resolve <id> <json>`, `.reject <id> <message>` | answer call `#id` |
| `.bt [id\|all]` | the suspended functions waiting on call `#id`, or all of them, with the source line and their bindings |
| `.continue [id]`, `.c [id]` | continue a `debugger;` pause in place: the oldest, or `#id` |
| `.abort` | drop the paused input and everything else in flight; the globals stay |
| `.snapshot [file]` | write the session as a snapshot (default `session.snapshot`) |
| `.restore <file>` | replace the VM with a fresh one that loaded a snapshot |
| `.clear` | a fresh VM |

### Tools and waiting inputs

The REPL has a global `tools`: `tools.name(...)` is an async host call that stays open
until it is answered, by hand with `.resolve` and `.reject`, or from `--tools
answers.json`. An input that waits on a call does not block the prompt: the call prints
as `[waiting]`, later inputs run, and when the input settles, its value prints with its
label.

```text
> const r = await tools.read({ path: "a.ts" })
[waiting] #2 tools.read({"path":"a.ts"})
> .pending
#2 tools.read({"path":"a.ts"})  input 1, at repl:1:11
> .resolve 2 "export const x = 1;"
> r.length
19
```

Call ids count every host call, including `console.log` and the one that makes a tool's
function on its first use. Answers are applied one at a time, in the order given.

### Snapshots and `debugger;` in the REPL

`.snapshot s.snapshot` writes the session as a [snapshot](snapshots.md): its globals and
everything in flight (open calls, suspended functions, waiting inputs). `.restore
s.snapshot` replaces the VM with a fresh one that loaded it, with the open calls under
their ids and the waiting inputs under their labels:

```text
> let out = []; tools.read({ path: 'a' }).then(v => out.push(v)); 0
[waiting] #2 tools.read({"path":"a"})
0
> .snapshot s.snapshot
wrote 1916 bytes to s.snapshot (1 open call, 0 waiting inputs)
> .restore s.snapshot
loaded s.snapshot into a fresh VM
waiting: #2 tools.read({"path":"a"})
```

Started with `--debugger`, the REPL makes `debugger;` in an async function, or at an
input's top level, pause that input: it waits as on a tool call, and the REPL says
where.

```text
> let n = 0
> for (let i = 0; i < 3; i++) { n += i; debugger; }
[paused] #1 input 2 at repl:1:39
  for (let i = 0; i < 3; i++) { n += i; debugger; }
                                        ^
(.snapshot saves it, .c continues, .abort drops it)
> .bt 1
#1 debugger()
  async <eval> at repl:1:39 (input 2)
      for (let i = 0; i < 3; i++) { n += i; debugger; }
                                            ^
    i = 0
> .c
[paused] #2 input 2 at repl:1:39
```

While an input is paused, other inputs run as usual. `.c` continues the pause in place,
and a loop pauses again at its next iteration. To continue in a fresh VM instead, use
`.snapshot p.snapshot`, `.restore p.snapshot` (paused again at the same place) and `.c`.
`.abort`, or Ctrl-C at an empty prompt, drops the paused input with everything else in
flight. A pause at an input's top level shows the input as rewritten for top-level
`await`.

`--frozen` gives the VMs [frozen builtins](language.md#frozen-builtins), so a script
that writes one fails there rather than when the session is snapshotted.

### The heap report

`.heap` shows what is in the session's heap, compared with the base image every VM
starts from. `.heap all` shows every section, `.heap kinds,largest` picks some, and the
default is `summary,diff`.

| section | shows |
| --- | --- |
| `summary` | the image's size, live and garbage bytes, the old and young regions, and the session's own part |
| `kinds` | cells and bytes per cell kind and per object class |
| `prefix` | the builtins a script changed, by their names (`%Array.prototype%`) |
| `diff` | against the base image: cells unchanged, moved, changed, new and gone, and the largest new subtrees with their paths |
| `largest` | the largest cells and the largest retained sizes, with paths like `globalThis.cache[3].body` |
| `strings` | strings and ropes, duplicated contents, the largest strings |
| `shapes` | shapes and the most common key lists |
| `functions` | bytecode per script, closures, builtin closures |
| `session` | the run state, queued jobs, open host calls, promises, and suspended functions with their locals |

`largest`, `strings`, `shapes` and `functions` describe the session's own part: the cells
new or changed against the base. Builtins are named by their paths
(`%Array.prototype.map%`), and paths read like JavaScript where the heap allows: `.name`
for a property, `[i]` for an element, `~name` for a captured variable, `<frame>.x` for a
suspended function's local, and field names in brackets for internal cells
(`<atoms><entries>`). [Images](images.md#inspecting-a-heap) explains how the report
matches a heap against the base.

## Where to look

- [`crates/djs-cli/src/run.rs`](../../crates/djs-cli/src/run.rs): `run` and `resume`;
  [`crates/djs-cli/src/tools.rs`](../../crates/djs-cli/src/tools.rs): the answers file.
- [`crates/djs-cli/src/repl/mod.rs`](../../crates/djs-cli/src/repl/mod.rs): the REPL and
  its commands; [`crates/djs-cli/src/heap/`](../../crates/djs-cli/src/heap/): the heap
  report.
- [`crates/djs-cli/tests/`](../../crates/djs-cli/tests/): the CLI's tests, which show
  every command at work.

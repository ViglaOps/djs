# djs in pi

djs was built for pi, a coding agent, whose **codemode** lets the model write a small
JavaScript or TypeScript program that calls pi's tools, instead of calling them one at a
time. pi's released codemode runs those programs on QuickJS compiled to wasm. Its
codemode package on djs runs each one as a host-driven run of a plain `Sandbox`, and its
durable code mode keeps a waiting script as a snapshot. This page shows that setup, how
djs compares on pi's workloads, and how another agent host can do the same.

> **In short.** Every script is a [host-driven run](js-api.md#runs-the-host-drives) with
> no prelude: tools and output helpers are host functions with stable names, so no code
> of pi's sits in the VM or in a snapshot. The latest snapshot of the idle run, with its
> deliveries, is the script's state.

## Codemode on host-driven runs

- **One module.** Every codemode host in pi, the coding agent's, rollups and the durable
  code mode, loads the package's one module, which has [snapshots](snapshots.md). Hosts
  that do not persist runs never take one.
- **Tools and globals are async host functions** with names such as `tools.read`,
  `searchTools` or `@mcp/github#search_issues`, bound as the `tools` namespace, as
  globals, or as exports of host modules. The run never calls them: they show up in
  `run.calls`, and pi settles each by its id. The durable code mode runs each call as a
  nested task of its own, keyed by the call's id, so a call can outlive the process that
  issued it.
- **Output and the store are sync host functions** (`text`, `image`, `store`, `load`,
  `console.*`); their checks and limits live on pi's side. `exit()` throws `RunExit`, so
  the script cannot catch it.
- **MCP servers are host modules** (`modules`): a script imports their tools
  (`import { search_issues } from "@mcp/github"`) after reading the module's `.d.ts`,
  which pi writes from the same descriptor.
- **`ALL_TOOLS` is host data** (`values`): a snapshot names it instead of carrying the
  tool list, and the resuming process gives it again.
- **The JSON boundary** gives tools and the run's result JSON values, with a `TypeError`
  at the call for a cycle or a BigInt. `text`, `image` and `store` are left out
  (`jsonBoundary: { except }`), so `text(NaN)` prints `NaN` and `store()` reports what
  JSON cannot hold. A tool's error carries its `structuredOutput` into the script's
  `catch`.
- **The `tools` namespace** is frozen, lists its tools, reaches a tool by its own name
  too (`aliases`), and a misspelled tool throws pi's hint, with the close matches, at the
  read (`missingMember`). Builtins are frozen, and scripts compile as TypeScript.
- **A script ends when its body does.** Calls still running then are in `run.dropped`,
  and pi cancels them. Unhandled rejections are ignored: the result is what counts.
- **Steps.** Each `advance` is bounded: `yieldMs` (10 ms) keeps pi's thread responsive
  while a script computes, and pi's abort signal stops the step.

## Saving and resuming

Before a call leaves the VM, and before the script parks to wait for a person or a slow
job, the durable code mode writes the idle run as a snapshot (`run.snapshot()`), with
the output and store writes so far. A restart or a wake, maybe weeks later, loads it with
`loadSnapshot` and the same scope, finds each open call's task by its id, and goes on.
The namespaces, `ALL_TOOLS`, the JSON boundary's functions and the imported modules are
named in the snapshot and are the resuming sandbox's own, and the fuel used travels with
it. djs's tests move every harvested script of pi's through a snapshot at each of its
idle points in this setup ([`js/test/pi-setup.ts`](../../js/test/pi-setup.ts)).

Every run is deterministic from its start, and each save keeps the run's deliveries
beside the snapshot. A newer djs that compiles a waiting function differently refuses
the snapshot ([later builds](snapshots.md#later-builds)); pi then begins the script
again from its code and deliveries, and the run is back where it was
([determinism](determinism.md#when-a-snapshot-is-refused)). If that diverges too, the
call ends with an error that gives both reasons.

## pi's workloads on djs

Speed in machine instructions for the same workloads on djs-wasm and on the QuickJS
build pi uses (lower is better; "a pi-like script" is a typical codemode script):

<!-- gen:status speed -->
| workload | djs-wasm | quickjs-wasi | ratio |
| --- | ---: | ---: | ---: |
| tight loop | 3.9G | 15.3G | 0.26 |
| property access (prop1) | 1.5G | 5.4G | 0.28 |
| strings (split, slice, join, ...) | 1.6G | 5.8G | 0.28 |
| arrays | 5.2G | 16.3G | 0.32 |
| JSON round trips | 1.0G | 2.0G | 0.51 |
| JSON with Dates | 0.8G | 1.7G | 0.46 |
| for-of | 3.5G | 7.0G | 0.50 |
| calls | 2.1G | 3.9G | 0.53 |
| push/pop and string methods | 2.9G | 2.9G | 1.00 |
| a pi-like script | 5.3G | 6.9G | 0.78 |
| forEach | 3.6G | 5.8G | 0.62 |
| map/filter/reduce (higher-order) | 3.9G | 4.5G | 0.85 |

Machine instructions per workload (`scripts/perf/w/`), measured at edd129067f,
2026-11-21; lower is better.
<!-- /gen -->

The measurements that name pi, from `tests/scores/status.tsv`:

<!-- gen:status recorded -->
| measurement | value | measured at |
| --- | ---: | --- |
| `speed/pi-like/djs-wasm` | 5341.6 | edd129067f, 2026-11-21 |
| `speed/pi-like/qjs-wasi` | 6875.1 | edd129067f, 2026-11-21 |
<!-- /gen -->

## Wiring up another agent host

An agent host that wants djs for its codemode builds on the `Sandbox` the same way:

1. Make each tool an async host function with a name such as `tools.search`, so a
   script can run several at once (`Promise.all(queries.map(tools.search))`). Bind them
   as a `tools` namespace or as exports of host modules
   ([host functions](js-api.md#host-functions)).
2. Make helpers that only record output, such as `text(...)`, sync host functions: they
   are cheap and keep the order of output.
3. Choose a heap cap, a fuel budget and a slice ([limits](limits.md)), and bound each
   step of a host-driven run with a signal, a fuel budget and yields to your event loop
   ([bounded steps](js-api.md#runs-the-host-drives)).
4. Use `frozenBuiltins` instead of a lockdown in a prelude: a script that writes a
   builtin fails at the write, and the run stays one a snapshot can hold.
5. Use `jsonBoundary` to give tools JSON without a prelude that stringifies arguments
   ([the JSON boundary](js-api.md#the-json-boundary)).
6. To persist runs, drive them yourself: when the agent must wait long, write the idle
   run as a snapshot with the open calls' state and load it later
   ([snapshots](snapshots.md)). Make the run deterministic and keep its deliveries, so a
   snapshot a newer djs refuses can be run again from its script
   ([determinism](determinism.md#when-a-snapshot-is-refused)).

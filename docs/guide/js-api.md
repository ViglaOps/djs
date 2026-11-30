# JavaScript API

A host uses djs through the `@earendil-works/djs` package: the `Sandbox` class over the
djs-wasm module. Each sandbox is its own wasm instance with one VM, so sandboxes share
nothing and a fault in one cannot touch another.

> **In short.** `Sandbox.create(options)` makes a sandbox; `run` and `runAsync` run a
> codemode body and return its result as a host value. Host functions, modules and data
> are given by name in the options. For runs that wait on tools, `begin` hands every
> async call to the host, and an idle run can be written as a [snapshot](snapshots.md)
> and continued in another sandbox.

## Installing

```sh
npm install @earendil-works/djs
```

The package has no dependencies and carries the wasm module itself:
<!--n wasm/bytes mb-->1.2 MB<!--/n-->, <!--n wasm/gzip kb-->499 KB<!--/n--> with gzip.
Every host uses that one module, with [snapshots](snapshots.md) in it. The module has no
imports, so it runs in node 20 or newer, Bun, Deno, browsers and web workers. The entry
point, `@earendil-works/djs`, exports the whole API; the wire encoder and the heap reader
it uses are internal.

## Loading the module

```ts
import { Sandbox, SandboxError, loadModule } from "@earendil-works/djs";

const module = await loadModule();                       // compiled once, cached
const sandbox = await Sandbox.create({ module });
```

`loadModule(location?)` compiles djs-wasm once and caches the `WebAssembly.Module`; every
sandbox gets its own instance of it. Without a location it compiles the package's own
module, once per process. `Sandbox.create` loads that module itself when no `module` is
given. The constructor, `new Sandbox(options)`, is synchronous and needs a module that is
already compiled.

The package's module comes with its code: the JavaScript carries it, gzipped, as base64,
and inflates and compiles it on first use (about 5 ms in node and Bun). So the package
works unchanged in every bundler, for every target: esbuild, Bun (also
`bun build --compile`), rolldown, Vite, webpack, for node and for browsers, with no
plugin, no asset to copy and no path to set. Cloudflare Workers cannot compile wasm from
bytes at run time; there the package's `workerd` export condition, which Wrangler picks,
imports the package's `wasm/djs.wasm` instead, and Wrangler uploads it as a module of the
Worker. The embedded module makes a bundle about 650 KB larger.

`@earendil-works/djs/core` is the same API without the package's module: nothing it
imports carries the module, so its bundles stay small, and in a Worker Wrangler uploads no
`.wasm` for it. It is for code that gets a compiled module from elsewhere: a worker thread
the host hands the `WebAssembly.Module` it compiled once, a page that fetches the `.wasm`
file, a Worker that only talks to sandboxes running somewhere else. There every sandbox
needs its module: `Sandbox.create({ module })`, `new Sandbox({ module })`, with the module
from `loadModule(location)` or from the host.

`loadModule(location)` loads another module, or the package's `wasm/djs.wasm` from a place
the host chooses, and caches it by location. A location is a path or a URL. node, Bun
and Deno read a path or a `file:` URL from disk (Deno needs `--allow-read` for it);
anything else is fetched. The package's own module needs no permission. Pass the module on: `Sandbox.create({ module: await loadModule(url) })`.

The entry point finds its module through the package's import `#module`. Bundlers and
node resolve it from the package manifest; a browser that loads the package's files
as they are, with an import map, needs `#module` in the map as well, mapped to the
package's `dist/module-embedded.js`.

## Creating a sandbox

All options are optional:

| option | what it does |
| --- | --- |
| `module` | the compiled djs-wasm module; default `loadModule()` |
| `functions`, `asyncFunctions` | the host functions, by name ([below](#host-functions)) |
| `globals` | where scripts find them as globals ([below](#host-functions)) |
| `modules` | the host modules bodies import, resolved by specifier ([below](#host-modules)) |
| `values` | host data bound as frozen globals ([below](#host-data)) |
| `jsonBoundary` | convert what crosses to the host as JSON would ([below](#the-json-boundary)) |
| `missingMember` | the error a read of a member a namespace lacks throws ([below](#namespaces)) |
| `aliases` | more member names of a namespace's functions ([below](#namespaces)) |
| `console` | receives `console.log`, `info`, `warn`, `error` and `debug`; default the host's `console` |
| `memoryLimit` | the heap cap in bytes; default 4 GiB ([limits](limits.md#memory)) |
| `fuelSlice` | fuel per step: how often the host gets control back; default 1,000,000 |
| `maxFuel` | the fuel budget of one run, after which it fails; default none |
| `interrupt` | a function the VM calls about every 64K units of work (and before each slice); once it returns true the run fails `aborted` at once, inside a long builtin too; default none |
| `now` | the clock `Date` and `performance.now()` read: a fixed time or a function; default the host's wall clock with sub-ms precision |
| `timeZoneOffset` | the local time zone in minutes east of UTC; default the host's |
| `randomSeed` | the seed of `Math.random`; default from `crypto.getRandomValues` |
| `deterministic` | `{ startedAt, seed }`: repeatable runs ([below](#deterministic-runs)) |
| `unhandledRejections` | `"warn"` (default), `"throw"` or `"ignore"` |
| `frozenBuiltins` | the builtins behave as frozen ([the language](language.md#frozen-builtins)) |
| `typescript` | compile scripts as TypeScript ([TypeScript](typescript.md)) |
| `debugger` | `debugger;` in an async function pauses the run ([below](#runs-the-host-drives)) |

Everything a sandbox can call comes from its options: functions cannot be added to a
sandbox that exists.

## Running code

```ts
const sandbox = await Sandbox.create();
sandbox.run("return a + b", { a: 40, b: 2 });            // 42
await sandbox.runAsync("const r = await fetchJson(url); return r.items.length", { url });
```

`run(code, params, { filename })` runs `code` as a codemode body: the body of an async
function whose parameters are the keys of `params`, so `await` and `return` work at the
top level. It returns what the body returns, as a host value, with a returned promise
unwrapped. `filename` names the script in stack traces (default `sandbox.js`). `run` is
synchronous, so its host functions must return synchronously too. `runAsync` awaits host
functions that return promises, and lets async host functions run concurrently while the
script goes on.

Both are loops over a [run the host drives](#runs-the-host-drives). When the script has
nothing left to do but wait, the sandbox calls the async host functions it called,
settles each call with the result, and lets the script go on. The run ends when the
body's result settles. Async calls still running then are dropped and their results
ignored; a script that wants a call finished awaits it.

A sandbox runs one thing at a time and keeps its state between runs: what a script puts
on `globalThis` is there for the next one. `dispose()` releases the instance; a disposed
sandbox throws on every use.

## Host functions

A host function has a **name** chosen by the host, such as `tools.read`, `log` or
`@sdk/our-stuff#myTool`. The name identifies it in calls, journals and snapshots. Where a
script finds the function is a separate choice.

```ts
const sandbox = await Sandbox.create({
  functions: { "tools.add": (a, b) => (a as number) + (b as number) },
  asyncFunctions: { "tools.read": async (path) => fs.readFile(path as string, "utf8") },
});
sandbox.run("return tools.add(40, 2)");                  // 42
await sandbox.runAsync("return (await tools.read('a.txt')).length");
```

A **sync host function** (`functions`) runs while the script waits at the call, and its
return value is the call's result. Under `runAsync` (and `advance`) it may return a
promise: the script still waits at the call, for the promise's value, and a rejection
throws at the call as a throw of the function would. Under `run` a promise is an error. An **async host function** (`asyncFunctions`) returns a promise in the
VM at once and the script goes on, so several calls can be open together, as in
`Promise.all(paths.map(tools.read))`. Their results are applied one at a time in the
order they settle, each when the script has nothing else to run
([determinism](determinism.md)).

An argument the host cannot read, such as a cycle, fails the call before the function
runs: a sync call throws `TypeError: argument 1: cyclic value at $.self`, an async one
returns a promise rejected with it. `console` gets the reason as text instead.

**Where scripts find them.** By default a name like `tools.read` makes a global
namespace object `tools` with a member `read`, a name that is an identifier becomes a
global of that name, and `console` is a namespace like `tools`. `globals` replaces that
rule with an explicit table from global name to function or namespace name. A function
with no global, such as `@sdk/our-stuff#myTool`, is one scripts [import](#host-modules):

```ts
const sandbox = await Sandbox.create({
  functions: { "@sdk/our-stuff#myTool": (x) => `tool(${x})` },
  modules: (spec) => (spec === "@sdk/our-stuff" ? { exports: { myTool: "@sdk/our-stuff#myTool" } } : undefined),
});
sandbox.run(`import { myTool } from "@sdk/our-stuff"; return myTool('x')`);   // "tool(x)"; no global myTool
```

The globals the sandbox binds (functions, namespaces, `values`, the `globals` table) are
read-only and cannot be deleted: `globalThis.tools = null` throws a `TypeError` in a
codemode body, which is strict code. Globals that scripts make are ordinary.

**Errors with data.** An error a host function throws, or an async one rejects with,
reaches the script as an `Error` of the same kind (`TypeError`, `RangeError`, else
`Error`) with its message and with the host error's own enumerable properties other than
`name`, `message` and `stack`. A tool's `{ code, structuredOutput }` is there in the
script's `catch`. A property the wire cannot carry, such as a function, is left out.
A sync function's error gets the stack of the call that failed, recorded as `new Error`
there would record it (`Error.prepareStackTrace` included): the script's `e.stack`, and
the run's error when nothing catches it, read `at f (codemode.js:2:8)` down to the
script's top level. An async function's rejection has no stack: by the time it is
applied, the frames that made the call may be gone.

**Ending the run.** A host function that throws `new RunExit(value)` ends the run where
it is: the script cannot catch it and no `finally` runs. `run` and `runAsync` return
`value`, and a host-driven run is `done` with `exited` set. This is how an agent's
`exit()` helper is written. An async host function may throw or reject with it too; the
run ends when that result would be applied.

### Namespaces

A namespace such as `tools` or `console` is an object with a null prototype and its
functions as enumerable members in the order they were defined, so `Object.keys(tools)`
lists them and `tools.toString` is `undefined`. The sandbox freezes it before any script
runs. Two options shape it:

```ts
const sandbox = await Sandbox.create({
  asyncFunctions: { "tools.my_tool": myTool, "tools.read": read },
  aliases: { "tools.my_tool": ["my-tool"] },
  missingMember: (ns, member) => `${ns}.${member} does not exist. Available: ${known(ns).join(", ")}.`,
});
await sandbox.runAsync(`return tools["my-tool"] === tools.my_tool`);  // true
await sandbox.runAsync(`return tools.Read("a.txt")`);  // threw: TypeError: tools.Read does not exist. Available: ...
```

- `aliases` gives a member more names that are not identifiers, such as a tool named
  `my-tool` that scripts also reach as `tools.my_tool`. Each alias follows its member
  among the namespace's keys and holds the same function, which calls, journals and
  snapshots still name `tools.my_tool`.
- `missingMember(namespace, member)` answers a read of a member the namespace lacks: the
  read throws a `TypeError` with the returned message, instead of giving `undefined` and
  failing later with `not a function`. Returning `undefined` lets the read give
  `undefined`. Symbols, `Object.prototype`'s member names, `then` and `toJSON` are never
  asked about, so `await`, `JSON.stringify` and `in` behave as usual. The namespaces are
  then proxies over their frozen member objects. It applies to the namespaces of dotted
  names, `console` included, not to `values` or the namespaces of host modules.

### Host modules

A body can import host functions from modules the host defines
([imports in a body](language.md#imports-in-a-body)). The `modules` option resolves a
specifier to the module's exports. The sandbox asks it once per specifier, only for those
the scripts import, so a host with a hundred tool servers lists none up front:

```ts
const asyncFunctions = {};
for (const [spec, server] of mcpServers) {                 // "@mcp/github"
  for (const t of server.tools) asyncFunctions[`${spec}#${t.name}`] = (args) => server.call(t.name, args);
}
const sandbox = await Sandbox.create({
  asyncFunctions,
  modules: (specifier) => {
    const server = mcpServers.get(specifier);
    if (server === undefined) return undefined;            // Cannot find module
    return { exports: Object.fromEntries(server.tools.map((t) => [t.name, `${specifier}#${t.name}`])) };
  },
});
await sandbox.runAsync(`
  import { search_issues } from "@mcp/github";
  return (await search_issues({ q: "snapshots" })).length;
`);
```

Each export names a host function, namespace or value of the sandbox, such as
`"@mcp/github#search_issues"` or `"tools.read"`; the function keeps that name in calls
and snapshots. An unknown module or export is a `syntax` error with its position:
`SyntaxError: Cannot find module '@mcp/nope'`, `line` 1, `column` 19. The imported names are the body's
parameters after `params`, so a name cannot be both. A namespace import
(`import * as linear from "@mcp/linear"`) gives one frozen object per specifier with
every export as a member; a specifier that is also the name of a namespace such as
`tools` cannot be imported as a namespace. A sandbox that loads a snapshot resolves the
module namespaces the snapshot names through the same `modules`.

The same table can serve the scripts' documentation. A host that lets the model read a
virtual `.d.ts` file per module writes it from the table, so what the model reads and
what the sandbox binds cannot drift (djs never reads `.d.ts` text):

```ts
interface ToolSpec { name: string; params: string; result: string; doc: string }
const servers = new Map<string, ToolSpec[]>([
  ["@mcp/github", [{ name: "search_issues", params: "{ q: string }", result: "{ title: string }[]", doc: "Searches issues." }]],
]);

/** What `cat node_modules/@mcp/github/index.d.ts` shows the model. */
function declarations(specifier: string): string | undefined {
  return servers.get(specifier)?.map((t) => `/** ${t.doc} */\nexport function ${t.name}(args: ${t.params}): Promise<${t.result}>;`).join("\n");
}

const sandbox = await Sandbox.create({
  asyncFunctions: Object.fromEntries([...servers].flatMap(([spec, tools]) =>
    tools.map((t) => [`${spec}#${t.name}`, (args) => callTool(spec, t.name, args)]))),
  modules: (specifier) => {
    const tools = servers.get(specifier);
    return tools && { exports: Object.fromEntries(tools.map((t) => [t.name, `${specifier}#${t.name}`])) };
  },
});
```

### Host data

`values` binds host data as globals. Each value is copied in, deep-frozen, and is a host
value of its name like a namespace, so a module can export it too. A list of the tools a
script may call is the typical one:

```ts
const sandbox = await Sandbox.create({ values: { ALL_TOOLS: tools.map(({ name, description }) => ({ name, description })) } });
```

A snapshot refers to such data by name instead of writing it, so the loading sandbox
must be given the same values. An object the script took out of them (`ALL_TOOLS[0]`)
is named by its path. A name that is also a host function's or namespace's, or a global
the sandbox binds, is a `misuse` error.

### The JSON boundary

By default values cross to the host as the reader reads them, so a `Date` or a `Map` in
an argument arrives as one ([values out](#values-in-and-out)). With
`jsonBoundary: true`, the arguments of every host function call and every run's result
are converted inside the VM as `JSON.parse(JSON.stringify(value))` would: `toJSON` is
called, a `Date` becomes its ISO string, a `Map` `{}`, and `undefined` and functions are
left out of objects; an `undefined` argument stays `undefined`. A value JSON cannot
carry, such as a cycle or a BigInt, fails at the call as an unreadable argument does,
and the host function is not called. A result that cannot be converted fails the run. A
thrown value that is not an `Error` is converted too, to `undefined` if JSON cannot
carry it.

`console` is not converted, and neither are the functions `jsonBoundary: { except:
[...] }` lists by name: output and storage functions that format values themselves see
`NaN` or a function as what it is.

The conversion runs in functions the sandbox makes in the VM, one per host function,
which scripts see in its place. A snapshot names them like the host functions, so the
conversion's code is never in a snapshot. They capture the builtins they use when the
sandbox is made, so a script that replaces `JSON.stringify` does not change what the
host receives.

## Values in and out

**In.** Parameters, `values` and host function results go into the VM in a compact
binary format that it decodes in one pass ([the wire format](host.md#values-in-the-wire-format)).
It carries `undefined`, `null`, booleans, numbers, strings, arrays (holes included),
`Uint8Array`s as raw bytes, and plain objects (prototype `Object.prototype` or `null`;
their own enumerable string keys). Anything else is a `TypeError` that names its path:
`cannot encode Map at $`, `cannot encode a function at $.a[1]`, and a cycle is one too.
`toJSON` is not called.

**Out.** Results, arguments of host calls and thrown values are read straight out of
the VM's memory, without running any code in the VM
([the reader](host.md#values-out-the-reader)):

| VM value | host value |
| --- | --- |
| primitives | the same (`-0`, `NaN` and `undefined` included); a BigInt as `bigint` |
| plain objects, class instances | plain objects of their own enumerable string-keyed data properties |
| arrays | arrays, with their holes |
| typed arrays | copies, of the same type |
| errors | host `Error`s with the VM error's `name`, `message`, `stack` and `cause`, and its own enumerable data properties |
| `Date`, `Map`, `Set` | a `Date` of the same time; a `Map` or `Set` of the entries, each read like the rest |
| functions, symbols, other objects | `Opaque` markers (exported by the package), with the object's class name or the symbol's description |

The result is a tree like JSON: an object referenced twice is read twice, a cycle is a
`TypeError` naming its path, and a value budget turns a blow-up (a small structure
referenced many times) into an error. An error's `name` and `message` are read from the
data properties of the error or its prototypes; an accessor would have to run code, so
the name is then `Error` and the message empty. Its `stack` is what scripts see as
`e.stack`:

```ts
try {
  sandbox.run("function f() { throw new TypeError('boom'); }\nf()");
} catch (e) {
  const v = (e as SandboxError).value as Error;          // v.name "TypeError", v.message "boom"
  console.log(`${v.name}: ${v.message}\n${v.stack}`);   // TypeError: boom\n    at f (sandbox.js:1:35)\n    at <eval> ...
}
```

`console`'s methods get their arguments the same way, except that a value with no host
form arrives as the text `[Function]`, `[WeakMap]` and so on.

> **Trade-off.** Reading the VM's memory over serializing in the VM. A read takes less
> time than the VM alone needs to make JSON: <!--n wire/read-vs-json-objects .1-->1.5<!--/n--> times less for many small objects, <!--n wire/read-vs-json-text .0-->9<!--/n--> times
> less for non-ASCII text, and a 1 MiB string reads at memory-copy speed. The cost: no
> sharing or identity crosses the boundary, only data.

## Errors

Everything that goes wrong in a run is a `SandboxError` with a `kind`, a `message` and,
for an exception, the thrown `value`:

| kind | when | the sandbox afterwards |
| --- | --- | --- |
| `threw` | the script threw, or its promise rejected; `message` is the error's display text (`TypeError: bad`), `value` the thrown value as a host value | usable |
| `syntax` | the code did not compile, or imports an unknown module or export; `message` says why (`SyntaxError: ...`), `line` and `column` (from 1) say where | usable |
| `fuel` | the run used up `maxFuel` (`out of fuel after N units`), or a step its own budget | usable |
| `aborted` | a step's `signal` was aborted ([runs the host drives](#runs-the-host-drives)), or the `interrupt` callback asked to stop | usable |
| `stalled` | the run's result is a promise that nothing left can settle: no job, no open host call | usable |
| `memory` | the host could not provide memory below the cap, or a host-side allocation failed | usable |
| `trap` | the engine trapped: a bug, never something a script can cause | unusable |
| `misuse` | the API was used wrongly: a run already in progress, a snapshot of a run that holds what snapshots refuse, a snapshot that does not load | depends |
| `diverged` | a re-run or a replay did not do what the recorded run did ([deterministic runs](#deterministic-runs)) | usable |

Reaching the heap cap is not a `memory` error: the script gets a catchable
`InternalError: out of memory`, and only if it does not recover is the run `threw`
([limits](limits.md#memory)).

A promise rejected with no handler, once the job queue is empty, is reported as QuickJS
reports it. With `unhandledRejections: "warn"` its reason goes to `console.warn` as
`Possibly unhandled promise rejection: Error: lost`; `"throw"` fails the run; `"ignore"`
drops it.

## Limits

`maxFuel` bounds a run's work, `memoryLimit` its heap, and the VM bounds its own stack;
[limits](limits.md) explains each. `fuelSlice` sets how often the host gets control back.
`maxFuel` is exact: the last slice is cut to what is left of it, and a builtin whose
work would pass it (a sort, a split, `JSON.parse`) stops inside, with the budget used
exactly.

```ts
const sandbox = await Sandbox.create({ maxFuel: 10_000_000, fuelSlice: 100_000, memoryLimit: 64 << 20 });
try {
  sandbox.run("while (true) {}");
} catch (e) {
  if (e instanceof SandboxError && e.kind === "fuel") console.log(e.message); // out of fuel after 10000000 units
}
```

## Runs the host drives

A host that wants to handle every async call itself, for instance in a durable queue of
its own, drives the run:

```ts
const run = sandbox.begin(code, params, { filename: "job.js" });
while (run.state === "idle") {
  for (const call of run.calls) queue.add(call);         // { id, fn, args }
  const { id, ok, value } = await queue.nextResult();
  run.settle(id, { ok, value });
  await run.advance();                                   // to the next idle point
}
if (run.state === "done") use(run.value);
else throw run.error;
```

`begin` runs the body to its first idle point and never calls async host functions:
`run.calls` lists them, oldest first, as `{ id, fn, args }`. `settle(id, { ok, value })`
delivers an outcome; `advance()` runs to the next idle point or the end, applying the
settled results one at a time in the order they were settled. Sync host functions are
still called as the script calls them. Settling a call with
`{ ok: false, value: new RunExit() }` ends the run as a host function's `RunExit` does.

`run.state` is `"idle"`, `"done"` (with `value`) or `"threw"` (with `error`). The run is
done as soon as the body's result settles, also while calls are open: `run.dropped` lists
those for the host to cancel, and settling one afterwards does nothing.

```ts
const run = sandbox.begin("tools.log('started'); return 'x'");
run.state;                                  // "done", run.value "x"
for (const call of run.dropped) cancel(call.id);
```

`maxFuel` bounds the run over all its steps, and `run.fuelUsed` says how much it has
used.

**Pauses.** With the `debugger` option, a `debugger;` statement in an async function
awaits a call of the async host function `debugger`, listed in `run.calls` like any
other, so the run is idle there and can be snapshotted; settling the call goes on. `run`
and `runAsync` call the option's function, or with `debugger: true` go on at once.
Without the option, `debugger;` does nothing.

**Bounded steps.** A step can be bounded, so that a script that computes for long does
not hold the host:

```ts
const run = sandbox.begin(code, params, { start: false });   // state "ready": nothing ran yet
await run.advance({ signal, fuel: 50_000_000, yieldMs: 10 });
```

- `signal`, an `AbortSignal`, is checked before every fuel slice; once it is aborted the
  step fails with kind `aborted`.
- `fuel` is the step's own budget, beside the run's `maxFuel`; past it the step fails
  with kind `fuel`.
- `yieldMs` lets the host's event loop run between slices once the step has run that
  many milliseconds since it started or last yielded, so timers and I/O on the same
  thread go on, and a `signal` can be aborted, while `while (true) i++` runs. A smaller
  `fuelSlice` makes the yields more frequent.

A step stopped by a bound ends the run: `advance` rejects with the error, the run's
state is `threw`, and the sandbox can run again. `begin` takes `signal` and `fuel` for
its first step too, but it returns synchronously and cannot yield; with `start: false`
it only compiles the body, and the first `advance` runs it.

## Snapshots

While a run is idle, `run.snapshot({ states })` writes it as a snapshot (a
`Uint8Array`), with the host's own state of each open call by id. `loadSnapshot` in a
fresh sandbox returns the run, idle and waiting on the same open calls under the same
ids, each with its `state`, for the host to settle, issue again or reject. The snapshot
carries `fuelUsed`, so `maxFuel` holds across any number of loads.

```ts
const bytes = run.snapshot({ states: { [call.id]: { jobId } } });
// later, in another process:
const again = await Sandbox.create(options);             // the same names
const resumed = again.loadSnapshot(bytes);               // resumed.calls[0].state: { jobId }
```

[Snapshots](snapshots.md) explains what a snapshot holds and what a later build can
load. What matters for the API:

- The sandbox's own values (host functions, namespaces, `values`, module namespaces, the
  JSON boundary's functions) are named, not written, so the loading sandbox must be made
  with options that give the same names ([host values](snapshots.md#host-values)). A
  name it lacks is a `misuse` error before anything is loaded. The script texts are in
  the snapshot.
- The loading sandbox must agree in `deterministic` and `frozenBuiltins`, and its build
  must compile every function the run waits in the same way. A refused load names the
  reason and leaves the sandbox unusable: dispose it.
- A run that holds a `WeakRef` or a `FinalizationRegistry`, or whose script changed a
  builtin object, cannot be snapshotted: `snapshot()` throws a `misuse` error naming
  what it met, and the run goes on
  ([what cannot be snapshotted](snapshots.md#what-cannot-be-snapshotted)).
- A snapshot is trusted input: load only snapshots you wrote.

Three methods are tools for people and need the docs module
([the module builds](host.md#the-module-builds)); the shipped module throws `misuse`:

- `sandbox.describeSnapshot(snapshot)` describes a snapshot as text: each open call, the
  activations waiting on it with their source lines and variables, what a loading build
  must have, and the records ([describing a snapshot](snapshots.md#describing-a-snapshot)).
  `djs describe file.snapshot` does the same on the command line.
- `sandbox.inspectSnapshot(snapshot)` returns the same as data (`SnapshotInspection`), as
  `djs describe --json` writes it.
- `sandbox.callSite(id)` gives `{ file, line, column }` of the `await` where the run
  waits on open call `id`, directly or through `Promise.all` and the like, or
  `undefined` when nothing waits on it.

## Deterministic runs

When a newer build refuses a snapshot, a deterministic run is not lost: the host begins
it again from its script and the results it had, and it is back where it was
([determinism](determinism.md#when-a-snapshot-is-refused)).

```ts
const options = { deterministic: { startedAt: Date.now(), seed: 42n }, ...rest };
const sandbox = await Sandbox.create(options);
const run = sandbox.begin(code, params);
// ... the host settles calls and advances; with each snapshot it also keeps the
// deliveries recorded since the last save:
save({ snapshot: run.snapshot(), deliveries: run.takeDeliveries() });

// Later, when `loadSnapshot` refuses the snapshot: the same script, parameters and options,
// and every save's deliveries, concatenated in order.
const again = await Sandbox.create(options);
const rerun = again.begin(code, params, { deliveries });   // idle where the run was, or `diverged`
```

With `deterministic`, `Math.random` is seeded from `seed`, the time zone is UTC, weak
references are strong, and the clock starts at `startedAt` and moves only when an async
result is applied, to the time of `now` when it was settled
([deterministic mode](determinism.md#deterministic-mode)). Without it, a sandbox takes
the clock, the time zone and the seed from the host. `run.deliveries` lists the
results the run applied, in order, each with its call (`id`, `fn`, `args`), its outcome
and its clock, since `begin` or `loadSnapshot` and except those already taken.
`run.takeDeliveries()` returns the deliveries recorded since the last take and drops
them, so that the run does not hold every result in memory while the host persists them
as it goes. The takes concatenated are the run's deliveries. A snapshot does not carry
them: the host keeps those of earlier processes, and after a re-run the first take holds
the re-run's deliveries too. `begin` with `deliveries` (and without `start: false`) applies them
again, each once its call is open, and returns the run idle where the earlier one was.
A call that differs is a `diverged` error naming the first difference. No async host
function runs during a re-run; sync ones run as the script calls them, so the host stubs
those whose effects it already has. `settle(id, { ok, value, now })` settles with a
recorded clock. A deterministic run's snapshot loads only into a deterministic sandbox.

A run with a `journal` records every sync host call and its outcome, every result, and
the VM's `canonicalHash()` at every idle point. `replay(journal)` runs it again in a
fresh sandbox made the same way without calling any host function but `console`, and
checks every step:

```ts
const journal: JournalEntry[] = [];
await sandbox.runAsync(code, params, { journal });       // or begin(code, params, { journal })
await (await Sandbox.create(options)).replay(journal);   // the same result, or a `diverged` error
```

## Inspecting a sandbox

`heapSize` is the arena's size in bytes, `collect()` runs the garbage collector, and
`heapView()` returns the arena as a `Uint8Array`, valid until the next call into the
sandbox, for tools that walk the heap with the layout tables of
[`js/src/layout.generated.ts`](../../js/src/layout.generated.ts), as this site's live
examples do.

`buildHash` is the engine's build hash, 8 hex digits, the one a journal records. It
changes with the engine's sources, its builtins and its build features, so a host can
key whatever depends on how the engine runs a script by it, a cache of results for
instance. The package's own JavaScript, which converts values at the boundary, is
versioned by the package version.

## Where to look

- [`js/src/sandbox.ts`](../../js/src/sandbox.ts): the `Sandbox` and `Run` classes and
  every option, with their doc comments; [`js/src/index.ts`](../../js/src/index.ts) is
  the entry point.
- [`js/src/wire.ts`](../../js/src/wire.ts) and [`js/src/reader.ts`](../../js/src/reader.ts):
  values in and out.
- [`scripts/npm-pack.sh`](../../scripts/npm-pack.sh) and
  [`scripts/npm-test.sh`](../../scripts/npm-test.sh): how the package is built, and how
  the packed package is tested in node, Bun, Deno and a browser.
- [`js/test/`](../../js/test/): the package's tests.
- [`examples/sleep-snapshot/`](../../examples/sleep-snapshot/): a complete host that
  snapshots a waiting run and continues it in another process.

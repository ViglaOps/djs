# @earendil-works/djs

djs is a small JavaScript and TypeScript engine compiled to WebAssembly, made for running
untrusted scripts inside a host: agent tool scripts, plugins, user code. Every sandbox is
its own wasm instance with its own heap, so sandboxes share nothing. Scripts get only the
host functions you give them, run under a fuel budget and a memory cap, and a run that
waits on the host can be suspended into a snapshot and continued later in another
process.

The module's one import is the interrupt poll the Sandbox supplies, and the package has no dependencies: it runs in node (20 or newer),
Bun, Deno, browsers and web workers.

## Install

```sh
npm install @earendil-works/djs
```

## Use

```js
import { Sandbox } from "@earendil-works/djs";

const sandbox = await Sandbox.create({
  asyncFunctions: { "tools.search": async (q) => search(q) },
  maxFuel: 50_000_000,
  memoryLimit: 64 << 20,
});

// A script is the body of an async function: its parameters are the keys of the second
// argument, and `await` and `return` work at the top level.
const hits = await sandbox.runAsync("return (await tools.search(query)).slice(0, 3)", { query: "djs" });
sandbox.run("return a + b", { a: 40, b: 2 }); // 42
sandbox.dispose();
```

Options include `typescript: true` (scripts are TypeScript), `console` (where
`console.log` goes), `globals`, `deterministic` (repeatable runs) and `frozenBuiltins`.
Errors are `SandboxError`s with a `kind`: `threw`, `syntax`, `fuel`, `memory`, ...

## Snapshots

A host can drive a run itself: `begin` runs the script until it waits on async host
calls, which it lists instead of calling them, and the host settles each call and
advances the run. While the run waits, `run.snapshot()` writes it as bytes the host keeps,
and a sandbox made with the same options continues it, in this or another process. The
sandbox's host functions and values are named in it, not written.

```js
const sandbox = await Sandbox.create({ asyncFunctions });
const run = sandbox.begin(code, params);    // idle: run.calls lists the open calls
const snapshot = run.snapshot();
// later, anywhere:
const again = (await Sandbox.create({ asyncFunctions })).loadSnapshot(snapshot);
again.settle(again.calls[0].id, { ok: true, value: 42 });
await again.advance();                      // to the next idle point, or the end
```

With `deterministic`, `run.deliveries` lists the results the run applied, and
`begin(code, params, { deliveries })` runs the script again to where it was, for when a
newer djs no longer loads a snapshot. `run.takeDeliveries()` returns the ones recorded
since the last take and drops them from the run, for a host that persists them as it
goes; the takes concatenated are the run's deliveries.

## Loading the module

The package's module comes with its code, gzipped in the JavaScript, so it bundles out of
the box: esbuild, Bun (also `bun build --compile`), rolldown, Vite and webpack, for node
and for browsers, need no plugin, asset or path. `Sandbox.create` compiles it once per
process (about 5 ms in node and Bun). In Cloudflare Workers, which cannot compile wasm from
bytes, Wrangler picks the package's `workerd` condition, which imports `wasm/djs.wasm` as a
module of the Worker instead.

`loadModule(location)` loads a module from a path or URL of your choosing (the package
ships `wasm/djs.wasm` too) and `new Sandbox({ module })` uses it:
`Sandbox.create({ module: await loadModule("/assets/djs.wasm") })`. In node, Bun and Deno a
path is read from disk (Deno needs `--allow-read`); elsewhere it is fetched. Loading the
package's files in a browser without a bundler, through an import map, map `#module` to
the package's `dist/module-embedded.js` as well.

`@earendil-works/djs/core` exports the same API without the embedded module, for code that
gets its compiled module elsewhere (a worker thread handed the host's `WebAssembly.Module`,
a page that fetches the `.wasm`): its bundles carry no module, and every sandbox needs
`module` passed in.

## Documentation

The guide, with the whole API, the language djs runs, limits, determinism and snapshots:
https://earendil-works.github.io/djs/js-api.html

## License

MIT or Apache-2.0, at your option.

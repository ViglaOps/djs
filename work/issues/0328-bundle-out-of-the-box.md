# 0328: The default module bundles with no host setup (embedded, workerd)

status: done
agent: pbundle
branch: issue/0328-bundle-out-of-the-box
depends-on: -
touches: js/package.json, js/src/index.ts, js/src/sandbox.ts (defaultWasmPath/loadModule), new js/src/module-*.ts (or generated dist files), scripts/npm-pack.sh, scripts/npm-test.sh, js/pkg-test/, js/README.md, docs/guide (js-api, host/install pages)
guide: docs/guide/js-api.md "Loading the module" and any install/bundling text

## Goal (owner priority via pi: "that shit has to bundle well out of the box"; before 0.3.0)
The default `loadModule()` reads `new URL("../wasm/djs.wasm", import.meta.url)`. Once a host
bundles its JS the wasm is not next to the chunk. pi measured (prototype in /tmp/bt,
package /tmp/bt/node_modules/wasmpkg, generator /tmp/gen.cjs; run bundler checks from /tmp/bt):
- URL pattern: esbuild (node) ENOENT, esbuild (browser) fails to build (node:fs import),
  bun build ENOENT, bun --compile ENOENT ($bunfs), rolldown ENOENT; Vite emits the asset
  (browser only).
- Embedded pattern: OK in plain Node, esbuild node+browser, bun build, bun --compile,
  rolldown and Vite. Wrangler picks `workerd`: CompiledWasm module, no base64 (upload
  1141 KiB / gzip 491 KiB).

## Design (pi's proposal, agreed)
1. Generated `dist/module-embedded.js`: djs.wasm gzipped (-9) as base64 (~668 KB JS).
   Decode with `Uint8Array.fromBase64` where it exists, else atob; gunzip with
   `DecompressionStream("gzip")`; `WebAssembly.compile`. ~20 ms once per process.
2. `dist/module-workerd.js`: `import wasm from "../wasm/djs.wasm"`; return it (Workers can't
   compile from bytes; Wrangler's CompiledWasm rule makes it a compiled module).
3. Package `imports`: `"#module": { "workerd": "./dist/module-workerd.js", "default":
   "./dist/module-embedded.js" }`. No `node` condition (bundlers targeting node use it too).
4. `loadModule()` without a location, and the Sandbox's default, use `#module`, cached once
   per process. `loadModule(location)` stays for hosts that pass a file or URL; the
   default path must not import `node:fs` (esbuild browser). Decide about `DJS_WASM`
   (keep if it stays out of the default path's imports; record it).
5. Keep shipping `wasm/djs.wasm`.
- Check that what the base image / Unicode tables / elastic stack need from the module
  (custom sections, `djs_base`, module bytes vs a compiled Module) works when only a
  compiled `WebAssembly.Module` is at hand (workerd).
- In-repo runs (tests from js/src/*.ts against target/…/djs_wasm.wasm) keep working: the
  `#module` mapping must resolve in the source tree too, or the source default stays the
  file path while the package's default is `#module` (pick, record why).

## Acceptance criteria
- [x] npm-test.sh grows a bundler leg (or extends `browser`): esbuild node + browser, bun
      build, bun --compile, rolldown, Vite, Wrangler (dry-run/bundle check for the workerd
      condition), each running a smoke script from the bundle with no host setup; what
      needs network stays out of the gate (say which legs run where)
- [x] Package size before/after (tarball, unpacked) and first-load time in node/bun
- [x] README/guide: bundling works out of the box; `loadModule(location)` for hosts that
      want the file
- [x] decision recorded

## Log
- 2026-11-30: Checked the design first: the shipped module in `wrangler dev` (workerd), given as
  `import wasm from ".../djs.wasm"`: `new WebAssembly.Instance`, `customSections` (djs_base, the
  Unicode table sections) and runs/TypeScript work with only the compiled Module. Holds.
- Source default: js/package.json's `imports` map `#module` to the sources
  (src/module-workerd.ts, src/module-embedded.ts); npm-pack.sh rewrites them to dist/*.js.
  module-embedded.ts has `const GZIP_BASE64 = ""` in the repository and returns sandbox.ts's
  `loadModule()` (repository build / `$DJS_WASM`), so index.ts runs from source (huge.test.ts
  imports it); npm-pack.sh writes the data into the built file (exactly one match, checked).
  tsc resolves `#module` to the .ts natively; tsconfig.build.json needed `rootDir` for it.
- `$DJS_WASM` and `defaultWasmPath()` leave the package (D3930); `defaultWasmPath()` moved to
  env.ts for the repository (tests, benches, scripts/size import it from there).
  `Sandbox.defaultModule()` returns the module's promise, `compiledDefaultModule()` the module
  for the synchronous constructor.
- Decoding: node's web-stream gunzip costs 15 ms in a fresh process, zlib 4 ms; Bun the
  reverse (DecompressionStream 4.3, zlib 6.8). So zlib via `process.getBuiltinModule` when
  not Bun, else DecompressionStream.
- Matrix (all on the packed tarball, smoke.js incl. snapshot+load, run from an empty dir):
  esbuild node OK, esbuild browser OK (node and Chromium), bun build OK, bun --compile OK,
  rolldown OK, Vite SSR OK, Vite browser OK (Chromium), webpack OK (Chromium), native
  modules with an import map OK (needs `#module` mapped), Wrangler: dry run bundles
  djs.wasm as a module (worker.js 152 KiB, no base64), smoke passes in `wrangler dev`.
  node, bun, deno (now with no permissions at all) OK; js-tests 93/93.
- Sizes (same module): tarball 569.3 → 1,065.3 KiB, unpacked 1,447.1 → 2,101.8 KiB
  (dist/module-embedded.js 653 KiB). First use, median of 15 fresh processes (import,
  loadModule, first run; since process start): node 3.0+2.4+11.3 = 26.7 ms →
  4.9+4.5+10.7 = 30.0 ms; Bun 2.3+3.0+7.6 = 14.9 → 2.4+4.3+7.7 = 16.4 ms.
- Found and fixed on the way: npm-test js-tests (publish.yml, node 22/24) was broken on main:
  docs-live.test.ts and huge.test.ts import internal modules (skipped now), and
  determinism.test.ts reads tests/corpus/codemode-harvest (copied now).
- Guide: js-api.md "Loading the module" rewritten; js/README.md; TESTING.md npm section.

## Follow-ups
- Vite's browser build warns about a chunk over 500 kB (the embedded module); harmless, but
  users see it. A lazily imported module chunk would avoid it at the cost of robustness
  across bundlers (dynamic import); not done.
- The Vite dev server (pre-bundling) is untested; the old `optimizeDeps.exclude` advice was
  for the URL pattern and is gone from the docs.
- docs/decisions-index.md: D3930 under the npm package topic (coordinator).

## Result
The package's default module now comes from its import `#module`: embedded (gzipped
base64 in dist/module-embedded.js) by default, the package's wasm/djs.wasm as Wrangler's
compiled module under `workerd`. `loadModule()`/`Sandbox.create()` need no host setup in any
bundler; `loadModule(location)` stays for hosts that place the file. `$DJS_WASM` and
`defaultWasmPath()` are repository-only now (js/src/env.ts). Tests: npm-test.sh `esbuild`
(offline, esbuild pinned in js/package-lock.json; in the gate's npm leg), `bundlers` (Bun,
Bun --compile, rolldown, Vite SSR, Wrangler + `wrangler dev`; network; publish.yml's bun
job), `browser` adds esbuild in Chromium. D3930.

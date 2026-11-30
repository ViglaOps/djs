# 0328: The default module bundles with no host setup (embedded, workerd)

status: in-progress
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
- [ ] npm-test.sh grows a bundler leg (or extends `browser`): esbuild node + browser, bun
      build, bun --compile, rolldown, Vite, Wrangler (dry-run/bundle check for the workerd
      condition), each running a smoke script from the bundle with no host setup; what
      needs network stays out of the gate (say which legs run where)
- [ ] Package size before/after (tarball, unpacked) and first-load time in node/bun
- [ ] README/guide: bundling works out of the box; `loadModule(location)` for hosts that
      want the file
- [ ] decision recorded

## Log

## Follow-ups

## Result

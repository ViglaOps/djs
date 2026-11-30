# 0329: `@earendil-works/djs/core`: the API without the embedded module

status: done
agent: coordinator
branch: issue/0329-core-entry
depends-on: 0328
touches: js/src/core.ts, js/package.json, js/pkg-test/core.js, scripts/npm-test.sh, js/README.md, docs/guide/js-api.md, docs/decisions.md
guide: docs/guide/js-api.md

## Goal (pi, session 21ee230d)
0328's entry imports `#module` statically: pi's worker bundle (the host passes a compiled
module) grows 120 → 773 KB and each worker start +3.5 ms; Wrangler uploads djs.wasm for an
agent Worker that only uses a remote sandbox. A second export without `#module`.

## Acceptance criteria
- [x] `./core` export: Sandbox/run/snapshot API and `loadModule(location)`, nothing that
      imports `#module`
- [x] npm-test esbuild leg: a core bundle stays small (145 KB vs 400 KB limit) and runs
      with the host's module; `Sandbox.create()` without one fails
- [x] js-api.md, README, D3940

## Log
- 2026-11-30 (coordinator): core.ts re-exports sandbox.ts. esbuild core bundle 145,463 B.

## Result
`import { Sandbox, loadModule } from "@earendil-works/djs/core"`. Wrangler not re-checked
here (network leg); core imports no wasm, so there is nothing for it to collect.

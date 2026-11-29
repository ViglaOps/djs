# 0323: `sandbox.buildHash`: the engine build hash, public

status: done
agent: coordinator
branch: issue/0323-build-hash
depends-on: -
touches: js/src/sandbox.ts, js/test/sandbox.test.ts, docs/guide/js-api.md
guide: docs/guide/js-api.md

## Goal (pi, session 21ee230d)
pi-codemode's `start()`/`onStarted(fingerprint)` needs a fingerprint that changes whenever
the engine might run the same script differently: the build hash journals already
record (`djs_build_hash`, D3641), read through a public, stable API.

## Acceptance criteria
- [x] `Sandbox.buildHash` getter (8 hex digits), the value journals record
- [x] test; js-api.md

## Log
- 2026-11-29 (coordinator): the private `buildHash()` became the public getter; test
  checks the format, equality across sandboxes and the journal's `engine`.

## Result
`sandbox.buildHash`. It covers the engine (sources, prelude, features); the package's JS
glue is covered by the package version.

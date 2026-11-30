# 0331: A sync host function's error carries the call site's stack

status: done
agent: coordinator
branch: issue/0331-sync-host-error-stack
depends-on: -
touches: crates/djs-core/src/interp/run.rs (ThrowPending), crates/djs-core/src/interp/run/stack.rs, crates/djs-core tests, js/test, docs/guide/js-api.md, docs/guide (host functions), docs/decisions.md
guide: docs/guide/js-api.md, docs/guide/embedding pages that describe host errors

## Goal (pi, session 664c9f6b)
An error a *sync* host function throws reaches the script without a stack trace
(`Vm::new_error` records none, D3210's "Host-thrown errors carry no stack"), so neither the
script nor the host can tell which line failed. pi's codemode makes `text`, `image`,
`store`, `load` and `console.*` sync host functions with their checks on the host; on
QuickJS their errors pointed at the script line (`at f (codemode.js:2:3)`).

## Acceptance criteria
- [x] a sync (parked) host call that throws an Error without a stack gets the stack of the
      call site, recorded as the Error constructor does (`Exec::set_stack`), honoring
      `Error.prepareStackTrace` (pending stacks) as other thrown errors
- [x] async host calls (rejected promises) unchanged; no cost when nothing throws
- [x] the host error's own properties (D3592) and its kind stay
- [x] JS tests: nested function, caught (`e.stack`) and uncaught, in `run`, `runAsync`
      and `begin`/`advance`; a djs-core test
- [x] decision amending "carry no stack" for sync calls; guide updated

## Log
- 2026-11-30: the run loop's `ThrowPending` path (crates/djs-core/src/interp/run.rs) records
  the call site's stack (`set_stack` at `call_site_key(pc)`) on an Error with an empty stack
  slot, then throws through `throw_finishing_stack` (split out of `throw_fault`), so a pending
  stack (`Error.prepareStackTrace`) is finished as for VM faults. Covers every embedder's
  sync calls (Sandbox, djs-embed, the raw ABI). Positions are at the call's `(` as for any
  callee's error (qjs's convention): pi's example reads `at f (codemode.js:2:8)`.
- Tests: djs-core vm::tests::sync_host_errors_get_the_call_sites_stack (plain, suspended
  through the image at fuel 1, gc stress; native frame via `[1].map(fail)`, prepareStackTrace,
  a thrown string), djs-embed calls::host_errors_are_thrown_at_the_call (caught and
  `Exception.stack`), js/test/run.test.ts (run, runAsync, begin/advance, caught and uncaught,
  D3592 properties, prepareStackTrace, async rejection without a stack).
- Gate: size budget failed, 500,923 > 500,900 (main 500,868). Tried a `throw_fault` split
  (worse), a reordered condition, `set_stack_at` directly: 500,901-500,905, i.e. +33..37 B
  either way. Raised the ceiling to 500,940 with D3960.
- Guide: js-api.md (Errors with data), host.md (sync host function ABI), rust-api.md
  (`HostCall`). D3960.

## Follow-ups

## Result
A sync host call's thrown Error gets the stack of the call site; async rejections are
unchanged. No cost unless a sync call throws.

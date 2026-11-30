# 0331: A sync host function's error carries the call site's stack

status: open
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
- [ ] a sync (parked) host call that throws an Error without a stack gets the stack of the
      call site, recorded as the Error constructor does (`Exec::set_stack`), honoring
      `Error.prepareStackTrace` (pending stacks) as other thrown errors
- [ ] async host calls (rejected promises) unchanged; no cost when nothing throws
- [ ] the host error's own properties (D3592) and its kind stay
- [ ] JS tests: nested function, caught (`e.stack`) and uncaught, in `run`, `runAsync`
      and `begin`/`advance`; a djs-core test
- [ ] decision amending "carry no stack" for sync calls; guide updated

## Log

## Follow-ups

## Result

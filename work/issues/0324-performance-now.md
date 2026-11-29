# 0324: `performance.now()` and `performance.timeOrigin`

status: in-progress
agent: pperf
branch: issue/0324-performance-now
depends-on: -
touches: builtins/ (web.ts or a new performance.ts), crates/djs-core/src/interp/realm (a run-origin intrinsic if needed), crates/djs-core vm (begin/set_now), js/src/sandbox.ts (setClock, begin), crates/djs-embed (its clock), tests/, js/test/
guide: the guide page listing the globals/web APIs and determinism.md (the clock)

## Goal (pi, session 21ee230d)
pi's released codemode (QuickJS) gave scripts `performance.now()`; models' scripts use it
to time their own work. djs has no `performance` global.

## Behavior wanted
- A frozen `performance` object in the base image with `now()` and `timeOrigin`.
- Default mode: `performance.now()` is ms since the run began, from the host's clock, with
  sub-ms precision (the Sandbox passes a fractional clock; `Date.now()` stays an integer:
  check it truncates as the spec's time value requires). `timeOrigin`: the host time
  (ms since the epoch) the run began.
- Deterministic mode: the run's clock minus `startedAt`, so it moves only when a result
  is applied, exactly like `Date.now()`; `timeOrigin` = `startedAt`. pi's old tests:
  `performance.now()` is 0 at the start and 1000 after a result delivered at
  `startedAt + 1000`.
- The clock is the VM's (`Vm::set_now`, set per slice and around host calls), so
  `performance.now()` moves between slices, not inside one: say so in the docs. (A live
  clock inside a slice would need a wasm import; 0320 adds the module's first import,
  list it as a follow-up if wanted.)
- Snapshots: the origin is heap state and travels with the run; a loaded run's
  `performance.now()` continues from its origin (includes the time it was suspended in
  default mode). djs-embed hosts get the same.

## Acceptance criteria
- [ ] `performance.now()`/`timeOrigin` in both modes, as above; frozen object, the usual
      property attributes (`typeof performance.now === "function"`, `now.length === 0`)
- [ ] js tests (pi's pinned case, snapshot/load, re-run with deliveries), djs-core/e2e
      tests, intrinsics.d.ts, guide
- [ ] size budget (record)

## Notes
- 0319 (pstop) edits js/src/sandbox.ts's drive loop (vm_run gets the fuel left); keep
  your sandbox.ts change to setClock/begin.

## Log

## Follow-ups

## Result

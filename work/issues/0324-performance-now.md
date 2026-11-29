# 0324: `performance.now()` and `performance.timeOrigin`

status: done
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
- [x] `performance.now()`/`timeOrigin` in both modes, as above; frozen object, the usual
      property attributes (`typeof performance.now === "function"`, `now.length === 0`)
- [x] js tests (pi's pinned case, snapshot/load, re-run with deliveries), djs-core/e2e
      tests, intrinsics.d.ts, guide
- [x] size budget (record)

## Notes
- 0319 (pstop) edits js/src/sandbox.ts's drive loop (vm_run gets the fuel left); keep
  your sandbox.ts change to setClock/begin.

## Log
- 2026-11-30 pperf: design (told the coordinator before building): the origin is a realm
  intrinsic `TimeOrigin` set explicitly (`Vm::set_time_origin`, wasm op 64
  `vm_set_time_origin`), not implicitly in `Vm::call` (the Sandbox's helper calls use
  `vm_call` between slices of a waiting run). The Sandbox's default clock is `Date.now()`
  refined by `performance.now()` (anchored, re-anchored when it leaves Date.now()'s ms), not
  `performance.timeOrigin + performance.now()`, which drifts from wall time (sleep). D3840.
- builtins/performance.ts: the object (`@value`), toStringTag, `now` (a builtin), `timeOrigin`
  (a getter: the base image cannot carry a per-run data property); frozen at the end of
  `install_prelude`. Leaves `PerformanceNow`, `PerformanceTimeOrigin`; `DateNow` and the
  `new Date()` fast path truncate the clock (`realm::now`).
- Snapshots: `timeOrigin` is a new `Vm` field next to `clock` (export/import, REALM_PER_VM).
- Sandbox: `enter` sets the origin to `this.clock` in deterministic mode; otherwise
  `originPending`, and `setClock` gives the run's first slice's clock as origin (no extra
  `now` read per run: the ticking-clock test in sandbox.test.ts counts reads). `complete`
  uses the same `now()` helper (deliveries may carry fractional ms).
- djs-embed: `start_with` sets the origin to the clock the host set; djs-cli (outside
  touches, one line): origin = its start time, else `performance.now()` would be epoch ms.
- Tests: vm::tests::performance_reads_the_clock_from_the_time_origin (shape, frozen, fraction,
  Date truncation incl. Reflect.construct and Date(), image restore), e2e performance.js
  (expected from qjs), djs-embed image::performance_times_the_call_from_its_start,
  js/test/performance.test.ts (sync host call moves it, per-run origins, default clock,
  pi's deterministic case via runAsync/begin/re-run with deliveries, snapshot/load in both
  modes: suspended time counts in default mode).
- Size: +416 B gzip (498,749 main -> 499,165), 33 B over the ceiling: raised by 416 (D3840,
  tests/scores/size.tsv). codemode-memory OK.
  After the rebase onto 0318: 499,509 B against the new 499,548 ceiling.
- Guide: language.md (host-like globals), js-api.md (`now` option), rust-api.md (embed
  clock/origin), host.md (op list, float arg), determinism.md (table row, deterministic
  mode, default-mode clock); regen: builtins/status/ref-intrinsics counts, snapshots.md and
  suspension.md example sizes (+17 B types, +2 B vm: the new field).

## Follow-ups
- A live clock inside a slice (`performance.now()` moving within a busy loop) would need a
  wasm import (0320 adds the module's first); not done.
- `djs run` sets the clock once at VM creation: `Date.now()` and `performance.now()` stand
  still for the whole run there. A per-slice clock in the CLI's run loop if wanted.

## Result
`performance` is a frozen global with `now()` (length 0) and a `timeOrigin` getter,
`[object Performance]`. `performance.now()` = the VM's clock (`Vm::set_now`) minus the run's
time origin (`Vm::set_time_origin`, wasm `vm_set_time_origin`), heap state that snapshots
carry. Default-mode Sandbox: a sub-ms wall clock set per slice, origin = the run's first
slice; deterministic: moves only with applied results, origin = the clock at the run's start
(`startedAt` for the first run): pi's case gives 0 then 1000. `Date` truncates the clock.
djs-embed: origin = the clock at `start`. Known gaps: the follow-ups.

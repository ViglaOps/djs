# 0319: Long builtins stop where the fuel budget ends

status: in-progress
agent: pstop
branch: issue/0319-builtins-stop
depends-on: -
touches: crates/djs-core/src/heap/work.rs and the charge points, crates/djs-core/src/interp (safepoints, fuel exits), crates/djs-core/src/builtins (leaf sort, JSON.parse, split...), crates/djs-wasm (vm_run ABI), crates/djs-embed (its budgets), js/src/sandbox.ts (drive), js/test/, crates/djs-prelude/tests/builtin_fuel.rs
guide: docs/guide pages on fuel/limits and the host API (check SUMMARY.md: fuel, runaway scripts, benchmarks' runaway table)

## Goal (from pi's review of codemode-on-djs, session 21ee230d)
Builtins charge fuel for their work (D3590), but only the interpreter checks the budget,
so one long builtin call overshoots the whole budget: the charge becomes a debt after the
fact. Measured by pi (256 MiB cap): `a.sort()` of 3e5 numbers blocks 0.56 s in one
instruction (here: 118 ms in one 1M-fuel slice; the tight loop does 1M fuel in ~2 ms), 3e6
numbers 1.2 s; split of a 60 MB string 0.5 s; JSON.parse of 46 MB 0.33 s. With `maxFuel`
(or a step's `fuel`) the run should end at its budget, inside the builtin.

## Design (coordinator; the requester may still amend it)
- The host tells the engine when a slice is **final**: the fuel it gives is all the
  budget left (the Sandbox's `drive` knows: `left <= slice`, from `maxFuel` or the step's
  `fuel`). Only then may a builtin stop: intermediate slices keep D1740's
  overshoot-as-debt, since leaf builtins cannot resume.
- In a final slice, the heap's charge points compare the work owed with the fuel left;
  past it, the primitive fails (like out of memory, but not catchable by the script) and
  the run ends with the ordinary out-of-fuel status: the host's existing "out of fuel"
  path (`vm_abort`, sandbox usable again). Builtins that mutate as they go (sort, splice,
  copyWithin) may leave a partly done result; the run is over anyway (say so in the
  guide/host docs).
- Deterministic: the stop point depends only on fuel, so `fuelUsed` at the stop is the
  same for any slicing that has the same final slice end (test it, with and without the
  tier-0 loop and under GC stress).
- Charges inside long loops must happen as the work goes, not once at the end (e.g.
  `new_array_from_values` after split's loop, sort's compares): audit the long builtins
  (sort default and with numbers, JSON.parse/stringify fast paths, split/join/replace,
  repeat, padStart, indexOf/includes on huge strings, Array.from/fill/splice/copyWithin,
  typed array sort/set, Object.keys/entries, Map/Set constructors, regexp is already
  resumable) so each stops within a bounded amount of wall time past the budget.
- Calibrate where a builtin is far undercharged vs the tight loop (sort's string
  compares of short strings are free today: 3e5 sort ~50x the loop's time per fuel).
  Report the before/after fuel and time per case.
- Keep the stop check cheap and in the out-of-line slow path (D3590's counter):
  measure the tier-0 loop and builtin call costs (slope.py) and the size budget.
- Leave a hook for a host interrupt (a separate issue, design pending with pi): the same
  check points should be able to ask "stop now?" without another pass over the code.

## Acceptance criteria
- [ ] ABI/API: the final-slice flag in djs-wasm's `vm_run` (ABI version bump, no compat
      code, D3640), djs-core/djs-embed equivalents, js/src/sandbox.ts passes it.
- [ ] `a.sort()` of 3e6 numbers, split('') / split(',') of 60-100 MB, JSON.parse of
      ~50 MB, `"x".repeat(n)` and the other audited builtins stop within ~50 ms of their
      budget's end (measure in wasm via node; table in the log).
- [ ] Same stop point and fuelUsed for different slicings (unit + js tests).
- [ ] builtin_fuel.rs extended; e2e/js tests for the stop; GC-stress clean.
- [ ] Guide pages on fuel and limits updated.

## Notes
- 0318 (another agent) reworks split's huge-input paths (Rust-side Vec bounds); coordinate
  through the coordinator if your change to split goes beyond charge points.
- D3590 (the work counter), D1740 (debt), D3614 (maxFuel spans steps), D2550 (fuel per
  instruction) are the background.
- Repro harness: `work/scratch/fuel-repro/r2.mjs` in the primary checkout.

## Log

## Follow-ups

## Result

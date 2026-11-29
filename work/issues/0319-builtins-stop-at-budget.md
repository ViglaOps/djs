# 0319: Long builtins stop where the fuel budget ends

status: done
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
- 2026-11-29 (pstop). Design change agreed with the coordinator and pi: `vm_run(vm, fuel,
  left)` with the budget's fuel left in all (f64, Infinity none) instead of a final-slice
  flag: with 1M slices a long builtin nearly always starts before the final slice, so a
  flag would stop almost nothing. Stops in any slice, overshoot-as-debt within the budget.
  D3860 has the whole design and the numbers.
- Mechanism: the heap's limit armed at the leaf-call funnels with the exact fuel left
  (call_intrinsic, fast_builtin_call/loop_leaf_call with the loop's fuel, try_fast_call,
  try_fast_new, own_call, pure_leaf_hit), outermost wins; the one check in
  `Heap::charge16` (the hook for 0320's interrupt poll); `HeapError::OutOfFuel` halts like
  a host refusal; wasm status OUT_OF_BUDGET (8) because `vm_fuel_used` (u32) cannot carry
  `left` (3e10). Found on the way: a halted throw collected before the (never run) handler
  (`throw_value`'s OOM collection) — 100-300 ms on big heaps; fixed.
- Charges as they go and calibration: per-step charges (`work::per`), chunked ahead
  charges for cheap element loops, allocations charged before they are made, windowed
  string search, `repeat` from a flat block. ELEMENTS 4 → 1 per unit.
- Rebased twice (0318's split rework: the per-piece charges moved into its loops and
  `split_units`; 0324).
- Tests: `crates/djs-prelude/tests/budget_stop.rs` (17 leaves stop in the leaf at 2/3 of
  their fuel; same fuel, state hash and stop for slices 997/4999/1999, tier-0 loop on and
  off, GC stress; 1 s), `sort::tests::steps_count_every_placement`,
  `string::tests::repeat_doubles_a_flat_block`, js `sandbox.test.ts` "a long builtin
  stops at the budget's end" (step fuel and maxFuel, three slicings). builtin_fuel.rs
  unchanged (its growth check still holds).
- Guide: limits.md (fuel table, the budget's end), host.md (vm_run's `left`, status 8),
  js-api.md (maxFuel); ARCH.md's ABI line.
- Size (owner approved as D3861): main 499,509 → 500,429 B gz (+920), 881 over the
  ceiling 499,548. Slimming done (-~1 KB): one non-generic sort of indexes (`dyn`) for
  the three leaf sorts instead of a generic merge per element type (-750), charges out of
  line (-195), arm/disarm out of line. What the +920 is, roughly (raw, names build): the
  per-step charges and their `?` in ~25 leaves, the arm/disarm at 7 funnels (~140 B raw
  each), split/join/entries/keys charges (~200 each), `repeat`'s block (+147), the
  windowed search (+88), vm_run's f64 (+101). Draft for the owner:
  > D3861: The size budget gets 1 KB more for the budget stop (owner). D3860 makes the
  > shipped module 920 B gz bigger (499,509 → 500,429) after slimming; the ceiling goes
  > to 500,429 and `budget_allowance_gzip` from 3,072 to 4,096.

## Follow-ups
- A collection is not interrupted by the budget: on a heap of 3e7 elements one takes
  50-170 ms in wasm, the remaining latency past a budget's end.
- The tier-0 loop's inline primitives (string compare, concat, Map.get with a long key)
  still overshoot as debt: one bounded op each.
- Not windowed: the UTF-16 search in `string::index_of`, toUpperCase/normalize/hash
  scans of one huge string (one scan each, ~0.3 ns/unit).
- `vm_fuel_used` is u32: a slice whose overshoot passes 4.29e9 units is undercounted by
  the host (the debt still carries in the VM).
- `split('')` and others got faster with 0318; the per-step rates in `work::per` should
  be re-measured when a builtin's implementation changes (no automatic check).

## Result
Landed: `vm_run(vm, fuel, left)` (ABI 17) / `Vm::run_metered(fuel, left)`: a leaf call
stops where its work would pass the budget's end, in any slice; the run uses exactly the
budget and the call is abandoned (wasm status OUT_OF_BUDGET 8; the Sandbox and djs-embed
fail out of fuel). Long builtins charge per step, calibrated in wasm (`heap/work.rs`
`per`). Stops within 0.2-8 ms in wasm for every audited builtin (D3860 has the table);
deterministic for any slicing of one budget. Size +920 B gz (D3861). Known gaps: the
follow-ups below.

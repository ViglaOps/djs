# 0321: `run.takeDeliveries()`: drain a deterministic run's recorded deliveries

status: done
agent: pdeliv
branch: issue/0321-take-deliveries
depends-on: -
touches: js/src/sandbox.ts (Run, RunCore deliveries), js/test/, js/README.md, docs/guide host pages
guide: the guide pages that describe `Run.deliveries` / re-runs (grep docs/guide)

## Goal (pi, session 21ee230d)
`run.deliveries` keeps every applied result's value in memory for the whole run. pi's
durable code mode persists deliveries incrementally (after each save, `{id, fn, now, ok}`
per delivery; args/value only for globals, tool results are rebuilt from its nested tasks)
and rebuilds a full `Delivery[]` only when a snapshot is refused. It needs to drop what it
has persisted.

## Design (agreed with pi)
- `Run.takeDeliveries(): Delivery[]`: returns the deliveries recorded since the last take
  (or the start) and drops them from the run. No "outcomes only" mode.
- `run.deliveries` keeps meaning "recorded and not yet taken" (document it), or decide
  otherwise and record why; a snapshot / loadSnapshot / re-run (`BeginOptions.deliveries`)
  must keep working with takes in between (a re-run from the concatenation of all takes
  equals the uninterrupted run).
- Non-deterministic sandboxes record nothing (as today); check.

## Acceptance criteria
- [x] API + types + README/guide docs
- [x] Tests: takes between steps and across a snapshot/loadSnapshot; re-run from the
      concatenated takes reproduces the run; memory released (no reference kept)

## Log
- `Run.takeDeliveries()` in js/src/sandbox.ts: returns `RunCore.deliveries` and replaces it
  with a fresh array, so the run keeps no reference. `run.deliveries` keeps its meaning,
  narrowed to "recorded and not yet taken" (doc comment). Snapshots never carried
  deliveries (a loaded run starts empty), so takes compose across snapshot/loadSnapshot
  without changes; a re-run's first take holds the re-run's deliveries (they are recorded
  as applied), documented. Non-deterministic sandboxes: `deliver` records only when the
  clock is defined, so takes are empty; tested.
- Tests (js/test/determinism.test.ts): takes between steps and around a snapshot moved to
  a new sandbox, concatenation equals the uninterrupted run's deliveries, re-runs from
  every prefix of the concatenation finish with the same value; a WeakRef on a settled
  value is cleared after the take and a gc (`v8.setFlagsFromString('--expose-gc')`).
  Checked that both fail when take returns a copy instead of dropping.
- Guide: js-api.md (Deterministic runs: example saves `takeDeliveries()`, prose),
  determinism.md (When a snapshot is refused), pi.md (each save stores the deliveries since
  the previous one); js/README.md.

## Follow-ups

## Result
`run.takeDeliveries(): Delivery[]` drains the deliveries recorded since the last take (or
`begin`/`loadSnapshot`) and drops them from the run. `run.deliveries` is what is recorded
and not yet taken. Concatenate all takes (across processes: snapshots do not carry them)
for `BeginOptions.deliveries`. After a re-run the first take returns the re-run's
deliveries too; a host that already has them can take once right after `begin` and drop
the result. No known gaps.

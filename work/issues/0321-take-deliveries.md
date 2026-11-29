# 0321: `run.takeDeliveries()`: drain a deterministic run's recorded deliveries

status: in-progress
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
- [ ] API + types + README/guide docs
- [ ] Tests: takes between steps and across a snapshot/loadSnapshot; re-run from the
      concatenated takes reproduces the run; memory released (no reference kept)

## Log

## Follow-ups

## Result

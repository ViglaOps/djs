# 0330: A sync host function's rejected promise throws at the call

status: done
agent: coordinator
branch: issue/0330-sync-host-rejection
depends-on: -
touches: js/src/sandbox.ts (advanceRun), js/test/run.test.ts, docs/guide/js-api.md, docs/decisions.md
guide: docs/guide/js-api.md

## Goal (pi, session 21ee230d)
A sync host function whose returned promise rejects ended the whole step as a host failure:
`advanceRun` did `it.next(await r.value)` outside the generator, so the rejection never
reached `drive`'s catch. pi-codemode needs hosts to answer `text`/`image`/`store` async.

## Acceptance criteria
- [x] rejection throws at the call (catchable); uncaught it ends the run as `threw`;
      runAsync too (one path: advanceRun); test fails without the fix
- [x] js-api.md, D3950

## Result
`advanceRun` resumes with `it.throw(e)`. runAsync goes through advanceRun, so it is covered.

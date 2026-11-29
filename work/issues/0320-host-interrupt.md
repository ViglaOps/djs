# 0320: A host interrupt callback that stops a run, inside builtins too

status: open
agent: pstop
branch: issue/0320-host-interrupt
depends-on: 0319
touches: crates/djs-core/src/heap/work.rs and 0319's stop check, crates/djs-core/src/interp (safepoints), crates/djs-wasm (its first import, ABI), crates/djs-embed (native hook), js/src/sandbox.ts (option, import), js/test/
guide: docs/guide host API / limits pages (check SUMMARY.md)

## Goal (pi, session 21ee230d)
An abort must stop a run promptly even inside one long builtin call. pi's two cases: Bun's
`worker.terminate()` is delayed while the thread is inside wasm (the run keeps burning
CPU after pi gave up on it), and the same-thread host pi uses on Cloudflare and in
browsers has no terminate at all.

## Design (agreed with pi)
- The module's first import, a "should I stop?" poll (e.g. `env.djs_interrupt(): i32`),
  called from 0319's out-of-line stop check every ~64K units of builtin work (~0.1 ms) and
  at interpreter safepoints every N fuel (pick N by measurement: cost below noise in
  slope.py, latency well under 1 ms).
- Sandbox option: a callback (`interrupt?: () => boolean`); pi does `Atomics.load` over a
  SharedArrayBuffer inside it, or a same-thread `Date.now() > t`. The Sandbox supplies a
  default import (returns false) so hosts that don't care need nothing.
- Terminal, like abort: the run ends with SandboxError "aborted" (the stop point is not
  deterministic; nothing to keep: no clean stop, journal or snapshot needed). The sandbox
  stays usable like after an abort.
- Native djs-embed: an equivalent hook (e.g. a `&'static AtomicBool` or callback).
- Every other host of the module (docs site, gondolin, cli wasm runners, tests) provides
  the import; no compat code (D3640).

## Acceptance criteria
- [ ] Interrupt during a long sort / split / JSON.parse and during a bytecode loop stops
      within ~1 ms of the flag (measure; table in the log), also from another thread via SAB
      (node worker test).
- [ ] Cost: slope.py loop/call cases and size budget (record).
- [ ] js tests, native embed test, guide updated.

## Notes
Lower priority than 0318/0319; start after 0319 merges (same check points).

## Log

## Follow-ups

## Result

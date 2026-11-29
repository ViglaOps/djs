# 0320: A host interrupt callback that stops a run, inside builtins too

status: done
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
- 2026-11-29 (pstop). Built as agreed (D3880 has the design and numbers): the import
  `env.djs_interrupt`, polled in charge16 every 64K units of work, at the run loop and
  native back-edges every 64K fuel, and before a collection; terminal (`aborted`); the
  Sandbox option `interrupt?: () => boolean` (default: no import answer, 0), djs-embed
  `Limits::interrupt: Option<fn() -> bool>` / `Error::Interrupted`.
- GC: a running collection cannot be broken (marking writes mark bits and rewrites
  slots: abandoning needs a cleanup walk as long as a sweep); the poll before a
  collection skips it for an interrupted run.
- Found: the 0319 sorts and `new_array_with` charged their loops up front, so a 3e6 sort
  had no poll point for 5 ms; they charge ahead in chunks now (also tighter budget stops).
- Slimming (692 → 407 B gz): the import called from djs-core in wasm (no stored hook:
  -285), the halt through 0319's `end_run`, `halt_for` and the chunk charge out of line.
- Tests: `djs-prelude/tests/interrupt.rs` (loop, sort, split, a native map; another
  thread; the VM usable after), djs-embed `the_interrupt_stops_a_call_inside_a_slice`,
  js `sandbox.test.ts` (same-thread deadline over four ops; a worker through a
  SharedArrayBuffer).
- Guide: host.md (the import, status 9), limits.md (Time: the interrupt), js-api.md
  (option), rust-api.md (Limits, Interrupted), goals.md, js/README.md.
- Size (owner approved as D3881): 500,417 → 500,824 B gz (+407), 395 over the ceiling.
  Draft:
  > D3881: The size budget gets 512 B more for the host interrupt (owner). D3880 makes
  > the shipped module 407 B gz bigger (500,417 → 500,824) after slimming; the ceiling
  > goes to 500,824 and `budget_allowance_gzip` from 4,096 to 4,608.

## Follow-ups
- An interruptible (abortable) marking phase, if a collection's 50-170 ms on a large heap
  matters to pi.

## Result
Landed: the module's one import `env.djs_interrupt() -> i32` (ABI 18), polled every 64K
units of builtin work and of fuel and before a collection; nonzero ends the run where it
is (wasm status INTERRUPTED 9, the call abandoned). Sandbox option `interrupt?: () =>
boolean` (fails `aborted`); djs-embed `Limits::interrupt` / `Error::Interrupted`; native
`Vm::set_interrupt`. Stops within 0.07-0.27 ms in wasm (D3880). A running collection is
not broken (skipped once interrupted). Size +407 B gz (D3881).

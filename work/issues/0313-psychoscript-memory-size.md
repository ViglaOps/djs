# 0313: Psychoscript memory from V8 heap deltas; npm tarball sizes

status: in-progress
agent: ppsycho
branch: issue/0313-psychoscript-memory-size
depends-on: 0312
touches: js/bench/engines/ (engines.ts, run.ts, bridge.ts, traps.ts), scripts/status.py, tests/scores/status.tsv, crates/djs-docs (status.rs columns/notes), docs/guide/benchmarks.md, docs/decisions.md
guide: docs/guide/benchmarks.md

## Goal (owner)
Psychoscript's memory columns on the benchmarks page are "n/a" and its size is only the
gzip of the JS its import loads. The owner wants real numbers: memory as differential
measurements from V8, and size from the npm tarball.

## Method (coordinator prototype, work/scratch/0313/gcp.mjs of the primary checkout)
Run node with `--expose-gc`. Per measured run:
1. `gc()` twice; `base = v8.getHeapStatistics()`.
2. `const prof = new v8.GCProfiler(); prof.start()`; create the Runtime, run, await the result;
   `end = v8.getHeapStatistics()`; `stats = prof.stop().statistics`.
3. **Peak** (the counterpart of wasm's linear-memory high-water mark, which also includes
   garbage not yet collected): used heap only drops at a GC, so the peak is either right
   before one or at the end: `max(end.used_heap_size, max over stats of
   beforeGC.heapStatistics.usedHeapSize) - base.used_heap_size`, plus the growth of
   `external_memory` (ArrayBuffers: Uint8Array, the media workload).
4. Optionally **allocated** = (end - base) + sum over GCs of (before - after) used size,
   and **retained** = used after a final `gc()` minus base (should be ~0 once the runtime
   is dropped).
GCProfiler reports Scavenge, IncrementalMarking and MarkSweepCompact (checked on node 26).
On a test script (200k small objects) the peak was stable at 83-84 MiB over runs 2-5 (run 1
higher: warm-up), allocated ~140 MiB.
- **Idle VM** = used heap retained by a `Runtime.make({})` held alive, after `gc()`, minus
  base (its realm is built inside each run, so this is expected to be tiny; say so).
- The host's own allocations during the run (bridge, harness) land in the delta too; keep
  them minimal and say so. The tool-answer JSON string exists before the run and is shared,
  not copied, so it is not counted (wasm engines copy it into linear memory): say so.
- Medians over the same runs as the timings, or a separate pass if the profiler or the
  extra `gc()` calls disturb the timings (check: timings must not change with it).
- Traps: replace or complement the RSS figure with the same peak heap delta where the run
  ends (keep RSS where the process is killed or V8 itself runs out).

## Size
Add the npm tarball: what `npm install` downloads. Psychoscript 0.4.0 tarball 269,117 B +
its dependency acorn 8.16.0 131,798 B (unpacked 1,174,891 + 558,610 B). Show that as
Psychoscript's download size (tarball bytes; unpacked as raw), keeping the "what its import
loads, gzip" glue figure. For comparison give the tarball (with dependencies) of every
engine that ships through npm: quickjs-wasi, both quickjs-emscripten variants
(quickjs-emscripten-core + the variant), monty (its wasm package), and djs (`npm pack` of
js/, `@earendil-works/djs`, as built by the repo); "-" for the QuickJS releases built here.
Read the sizes from package-lock.json / the registry metadata or the cached tarballs, not
from a live network call at run time if avoidable.

## Acceptance criteria
- [ ] Memory columns (idle VM, memory per workload, bridge memory where it has one, traps)
      have Psychoscript numbers from the V8 heap delta, recorded in status.tsv, labelled on
      the page as "V8 heap, peak above the start of the run" (or similar) with the caveats
      above in the notes and prose; the "In short" and memory prose stay true.
- [ ] A tarball column (or table) in the download-size section for every npm engine.
- [ ] Recording only Psychoscript's (and the tarball) keys; other engines' rows untouched
      unless the machine is quiet (load < ~4).
- [ ] Decision appended to docs/decisions.md; `djs-docs check` clean.

## Log

## Follow-ups

## Result

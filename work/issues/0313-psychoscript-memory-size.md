# 0313: Psychoscript memory from V8 heap deltas; npm tarball sizes

status: done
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
- [x] Memory columns (idle VM, memory per workload, bridge memory where it has one, traps)
      have Psychoscript numbers from the V8 heap delta, recorded in status.tsv, labelled on
      the page as "V8 heap, peak above the start of the run" (or similar) with the caveats
      above in the notes and prose; the "In short" and memory prose stay true.
- [x] A tarball column (or table) in the download-size section for every npm engine.
- [x] Recording only Psychoscript's (and the tarball) keys; other engines' rows untouched
      unless the machine is quiet (load < ~4).
- [x] Decision appended to docs/decisions.md; `djs-docs check` clean.

## Log
- Load 2.5-4.0 throughout; recorded Psychoscript engines at 2.9, bridge 3.8, traps 4.0,
  tarballs (not load-dependent). Other engines' rows untouched (the machine was mostly
  below 4, but the issue asked only for these keys; the QuickJS Bellard re-record of
  0312's follow-up is still open).
- Disturbance check (work/scratch/0313/disturb.ts, which.ts): runs right after two
  `gc()`s take ~2x as long (sequential 0.59 -> 1.27 ms, heavy 20.6 -> 31.9 ms); the
  GCProfiler alone does not change times (0.567, 21.0 ms). So the heap pass runs after the
  engine's timed runs; with it the recorded run times equal 0312's (0.574 vs 0.627
  sequential, 20.3 vs 20.1 heavy, at different loads).
- Peaks are stable (min/max within ~5%); code + trusted space grow ~15 KiB (sequential)
  to ~0.5 MiB (heavy) in a run after the collections: a small part.
- Numbers: idle Runtime 8 bytes; per workload peak 1.1 (sequential) to 8.5 (ts) and 29.6
  MiB (heavy, allocated 89.6 MiB); geometric mean 3.50x djs's linear memory. Bridge: idle
  0, JSON 10 MB in 90.7 / out 115.3 MiB, ASCII 10 MB 0.8 / 0.7 (shared; the run's realm).
  Traps heap: loop 6.2, promise jobs 37.0, grow 1,337 MiB, JSON.parse 59.8, regex killed
  (102 MiB RSS).
- Tarballs (with dependencies): djs 575 KB (1,458 unpacked), quickjs-wasi 569 (1,524),
  quickjs-emscripten 438 (1,524), (NG) 454 (1,550), monty 8,179 (26,870; plus its native
  darwin-arm64 build 18,239 that npm also fetches), Psychoscript 401 (1,734); QuickJS
  releases "-". From npm's cache by the lock's integrity hashes (no network).
- Guide: benchmarks.md (what is measured, download size, startup, memory, bridge memory,
  traps memory column); decision D3764.

## Follow-ups
- The size chart has no tarball panel (the QuickJS releases have none; the bars chart
  prints "none" for a missing value, which would read wrong): the table has them.

## Result
Psychoscript's memory columns (idle, per workload, bridge, traps) are V8 heap peaks above
the run's start, measured in passes after the timed runs and labelled "V8 heap"; the
download-size table has npm tarball and unpacked columns for every npm engine and djs.
Record: `scripts/status.py engines --engines psychoscript`, `bridge --engines
psychoscript`, `traps --engines psychoscript`, `tarballs`.

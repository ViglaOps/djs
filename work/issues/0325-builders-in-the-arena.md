# 0325: Win back 0322's size: output built in the arena, strings read in place

status: done
agent: pbuild
branch: issue/0325-builders-in-the-arena
depends-on: 0322
touches: crates/djs-core/src/buf.rs (Grow), builtins: uri, string case/normalize/well-formed/localeCompare, dense join, regexp Units, json quoting, vm snapshot writer
guide: -

## Goal (owner)
0322 (D3890, D3891) made huge outputs end in out of memory instead of a trap, but grew the
shipped module by 1,346 B gz (raw +3.3 KB): every fallible Rust buffer carries its own
check, error and exit. The owner expected the fix to shrink the module. ptrap's analysis
(0322 report) of where a different structure wins bytes back:
1. Build output strings in place at the arena's top (as JSON.stringify does) for the
   builtins that never pause (URI, case mapping, normalize, join): the arena's existing
   OOM is the only error path; `Grow` and the final copy/narrow pass go. Not for regexp
   replace (pauses; in-heap output makes the heap depend on slicing, D3890).
2. One shared one-/two-byte builder instead of four (`Grow<u16>`, regexp `Units`, JSON's
   narrow/wide buffer, ...).
3. Read flat strings in place instead of `str_to_utf16` copies (URI, case, well-formed,
   normalize, localeCompare): no copy, no error path.
4. Snapshot writer: strings straight from the heap (one reservation, one refusal path,
   half the peak).
5. normalize decomposes into the shared builder with a small reorder buffer; `Grow<u32>`
   goes.

## Acceptance criteria
- [x] Shipped module smaller than 502,170 B gz by most of 0322's +1,346 (target: back
      under 501,200); the ceiling lowered to the new size
- [x] 0322's probe test (allocs.rs) and huge.test.ts still pass; no speed regression
      beyond noise on the touched builtins (and join of numbers back to main's speed if
      it falls out)

## Log
- Measured with scripts/wasm-funcs.py (per-function raw bytes, names build) and gzip -9 of
  the shipped module after each step (work/scratch/0325/gz.sh: ~15 s a build); speed with
  scripts/perf/slope.py (instructions per iteration, main 0d3619a8's module vs the branch)
  on cases in work/scratch/0325/s.
- First the issue's design as written: a builder at the arena's top (heap/build.rs) with
  bulk appends, inputs read in place by index (`Flat`), normalize streaming. Result:
  502,205 B gz, *bigger* than main (raw −420, gzip +35): the in-place reads put a width
  branch at every read (the URI functions ~590 B raw bigger than with the shared copy), and
  the builder with bulk appends (~1,900 B raw) is bigger than `Grow` + `alloc_utf16`
  (which are shared). What paid instead, in order (gzip): normalize streaming −250 (its
  Grow<u32> buffers and the whole-text passes gone); the builder cut to one-unit pushes
  and inputs back to copies −230; `[...s]` through the String iterator's code −110;
  snapshot strings straight from the heap −250 (and −35 keeping their width and size in the
  entry); normalize reading a slice (one `is_normalized_quick`) −80; the composition table
  sorted by the shared index sort (`sort_by::<u64>` inlined into `Compositions::pair`) −230;
  one copy of the decomposition decoder (`dyn`, called once per lookup: a plain `dyn` per
  entry was +20% on NFD, a cursor struct +40%) −170; join: strings and converted primitives
  through `concat_ranges`, integers through the builder −40.
- Tried and dropped: `str_to_utf16` as `extend(str_units)` (−66 B gz but 2x slower copies:
  decode +114%, escape +53%); join with every primitive made a string first (−320 B gz but
  join of integers +49%: an allocation each, and `concat_ranges` per piece); the integers'
  digits as pieces of one pooled string (+70%); a bulk `push_units` (+81 B gz, for a join
  whose separator is huge: the probe's 1e3 x 1e7-unit join now takes ~5 s in wasm to reach
  out of host memory, was 0.14 s with a memcpy; under a cap it stops at once).
- Size (shipped module, gzip -9): 502,170 → 501,066 (−1,104, 82% of 0322's +1,346); raw
  1,170,839 → 1,168,211. Ceiling lowered to 501,100 (tests/scores/size.tsv; the same raw module gzips a few bytes
  differently from commit to commit); the allowance
  (D3891) left as it is.
- Speed (slope.py, main → branch): encodeURIComponent −8%, decodeURIComponent −2%,
  escape+unescape −24%, toUpperCase −1%, toLowerCase −1%, toWellFormed+isWellFormed −35%,
  normalize NFD+NFC −3%, localeCompare sort +0.5%, `[...s]` −14%, join of integers −35%,
  strings+doubles −44%, strings+integers −15%, long strings −58%.
- Checked: djs-core lib (builder unit tests in heap/build.rs, NormalizationTest.txt),
  allocs probe, e2e, djs-wasm, js tests (dev module), huge.test.ts (DJS_TEST_HUGE=1, shipped
  module: all 10 pass), test262 (String, Array.prototype.join, URI, annexB, JSON,
  RegExp @@replace, array literals), difftest whole corpus with the ratchet (6 expected
  failures, no new) and builtins + codemode under --suspend-every 97 --gc-stress, clippy
  workspace, djs-docs check.
- Outside `touches:`: interp/run.rs `array_spread` (calls `string::code_point_strings`,
  minimal), heap/arena.rs (`give_back`), heap/mod.rs (the module), sort.rs unchanged.
- Guide: limits.md (escaped, case-mapped, normalized strings and joins of integers are
  written into the heap; replace's output is a buffer outside). arena.md regenerated only.
- For 0326: `heap.build()` gives a `Build` (push a unit, `error()`, `finish()`); it may be
  left at a slice's end only if nothing of it must survive (D3890): finish a piece at each
  output checkpoint instead. A bulk append of a heap string's range (`push_flat`, commit
  b365e421) was dropped for size; replace's unmatched ranges will want one back.

## Follow-ups
- Every `sort::sort_by` instantiation is a merge sort and a permutation of its own (the
  `u64` one was ~230 B gz in normalize): the other eight (unicode/property.rs, interp/module.rs,
  builtins/array.rs, vm/registry.rs, heap/object.rs, heap/atom.rs, compiler/scan.rs,
  compiler/ts.rs) through `try_sort_indexes` (`dyn`) where they are not hot would likely
  win a similar amount each; outside this issue's areas.
- The compiler's phase-1 buffer (`CodeBuf::grow_insns`, 0322, ~190 B raw) is the remaining
  0322 cost outside these areas.
- JSON.stringify's output could use the builder (no spill, pieces or rope); not done: its
  hot appends are inline into a `Vec` and would become calls.

## Result
- Strings that builtins make without pausing are built in place at the arena's top
  (`heap::build::Build`, D3900): URI functions, case mapping, toWellFormed, normalize, join
  of integers. `buf::Grow` is gone. normalize streams by segment (no whole-text buffers);
  its decoder is one copy and its composition table uses the shared sort. Snapshot strings
  are written straight from the heap. `[...s]` shares the String iterator's code.
- Shipped module 502,170 → 501,066 B gz (−1,104), ceiling lowered to 501,100. No builtin
  touched got slower beyond noise (most faster; table in the log).
- Known gaps: a join of integers with a huge separator fills memory a unit at a time
  (seconds to the host's out of memory without a cap); follow-ups above.

# 0318: Huge strings and arrays: never trap, read results past 2 GiB, split('') at speed

status: done
agent: ptrap
branch: issue/0318-huge-inputs
depends-on: -
touches: crates/djs-core/src/builtins/fast.rs (split, replace), crates/djs-core/src/buf.rs, other djs-core sites that size a Rust Vec from script data, js/src/ (pointer reads), js/test/, crates/djs-core tests, tests/
guide: docs/guide/limits.md or whatever page describes memory limits and out-of-memory (check SUMMARY.md), else -

## Goal (from pi's review of codemode-on-djs, session 21ee230d)
A script must never be able to trap the engine, and the host must read any result the
engine can make. Repro (main f868622d, npm package from scripts/npm-pack.sh, harness in
`work/scratch/fuel-repro/r2.mjs` and `p1.mjs` of the primary checkout; `dbg/` there has
the debug wasm module, which keeps panic messages):

- `const s = "x".repeat(1e9); s.indexOf("y"); return s.split("").length;` with no memory
  cap traps: debug module says `panicked at library/alloc/src/raw_vec/mod.rs:28:5: capacity
  overflow`. `split`'s `parts: Vec<Value>` (fast.rs) grows past isize::MAX on wasm32.
  Any Rust-side Vec/String sized by script data can do this (and an alloc failure there
  aborts too); also, such buffers live outside the arena, so they escape `memoryLimit`
  (split1e8 under a 256 MiB cap builds an 800 MB `parts` before the array alloc fails).
- `"x".repeat(1e8).split("")` with no cap: `advance()` rejects with `Start offset
  -2020540416 is outside the bounds of the buffer`: the JS side reads a wasm pointer past
  2 GiB as a signed i32 (`x.djs_out_ptr()`, `vm_arena_ptr`, ... in js/src/sandbox.ts,
  wire.ts, base.ts, trap.ts, reader.ts).
- The same case under a 256 MiB cap takes 11 s (126 s in pi's env) to reach out of memory:
  the per-character loop runs to the end before the array is made. Find what dominates
  and make it fail (or finish) fast.

## Acceptance criteria
- [ ] No capacity-overflow or alloc-failure panic reachable from split/replace and the
      other builtins that build a Rust Vec/String from script-sized input (audit
      djs-core for `Vec::with_capacity`, `reserve`, `push` in loops over script data,
      `vec!`, `String` building; use the heap's limit or fallible reserves so they end in
      the ordinary out-of-memory error). List what you checked in the log.
- [ ] Script-sized side buffers count against (or are bounded by) the heap cap, or are
      avoided (e.g. split builds the array in the arena as it goes).
- [ ] JS host reads every pointer/length from the module as unsigned (one helper or
      wrapped exports, not scattered `>>> 0`); a run whose wasm memory passes 2 GiB
      returns its result or the out-of-memory error.
- [ ] split1e8 under a 256 MiB cap ends with out of memory in well under a second
      (record the time); split('') of large strings that fit is not slower.
- [ ] Regression tests: djs-core unit/e2e tests for the split/replace bounds, and a
      js/test case (node, can be skipped by an env var if it needs > 2 GiB memory and is
      too slow for the gate: say so in the log and measure its time).

## Notes
- 0319 (builtins stop at the budget's end, another agent) will touch the heap's charge
  points and may add charges inside split's loops; keep your split change focused so the
  rebase is easy, and tell the coordinator if you rework split's structure.
- Native `djs run` of the 1e9 case reports out of memory (no trap): the panic is wasm32's
  isize::MAX. Native tests can still hit the bounds with a small cap.

## Log
- Cause of the slow split1e8 under 256 MiB (11.6 s): `"x".repeat(1e8)` is a rope of depth ~27
  and split('') read each unit with `char_code_at`, walking the rope per unit (90% of the
  samples); `parts` then grew to 800 MB outside the cap, the array failed, the entry declined
  and the builtin's own loop (CreateDataPropertyOrThrow per unit) ran to the cap again.
- Fix: `Heap::new_array_with` (array allocated at its final size first, filled in place),
  `string::split_units` (flattens once, after the array is made) used by the fast entry and a
  new leaf intrinsic `StrSplitUnits` the builtin calls; split's cuts/parts and replace's pieces grow through `buf::try_push`, fallible
  and bounded by `Heap::room()` (empty replace pieces skipped). Host: `djsExports` reads every
  result unsigned except the i32 operations (`SIGNED_OPS`, checked against lib.rs by a
  djs-wasm test); reader.ts index shifts `>>>`.
- Measured (wasm, node): split1e8 @256 MiB: 11 627 ms -> 12 ms (out of memory; 94 ms in the final, smaller
  version, which flattens the rope before making the array). split1e8 no
  cap: Start-offset error after 5.5 s -> done in 918 ms. panic1e9 no cap: trap -> out of
  memory in 1.4 s (the flatten of 1e9 units by indexOf dominates). split('') of 1e7: 619 ->
  170 ms (final: 263 ms); 20x split('') of 1e6: 423 -> 130 ms (final: 256 ms); split(',') / replaceAll / [...s] unchanged.
- Audit by probe (wasm, no cap, scratch audit.mjs; run case by case, the all-in-one run took
  >25 min): still TRAP (capacity overflow / alloc failure): encodeURIComponent and escape of
  4e8 two-byte-ish units (units Vec + `with_capacity(3n)` output), toUpperCase of 5e8 'ß',
  normalize('NFKD') of 2e8 U+FDFA (also 50 s), JSON.stringify of a 5e8-unit string, join with
  a 1e7-unit separator over 1e3 elements. Graceful "out of host memory" (no trap):
  Object.keys/for-in of a 6e8 string, join of 3e8, fromCharCode.apply 1e8, [...s]/Array.from
  3e8, sort/slice/concat 2e8, match(/a/g) of 3e8 (64 s).
- Rest of the probe (each case alone, no cap, wasm; scratch audit.mjs NAME): TRAP:
  `eval("[" + "1,".repeat(1e8) + "]")` (after 111 s), `Run.snapshot()` of a heap with a
  1e9-unit string (debug module: "memory allocation of 2000003312 bytes failed", a two-byte
  copy; 7e8 works and takes wasm memory to 3.1 GB). Graceful "out of host memory":
  `s.split(/a/)` of 3e8 "ab" (32 s), replaceAll("x", "") of 5e8 "xy" (216 s: the fast path's
  pieces reach the 2 GiB reserve first), replaceAll("x", "abc") (19 s), padEnd to 1e9,
  JSON.parse of a 2e8-element array text, new RegExp of 1e8 units, localeCompare of 5e8,
  Math.max.apply of 1e8, Object.keys/entries of a 1e8 array, new Set of 1e8,
  structuredClone of 1e8. Fine: atob of 2.4e9 (RangeError at once), btoa of 6e8 'é' (done,
  17 s), a 5e7-element array result (done), a 6e8-unit string result (the host's own
  string limit, `Invalid string length`). `s.replace(/a/g, "xyz")` of 3e8 "ab": no answer
  within 90 s. (Probe times are wall times of 3-4 GB processes on a loaded machine.)
- The 2 GiB host case: the allocator keeps the arena at the bottom (the collector compacts
  in place), so no export result passed 2^31 in a probe once split's buffer was gone. The
  conversion is therefore tested with a stand-in instance (js/test/huge.test.ts, every
  operation returning 0x8000_0010), plus a DJS_TEST_HUGE=1 run that takes wasm memory to
  ~3 GB (a snapshot of a 7e8-unit string) and loads and finishes it (~2 s, skipped by
  default: it needs ~3 GB of RAM). Found on the way: `vm_compile_file`'s
  COMPILE_NEED_STACK/NEED_TABLES (u32::MAX, -1) were compared as -1/-2 in trap.ts; now
  0xffff_ffff/0xffff_fffe.
- Checked: djs-core lib tests, djs-bgen, djs-wasm, e2e plain, test262 String.prototype
  split/replace/replaceAll/@@iterator, StringIteratorPrototype, Array.from, difftest
  builtins with --suspend-every 97 --gc-stress, all js tests, djs-docs check.
- Guide: limits.md (Memory: results that grow with the input, side buffers within the
  room). No other page affected.

## Follow-ups
- (0322) Traps that remain on huge inputs (no cap, wasm), from the probe above: encodeURI /
  encodeURIComponent / escape of 4e8 'é' (units Vec plus a 3x output with_capacity), toUpperCase
  of 5e8 'ß', normalize("NFKD") of 2e8 U+FDFA (also 50 s), JSON.stringify of a 5e8-unit
  string, join with a 1e7-unit separator over 1e3 elements, eval of a 2e8-unit array
  literal (compiler buffers), Run.snapshot of a heap with a 1e9-unit string (2 GB copy).
  One mechanism (the coordinator's suggestion): a fallible output buffer bounded by the
  heap's room (`Heap::room`, `buf::try_push` here are a start), plus a probe test that runs
  every string builtin with a huge-output input natively under a small cap.
- Slow ends on the way to out of host memory: replaceAll("x", "") of 5e8 "xy" (216 s),
  s.replace(/a/g, ...) of 3e8 (> 90 s), match(/a/g) of 3e8 (64 s), split(/a/) (32 s).
- Under a cap, split/replace with a separator past the room decline, and the builtin's
  bytecode loop runs up to the cap (~140 ms at 16 MiB natively, proportional to the cap):
  an intrinsic for the separator loop would make that fail at once too.
- The size budget: the first gate failed at 499,659 > 499,132 (main 498,749). Shrunk to
  499,100 by dropping the `code_points` rewrite (the string iterator's units and pieces
  Vecs, ten bytes per unit outside the cap, stay: 0322), one push site per loop in split
  and replace, split("") through `substring` (flat string: 1e7 units 263 ms, was 624 ms on
  main and 170 ms with direct reads) and StrSplitUnits beside the other Str leaves.
  Measured with scripts/build-wasm.sh (16 s incremental) and --keep-names per function.
- `split` was restructured (0319 may charge inside it): the pieces go straight into the
  array through `Heap::new_array_with`; `m == 0` is `string::split_units`.

## Result
- split("") (fast entry and builtin, through the new leaf intrinsic `StrSplitUnits`) and the
  make the array at its final size first (`Heap::new_array_with`) and fill it in place;
  a rope is flattened once. split with a
  separator and replace/replaceAll keep their Rust buffers fallible and within
  `Heap::room()` (`buf::try_push`), and replace skips empty pieces.
- split1e8 under 256 MiB: 11.6 s -> 94 ms (out of memory; the flatten of the rope first); no cap: done in 0.9 s (was an
  offset error); the 1e9 case: out of memory instead of a trap. split("") 2.4x faster.
- The JS host reads every operation's result unsigned except the i32 ones
  (`SIGNED_OPS` in js/src/abi.ts, compared against lib.rs by a djs-wasm test).
- Tests: vm::tests::huge_string_results_are_out_of_memory (16 MiB cap, every split /
  replace / iterator shape), js/test/huge.test.ts (DJS_TEST_HUGE=1 for the ~3 GB run).
- Known gaps: the traps listed under Follow-ups (0322).

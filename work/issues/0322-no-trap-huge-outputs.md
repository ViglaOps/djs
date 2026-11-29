# 0322: No builtin traps on a huge output: one bounded, fallible output buffer

status: done
agent: ptrap
branch: issue/0322-huge-outputs
depends-on: 0318
touches: crates/djs-core/src/buf.rs, builtins with Rust output buffers (uri, string case/normalize, json stringify, dense join, string iterator, compiler buffers for eval, regexp replace/match/split results), crates/djs-core vm snapshot writer, tests
guide: docs/guide/limits.md

## Goal
A script must never trap the engine (pi review, session 21ee230d). 0318 fixed split/replace
and the host's unsigned reads; its probe (no cap, wasm) still finds traps and slow ends.
See 0318's Follow-ups and log for the sizes.

Traps: encodeURI / encodeURIComponent / escape of 4e8 'é'; toUpperCase of 5e8 'ß';
normalize("NFKD") of 2e8 U+FDFA (also 50 s); JSON.stringify of a 5e8-unit string; join with
a 1e7-unit separator over 1e3 elements; eval of a 2e8-unit array literal; Run.snapshot of a
heap with a 1e9-unit string (one 2 GB allocation); the string iterator's Vecs (10 B per
unit outside the cap).
Slow ends before out of host memory: replaceAll("x", "") of 5e8 "xy" 216 s; replace(/a/g, ...)
of 3e8 > 90 s; match(/a/g) of 3e8 64 s; split(/a/) 32 s.

## Design
- One mechanism, not a MAX_LEN per builtin: Rust-side output/work buffers grow through a
  fallible helper bounded by the heap's room (`Heap::room`, `buf::try_push` from 0318), so
  they end in the ordinary out-of-memory error (cap) or "out of host memory".
- A probe test that runs every string/array/JSON/URI/regexp builtin with a huge-output
  input natively under a small cap and asserts out of memory, never a panic; cheap enough
  for the gate. Plus the wasm cases that only trap past isize::MAX, behind an env var.
- Mind the size budget (0318 left 32 B; 0319 is asking the owner for more): prefer
  shared helpers; record the cost.

## Acceptance criteria
- [ ] Every case above ends with out of memory / out of host memory (no trap), each slow
      case in seconds at most (table in the log)
- [ ] The probe test; snapshot of a huge heap fails cleanly (or streams)
- [ ] limits.md current

## Log
- Mechanism: `buf::Grow<T>` (crates/djs-core/src/buf.rs), a Rust work/output buffer that
  grows fallibly and only up to a maximum length taken from `Heap::room()`; once it cannot
  grow it drops pushes and remembers why, and `finish()` reports `OutOfMemory` (the cap) or
  `HostOutOfMemory` (refusal / past isize::MAX). Loops that fill it need no error path.
  0318's `buf::try_push` (early-return form) for the few element buffers. Input copies of
  strings go through one fallible `Heap::str_to_utf16` (try_reserve; the four private
  `units()` copies now call it). Sites changed:
  - uri.rs: encode/decode/escape/unescape outputs (Grow<u16>, hinted with the input length).
  - string.rs: to_case and well_formed write Grow<u16>; their per-unit code-point list
    (`code_points_of`, 8/16 B per unit) is now an iterator over `code_point(u, i, back)`
    (Final_Sigma scans both ways); locale_compare iterates too; code_points (the string
    iterator) and interp `array_spread` (`[...s]`) push values with `try_push`.
  - unicode/normalize.rs: `normalize(.., max)` decomposes/composes into Grow<u32>/Grow<u16>,
    stops decomposing once full (was 50 s for nothing past the cap).
  - dense.rs join: the pieces with try_push, the general path's output Grow<u16> (stops at
    once; the 1e3 x 1e7-unit separator case was 119 s natively before the early stop);
    `dense_range` and `join_flat_latin1` reserve fallibly and decline on refusal.
  - json/stringify.rs: a string is quoted in SPILL_AT pieces with a spill after each (not
    split inside a surrogate pair), so its escapes (6 units per unit) never sit in one
    buffer; `json::quote` (%JsonQuote, the slow path) is that serializer's string case.
  - compiler: `CodeBuf<Phase1>` grows its instructions fallibly within the heap's room
    (FuncState::new takes it), failing the compile with `CodeError::Heap` -> the parser's
    out of memory (`eval` of a 2e8-element literal outgrew the address space).
  - regexp replace (%RegExpReplaceRaw): out of memory once the output passes the room.
  - snapshot: each string's copy reserves fallibly (a refusal "out of host memory"), the
    output buffer is reserved once for strings + sources + records (it had doubled to 2 GB),
    and djs-wasm moves the snapshot into the out buffer instead of copying it.
- Tried and dropped: keeping replace's output in the heap across suspensions (a rope, then
  grown in place) fixes its quadratic resume copy, but the heap's size during the slices then
  depends on the fuel slicing: the determinism test (harvest re-runs on another slice) saw
  different snapshot bytes. Back to the copy; see Follow-ups.
- Probe test: crates/djs-core/tests/allocs.rs (its counting allocator now also tracks
  bytes held and can refuse past a limit, as wasm32 memory does): 32 huge-output cases under
  an 8 MiB cap with Rust allocations refused past 4 caps; each must end in out of memory /
  out of host memory / invalid string length, never abort (an infallible growth aborts the
  test binary, naming the case). ~2 s in the dev build. `a_snapshot_without_memory_is_refused`
  snapshots a 6 MB string under limits 4..40 MiB: refused or made, never aborted. The wasm
  cases that only trap past isize::MAX: js/test/huge.test.ts behind DJS_TEST_HUGE=1 (7
  cases, 1.5-20 s each, GiBs).
- Measured (wasm release package, node, no cap; each case alone):

  | case | before (0318 probe) | now |
  |---|---|---|
  | encodeURIComponent 4e8 'é' | trap | out of host memory, 7.8 s |
  | escape 4e8 'é' | trap | out of host memory, 4.1 s |
  | toUpperCase 5e8 'ß' | trap | out of host memory, 13.8 s |
  | normalize NFKD 2e8 U+FDFA | trap, 50 s | out of host memory, 30 s (table_decomposition ~1 µs/char) |
  | JSON.stringify 5e8 '\u0001' | trap | RangeError invalid string length, 1.6 s |
  | join(1e7-unit sep) x 1e3 | trap | out of host memory, 0.14 s |
  | eval of a 1e8-element literal | trap (111 s) | out of host memory, 11 s |
  | [...s] 3e8 / 2e8 '€' | host OOM / Vecs outside the cap | out of host memory, 1.7 / 2.1 s |
  | replaceAll('x','') 5e8 'xy' | 216 s | out of host memory, 9.6 s |
  | replace(/a/g,'xyz') 3e8 | > 90 s | > 200 s (quadratic across suspensions, see Follow-ups) |
  | match(/a/g) 3e8 | 64 s | 28 s, out of host memory |
  | split(/a/) 3e8 | 32 s | 3.3 s |
  | Run.snapshot, 1e9-unit string | trap (2 GB alloc) | made (0.93 GiB, out pointer 2.5 GB); loading it into a second sandbox: refused, out of host memory |

  Under a cap the same builtins end at the room (the native probe: milliseconds).
- Speed (wasm, vs main before 0318): toUpperCase 2e6 units x20 458 -> 382 ms, encodeURIComponent
  390 -> 369, [...s]+normalize 1401 -> 1292, JSON.stringify of a 15 MB string x5 221 -> 191,
  join of 2e5 numbers x50 192 -> 243 (+25%: digits pushed one by one into Grow).
- Size before the rebase (shipped module, gzip): main 499,100; this branch 500,550: +1,450. By area (raw bytes, per-function diff with names): snapshot ~830, URI
  ~740, case/well-formed/code points ~750, `str_to_utf16`'s chunk loop ~370, Grow itself
  ~590, join ~340, `[...s]` ~270, compiler ~190, JSON ~170 net; minus ~2,900 removed
  (the old quote, the units copies, code_points_of's list). Tried: dyn closures, inline vs
  out-of-line pushes (inline: +450 gzip for ~parity speed; out-of-line kept).
- Rebased on main dede937d (0319 merged, ceiling 500,429, D3861): conflicts in dense.rs
  (dense_range is fallible and charges per step now: both kept) and string.rs (0319's
  `charge_units(..)?`). Size on the shipped module (scripts/build-wasm.sh, gzip -9):
  main 500,417, branch 501,851: **+1,434 B gz** (raw +3,347). join of numbers: digits
  appended in bulk and short pieces by a loop (memmove per piece showed in the profile):
  +29% -> +16% vs main.
- Speed vs main dede937d (wasm, node, median of two): join of 2e5 numbers x50 248 -> 291 ms
  (+16%), toUpperCase 2.8 MB x20 384 -> 412 (+7%), encodeURIComponent x20 380 -> 416 (+9%),
  [...s] + normalize NFD 1,422 -> 1,281 (-10%), JSON.stringify of a 15 MB string x5 212 ->
  189 (-11%).
- Owner approved D3891. Rebased on main 365f6a19 (0320 merged, ceiling 500,824): no
  conflicts; regen changed nothing. Size: main 500,824, branch 502,170: +1,346 B gz (raw
  +3,346); the ceiling 502,170 and `budget_allowance_gzip` 5,954 (tests/scores/size.tsv),
  D3891 with these numbers.
- Checked: djs-core lib, allocs, e2e (all modes), djs-wasm, djs-bgen, test262
  (String.prototype, encode/decodeURI(Component), JSON, Array.prototype.join,
  RegExp.prototype[@@replace], eval, Function), difftest builtins + codemode with
  --suspend-every 97 --gc-stress, all js tests, djs-docs check.
- Guide: limits.md (builtins' buffers bounded by the room, no trap), snapshots.md (refused
  with out of host memory when the strings cannot be copied).

## Follow-ups
- replace(/re/g, ...) across suspensions copies the output so far out of the heap and back
  at every resume: quadratic in the number of fuel slices (3e8 'ab' > 200 s in wasm without
  a cap). A fix has to keep the heap's size independent of the slicing: spill the output into
  the heap at output-length checkpoints (as JSON.stringify does), with only the pending
  units in the progress record.
- match(/a/g) of 3e8: ~200 ns/match through the bytecode loop (result objects per match):
  a split_raw-like intrinsic for pristine global regexps would make it seconds.
- normalize: `table_decomposition` ~1 µs per character (90% of NFKD's time).
- The snapshot's string table copies every string once before the output does it again
  (2x the strings at the peak); writing them straight from the heap would halve it.
- join of numbers is still 16% slower than main (Grow's per-piece reserve check).

## Result
- No builtin traps on a huge output (D3890): Rust work and output buffers grow through
  `buf::Grow` (fallible, bounded by `Heap::room()`), string copies through the fallible
  `Heap::str_to_utf16`; the URI functions, case mapping, toWellFormed, normalize,
  localeCompare, join, JSON quoting (in spilled pieces), the string iterator, `[...s]`,
  RegExp replace, a compile's phase-1 code and the snapshot writer end in out of memory /
  out of host memory / RangeError instead. Every trap case of 0318's probe now ends that way
  in wasm without a cap (table in the log); a snapshot of a 1e9-unit string works.
- Tests: `djs-core/tests/allocs.rs` (huge outputs under an 8 MiB cap with Rust allocations
  refused past four caps; snapshots refused, not aborted), js/test/huge.test.ts (the wasm
  cases, DJS_TEST_HUGE=1).
- Size +1,346 B gz (D3891). Known gaps: Follow-ups (replace(/g) quadratic under slicing,
  match(/g) per-match cost, normalize's lookup, join of numbers +16%).

# 0326: Global regexp operations at speed: replace linear under slicing, match/replace(fn) fast paths

status: done
agent: pbuild
branch: issue/0326-regexp-global
depends-on: 0325
touches: crates/djs-core/src/regexp (exec, replace/split/match progress records), builtins/string-regexp.ts, builtins/regexp.ts, crates/djs-core/src/builtins (fast paths), tests
guide: docs/guide/benchmarks.md if numbers there change

## Goal (owner: "the regex stuff is a bit sad")
Measured on main 81901388 vs f868622d (wasm, node, one 1M-fuel slicing; no regression from
0318-0322, these are old):
- `s.replace(/a/g, "c")`: 1e6 31 ms, 1e7 321 ms, 3e7 1,844 ms: superlinear. Each resume
  after a fuel slice copies the output so far (0322's log); 3e8 > 200 s.
- `s.match(/a/g)` of 1e7 ("ab" repeated): 2.2 s, ~440 ns per match (5e6 matches).
- `s.replace(/a/g, fn)`: ~1.4 us per match.
- `split(/a/)` 1e7: 460 ms; `replaceAll("a", ...)` 1e7: 480 ms (string search, compare).
Compare against QuickJS (dquickts qjs) for each case.

## Design notes
- replace's output must not make the heap depend on the slicing (D3890): move the output
  into the heap at points set by output length (as JSON.stringify does), keeping only the
  unmoved part in the progress record; use 0325's shared builder.
- match(/g) and replace(/g) with an unmodified RegExp (original exec, lastIndex
  protocol unobservable) can run the matcher in a leaf loop like split's fast path, with
  per-step charges (0319) and interrupt polls (0320) inside.

## Acceptance criteria
- [x] replace(/a/g) linear (1e7 -> 3e7 scales ~3x), 3e8 in seconds or a clean OOM
- [x] match(/g), replace(/g, str), replace(/g, fn), split(/re/) per-match costs within ~1.5x
      of QuickJS (table in the log)
- [x] fuel and determinism: same result/fuel for any slicing, budget stops and interrupts
      still prompt; difftest + test262 RegExp/String clean

## Log
- Measured: wasm shipped module in node through the Sandbox (scripts/perf/wasm-run.ts,
  pi's 10,000-fuel slices unless said), median of 3; QuickJS: ~/Development/dquickts/qjs,
  the same body timed with Date.now(), median of 3 (work/scratch/0326: w/*.js, djs-run.sh,
  qjs-run.sh). Strings are 'ab' repeated; times include making the string.

  | case | matches | djs before | djs now | qjs | now / qjs |
  |---|---:|---:|---:|---:|---:|
  | `replace(/a/g, "c")`, 1e7 units | 5e6 | 16,295 ms (315 at 1M-fuel slices) | 178 | 948 | 0.19 |
  | same, 3e7 units | 1.5e7 | (1,840 at 1M slices) | 528 | 2,508 | 0.21 |
  | `replace(/(a)/g, "[$1]")`, 1e7 | 5e6 | 649 (1M) | 233 | 1,147 | 0.20 |
  | `match(/a/g)`, 1e7 | 5e6 | 2,206 | 289 | 365 | 0.79 |
  | `replace(/a/g, fn)`, 1e6 | 5e5 | 663 | 134 | 115 | 1.17 |
  | `split(/a/)`, 1e7 | 5e6 | 437 | 300 | 533 | 0.56 |
  | `replaceAll("a", "c")`, 1e7 | 5e6 | 406 | 404 | 56 | 7.2 |
  | `while (r.exec(s))`, 1e6 | 5e5 | 194 | 198 | 30 | 6.6 |
  | `for of matchAll(/a/g)`, 1e6 | 5e5 | 344 | 348 | 32 | 11 |

  Per match: match 58 ns (qjs 73), replace(fn) 268 ns (qjs 230), split 60 ns (qjs 107),
  replace(str) 36 ns (qjs 190). 1e7 → 3e7 scales 2.97x. 3e8: `"ab".repeat(1.5e8)
  .replace(/a/g, "c")` 5.3 s, `"a".repeat(3e8).replace(/a/g, "xyz")` 10 s, match of 1e8 3 s
  (js/test/huge.test.ts has the first and a match).
- replace(/g, str): output into the heap in 4,096-unit pieces at points set by its length
  (concatenated: append buffers make it mostly one cell); the record keeps the moved part
  and the pending units. D3910.
- match(/g) and replace(/g, fn): `%RegExpMatchesRaw` (strings, or spans for the calls in
  `ReplaceSpans`), one loop with `RegExpSplitRaw` (`regexp_scan_raw`; separate it was
  ~2.4 KB raw), appending with `set_element_fast` (split got faster with it: 437 → 300 ms).
  `String.prototype.match` with a pristine global RegExp goes straight to the leaf.
- Interrupt polls in the match loops (`leaf_poll`): js test case `s.replace(/./g, '')`
  (allocates nothing) stopped 9 s late without them; with them within the 100 ms bound.
- Determinism: slices.rs `regexp-global` case (replace with captures and widening, match,
  split, replace(fn)): byte-identical arenas and fuel for slices 997, 101, 20,011 with
  restores and 1.
- Size: the leaf and the pieces cost ~+500 B gz over the ceiling; paid by the 0325
  follow-up (owner/coordinator OK): `sort::sort_by` through `try_sort_indexes`, −880 B gz.
  501,066 → 500,868; ceiling 500,900. Tried and dropped: match result objects' three
  properties in one shape walk (`shaped_from_entries`): exec −10% for +188 B gz.
- Outside `touches:`: crates/djs-core/src/sort.rs (`sort_by`'s body), heap/string.rs
  (`concat_ranges` takes a flat piece without the leaf walk: joins of many short pieces
  −13%), bytecode/intrinsics.rs (the new intrinsic; generated files by regen), js tests.
- Checked: djs-core all tests, test262 RegExp, String, annexB, Array sort, Object.keys,
  Reflect.ownKeys; difftest whole corpus (ratchet: 6 expected, no new) and builtins,
  codemode, codemode-harvest under --suspend-every 97 --gc-stress; js tests (dev module),
  huge.test.ts's new case; clippy; djs-docs check.
- Guide: limits.md (replace's output is moved into the heap as it grows). benchmarks.md's
  tables are generated from recorded runs: not re-recorded here.

## Follow-ups
- `exec` per call ~400 ns vs QuickJS ~60 (a `while (r.exec(s))` loop, matchAll 11x): the
  leaf's own lookups (own lastIndex, original exec), matcher setup, and the match array's
  three defines (a fifth: one shape walk saves 10% for +188 B gz). The recorded workloads
  (benchmarks.md) have exec and matchAll ahead of QuickJS; this is the tiny-match case.
- `replaceAll(string, string)`: 7x QuickJS on one-unit matches (index_of's setup per
  match, two pieces per match); a search in place over one-byte views saved 18% for
  +83 B gz.

## Result
- replace(/g, string) is linear under any slicing (D3910): its output moves into the heap
  in pieces. match(/g) and replace(/g, fn) find their matches in one leaf
  (`%RegExpMatchesRaw`, shared with split). Per match within 1.2x of QuickJS or faster
  (table in the log). The match loops poll the host's interrupt.
- `sort::sort_by` shares one merge: −880 B gz. Module 501,066 → 500,868 B gz, ceiling
  500,900.
- Known gaps: exec loops, matchAll and replaceAll of strings (follow-ups).

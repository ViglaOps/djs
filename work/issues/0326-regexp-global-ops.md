# 0326: Global regexp operations at speed: replace linear under slicing, match/replace(fn) fast paths

status: in-progress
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
- [ ] replace(/a/g) linear (1e7 -> 3e7 scales ~3x), 3e8 in seconds or a clean OOM
- [ ] match(/g), replace(/g, str), replace(/g, fn), split(/re/) per-match costs within ~1.5x
      of QuickJS (table in the log)
- [ ] fuel and determinism: same result/fuel for any slicing, budget stops and interrupts
      still prompt; difftest + test262 RegExp/String clean

## Log

## Follow-ups

## Result

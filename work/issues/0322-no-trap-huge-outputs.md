# 0322: No builtin traps on a huge output: one bounded, fallible output buffer

status: in-progress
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

## Follow-ups

## Result

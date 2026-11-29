# 0325: Win back 0322's size: output built in the arena, strings read in place

status: in-progress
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
- [ ] Shipped module smaller than 502,170 B gz by most of 0322's +1,346 (target: back
      under 501,200); the ceiling lowered to the new size
- [ ] 0322's probe test (allocs.rs) and huge.test.ts still pass; no speed regression
      beyond noise on the touched builtins (and join of numbers back to main's speed if
      it falls out)

## Log

## Follow-ups

## Result

# 0316: Strings across the bridge at memcpy speed; cheaper sync host calls

status: in-progress
agent: coordinator
branch: issue/0316-bridge-memcpy
depends-on: -
touches: js/src/ (sandbox.ts, wire.ts, reader.ts), crates/djs-wasm (a two-byte reserve export, ABI), js/test/, tests/scores/status.tsv, docs/guide/benchmarks.md
guide: docs/guide/benchmarks.md, docs/guide/host.md (if it describes the string path)

## Goal (owner)
V8 and djs store strings the same way (Latin-1 bytes or UTF-16 units), so a string should
cross the bridge at about a memcpy. Today a 1 MB ASCII string goes in in ~141 µs (memcpy:
~12 µs) and a 1 MB non-ASCII string in ~1,960 µs (UTF-8 round trip; `buf.write(s,
"utf16le")`: ~32 µs). Psychoscript, which shares the host's strings, wins edit-1m (0.175 vs
0.37 ms) and the 1,000 small calls (1.73 vs 3.22 ms; a profile shows ~63% of that run in
the Sandbox's JS glue). Try the one-copy paths, then re-record the bridge benchmarks.

## Acceptance criteria
- [ ] Long strings in: reserved one-byte or two-byte string filled in place with Node's
      `Buffer.write` (latin1 / utf16le); browsers keep a portable path
- [ ] Strings out: no needless work around latin1Slice/ucs2Slice
- [ ] Per sync host call: fewer allocations in the glue (out words, encoder, reader views,
      clock)
- [ ] Bytes in with one copy if cheap to add
- [ ] Tests for the new paths (one-byte non-ASCII Latin-1, two-byte, lone surrogates)
- [ ] Bridge benchmarks re-recorded, benchmarks.md prose updated

## Log

## Follow-ups

## Result

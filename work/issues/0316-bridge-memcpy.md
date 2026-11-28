# 0316: Strings across the bridge at memcpy speed; cheaper sync host calls

status: done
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
- [x] Long strings in: reserved one-byte or two-byte string filled in place with Node's
      `Buffer.write` (latin1 / utf16le); browsers keep a portable path
- [x] Strings out: no needless work around latin1Slice/ucs2Slice (one Buffer over the memory)
- [x] Per sync host call: fewer allocations in the glue (out words, encoder, reader views,
      clock)
- [x] Bytes in with one copy
- [x] Tests for the new paths (one-byte non-ASCII Latin-1, two-byte, lone surrogates)
- [x] Bridge benchmarks re-recorded, benchmarks.md prose updated

## Log

- 2026-11-29 (coordinator): baseline (quiet, load ~3): text-1m in 0.147, text-10m 1.32,
  unicode-1m 2.06, bytes-1m 0.233 ms; calls-1000 3.36 ms, edit-1m 0.27 ms.
- Lone long strings: `vm_string_reserve(vm, len, two_byte)` (ABI 16) + `Buffer.write`
  latin1/utf16le; width from `/[^\x00-\xff]/` (O(1) on V8 one-byte strings).
- Glue: profile of calls-1000 had outWords 17%, Encoder construction 11.5%, Reader views
  ~5%, setClock's Date 2.6%. Fixed all four; same-sandbox 1,000 calls 2.06 -> 1.25 ms.
  The VM side (vm_run re-entry, describe_call's Vec, decode, dlmalloc) is now ~half.
- Bytes: `vm_bytes_reserve` (op 63); BYTES decode writes once (`alloc_cell_init`).
- Strings inside values: wire tag 0x13 Latin-1 (values only), 0x11 UTF-16 for wide long
  strings, both Buffer-written; `Heap::alloc_utf16_le` copies two-byte payloads as is.
  docs/wire.md updated; gen-cross has long Latin-1/UTF-16 cases.
- D3770. Size +520 B gzip (498,749 of the 499,132 ceiling: 383 B left).
- Re-recorded (load 3.0): `status.py size`, `heap` (heap/string-10mib-staged-memory replaced
  by heap/string-10mib-two-byte-memory), `engines --engines djs` (runs bridge too).
  ASCII 10 MB out is bimodal (0.15 / 0.6 ms) on main and the branch alike (V8 external
  string allocation); the recorded median is the slow mode.
- Guide: benchmarks.md (bridge prose, the djs path row, small calls), host.md (wire strings,
  in-place strings and bytes, ops table), goals.md (cheap data passing sentence).

## Follow-ups

- The VM's side of a sync host call (~0.6 µs): describe_call allocates a Vec per call,
  vm_run re-entry (Exec::new), dlmalloc/RawVec growth per call; one export that returns
  the call record and takes the result would also drop ~5 crossings.
- Reservation cost dominates large strings now (zeroing + fresh pages: 1 MB ASCII 66 µs vs
  ~12 µs memcpy): an uninitialized reservation (the host writes every unit anyway).
- Browsers: no Buffer, so long non-ASCII strings still go through UTF-8 (a two-byte write
  via a Uint16Array loop measured no faster than encodeInto).
- The size budget has 383 B left.
- pi's engine (other repo) needs the ABI 16 package.

## Result

Host values cross the bridge at about a memcpy where the host has `Buffer`:
- 1 MB ASCII string in 0.147 -> 0.071 ms, 10 MB 1.32 -> 0.66, 1 MB non-ASCII 2.06 -> 0.126;
  inside an object (`{content}`, 1 MB) two-byte 2.65 -> 0.32, Latin-1 1.9 -> 0.12 ms.
- 1 MiB Uint8Array in 0.233 -> 0.069 ms.
- 1,000 small sync calls (fresh VM) 3.36 -> 1.94 ms (QuickJS 1.69, Psychoscript 1.73).
- edit-1m 0.37 -> 0.24 ms (Psychoscript 0.175).
ABI 16: `vm_string_reserve(vm, len, two_byte)`, new `vm_bytes_reserve(vm, len)`; wire tag
0x13 (Latin-1). Hosts without Buffer keep the UTF-8 paths (and D2551's ASCII in-place).

# Status

Where djs stands, in generated numbers. Counts that follow from the repository (test262,
the difftest corpus, the base image, the engine's tables) are recomputed on every merge.
Measurements that need a build or a benchmark (the module's size, the speed against
quickjs-wasi) are recorded in `tests/scores/status.tsv` by `scripts/status.py`, with the
commit they were measured at. Figures in the prose of other pages come from the same
records; [the last section](#every-recorded-measurement) lists them all.

## Conformance

<!-- gen:status conformance -->
- test262 (at dquickts' pinned commit): djs passes **39,325 of the 39,365** tests in the
  active group (99.9%; 53,597 tests in all, the rest skipped by design). The 40 known
  failures are listed with reasons in `tests/test262/expected-failures.txt`; dquickts'
  qjs fails 17 active tests under the same runner.
- The differential corpus (codemode scripts, console and result formatting, error
  messages, TypeScript, dquickts' own tests): **654 of 665** cases match qjs; 6 known
  failures (`tests/corpus/expected-failures.txt`) and 5 skipped as non-goals.
<!-- /gen -->

[How djs is tested](testing.md) explains the suites and the ratchets.

## Speed in wasm

Machine instructions retired by node running each workload once, minus an empty run, for
djs-wasm and for quickjs-wasi, the QuickJS build that codemode hosts use today
(`scripts/perf/wmeasure.py`). Unlike time, instruction counts repeat to within a fraction
of a percent even on a loaded machine. [Benchmarks](benchmarks.md) compares more engines.

<!-- gen:status speed -->
| workload | djs-wasm | quickjs-wasi | ratio |
| --- | ---: | ---: | ---: |
| tight loop | 3.9G | 15.3G | 0.26 |
| property access (prop1) | 1.5G | 5.4G | 0.28 |
| strings (split, slice, join, ...) | 1.6G | 5.8G | 0.28 |
| arrays | 5.2G | 16.3G | 0.32 |
| JSON round trips | 1.0G | 2.0G | 0.51 |
| JSON with Dates | 0.8G | 1.7G | 0.46 |
| for-of | 3.5G | 7.0G | 0.50 |
| calls | 2.1G | 3.9G | 0.53 |
| push/pop and string methods | 2.9G | 2.9G | 1.00 |
| an agent-like script | 5.3G | 6.9G | 0.78 |
| forEach | 3.6G | 5.8G | 0.62 |
| map/filter/reduce (higher-order) | 3.9G | 4.5G | 0.85 |

Machine instructions per workload (`scripts/perf/w/`), measured at edd129067f,
2026-11-21; lower is better.
<!-- /gen -->

## Size

<!-- gen:status size -->
`djs_wasm.wasm`, the one module djs ships, is 1,163 KB (499 KB gzip, 419 KB brotli): 987
KB of code, 79 KB of data, and the base image (the initialized realm with all builtins,
192 KB) coded to 45 KB in a custom section. Module sizes measured at 89f83fc2a6,
2026-11-28.
<!-- /gen -->

## The engine in numbers

<!-- gen:status inventory -->
| | count |
| --- | ---: |
| opcodes ([reference](ref-opcodes.md)) | 215 |
| cell kinds ([reference](ref-cells.md)) | 26 |
| intrinsics ([reference](ref-intrinsics.md)) | 472 |
| builtins in `builtins/*.ts` | 459 |
| of them `@native` (also compiled to Rust) | 8 |
| of them `@fast` (a Rust leaf entry) | 50 |
| difftest corpus cases | 665 |
| base image, bytes | 191,672 |
<!-- /gen -->

## Every recorded measurement

Each line is one number in `tests/scores/status.tsv`; `scripts/status.py` says how each
is taken. The measurements of the agent host djs was built for are [on its page](pi.md).
Sizes are in bytes, times in milliseconds (`-ms`) or microseconds (`-us`), speeds in
millions of machine instructions.

<!-- gen:status recorded -->
| measurement | value | measured at |
| --- | ---: | --- |
| `bounds/gzip` | 9222 | 9041ad864d, 2026-11-21 |
| `bounds/instructions-max-pct` | 31.4 | 9041ad864d, 2026-11-21 |
| `bounds/instructions-median-pct` | 23.5 | 9041ad864d, 2026-11-21 |
| `bounds/load` | 3.3 | 9041ad864d, 2026-11-21 |
| `fuel/slice-us` | 8.6 | 211ecfb72c, 2026-11-21 |
| `heap/append-10m-memory` | 34078720 | 89f83fc2a6, 2026-11-28 |
| `heap/json5/dictionary` | 152.0 | 89f83fc2a6, 2026-11-28 |
| `heap/json5/shape` | 104.0 | 89f83fc2a6, 2026-11-28 |
| `heap/literal4/dictionary` | 112.0 | 89f83fc2a6, 2026-11-28 |
| `heap/literal4/shape` | 72.0 | 89f83fc2a6, 2026-11-28 |
| `heap/load` | 3.0 | 89f83fc2a6, 2026-11-28 |
| `heap/sandbox-memory` | 524288 | 89f83fc2a6, 2026-11-28 |
| `heap/string-10mib-memory` | 16121856 | 89f83fc2a6, 2026-11-28 |
| `heap/string-10mib-two-byte-memory` | 31850496 | 89f83fc2a6, 2026-11-28 |
| `native/arrays-x` | 3.74 | 35ed5ab789, 2026-11-05 |
| `native/foreach-x` | 2.1 | 35ed5ab789, 2026-11-05 |
| `speed/arrays/djs-wasm` | 5228.5 | edd129067f, 2026-11-21 |
| `speed/arrays/qjs-wasi` | 16345.8 | edd129067f, 2026-11-21 |
| `speed/calls/djs-wasm` | 2069.1 | edd129067f, 2026-11-21 |
| `speed/calls/qjs-wasi` | 3901.1 | edd129067f, 2026-11-21 |
| `speed/foreach/djs-wasm` | 3587.2 | edd129067f, 2026-11-21 |
| `speed/foreach/qjs-wasi` | 5781.2 | edd129067f, 2026-11-21 |
| `speed/forof/djs-wasm` | 3466.9 | edd129067f, 2026-11-21 |
| `speed/forof/qjs-wasi` | 6952.6 | edd129067f, 2026-11-21 |
| `speed/higher-order/djs-wasm` | 3861.3 | edd129067f, 2026-11-21 |
| `speed/higher-order/qjs-wasi` | 4536.6 | edd129067f, 2026-11-21 |
| `speed/json-date/djs-wasm` | 783.3 | edd129067f, 2026-11-21 |
| `speed/json-date/qjs-wasi` | 1710.4 | edd129067f, 2026-11-21 |
| `speed/json/djs-wasm` | 1024.7 | edd129067f, 2026-11-21 |
| `speed/json/qjs-wasi` | 2024.3 | edd129067f, 2026-11-21 |
| `speed/load` | 3.7 | edd129067f, 2026-11-21 |
| `speed/prop1/djs-wasm` | 1513.3 | edd129067f, 2026-11-21 |
| `speed/prop1/qjs-wasi` | 5395.0 | edd129067f, 2026-11-21 |
| `speed/push-pop/djs-wasm` | 2858.3 | edd129067f, 2026-11-21 |
| `speed/push-pop/qjs-wasi` | 2865.6 | edd129067f, 2026-11-21 |
| `speed/strings/djs-wasm` | 1612.3 | edd129067f, 2026-11-21 |
| `speed/strings/qjs-wasi` | 5779.0 | edd129067f, 2026-11-21 |
| `speed/tight/djs-wasm` | 3918.9 | edd129067f, 2026-11-21 |
| `speed/tight/qjs-wasi` | 15330.6 | edd129067f, 2026-11-21 |
| `startup/instantiate-us` | 22.4 | eff46ec6ce, 2026-11-21 |
| `startup/load` | 3.3 | eff46ec6ce, 2026-11-21 |
| `startup/sandbox-run-us` | 85.7 | eff46ec6ce, 2026-11-21 |
| `startup/sandbox-us` | 62.2 | eff46ec6ce, 2026-11-21 |
| `startup/vm-new-us` | 2.7 | eff46ec6ce, 2026-11-21 |
| `wasm/base-coded` | 44904 | 89f83fc2a6, 2026-11-28 |
| `wasm/brotli` | 418855 | 89f83fc2a6, 2026-11-28 |
| `wasm/bytes` | 1162842 | 89f83fc2a6, 2026-11-28 |
| `wasm/code` | 987259 | 89f83fc2a6, 2026-11-28 |
| `wasm/data` | 78748 | 89f83fc2a6, 2026-11-28 |
| `wasm/gzip` | 498749 | 89f83fc2a6, 2026-11-28 |
| `wasm/ops` | 58 | 89f83fc2a6, 2026-11-28 |
| `wire/decode-vs-json-objects` | 2.16 | ab471c4906, 2026-11-21 |
| `wire/decode-vs-json-string` | 2.81 | ab471c4906, 2026-11-21 |
| `wire/read-vs-json-objects` | 1.52 | ab471c4906, 2026-11-21 |
| `wire/read-vs-json-text` | 9.06 | 6738f3ebb5, 2026-11-21 |
<!-- /gen -->

# 0315: Benchmarks page: legible runaway-scripts table, size chart from npm

status: in-progress
agent: coordinator
branch: issue/0315-bench-tables-legible
depends-on: -
touches: crates/djs-docs/src/status.rs, docs/guide/benchmarks.md, docs/guide/gen/
guide: benchmarks.md

## Goal

The owner: the "Runaway scripts" outcome table is unreadable (every cell spells out
outcome, error, cause and time). Use icons for the outcomes, footnotes for the odd
cases. And the "Download size" chart should show the npm tarball and its unpacked size
instead of the wasm module's, so that every engine (Psychoscript too) compares.

## Log

## Result

## Follow-ups

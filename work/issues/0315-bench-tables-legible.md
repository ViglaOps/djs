# 0315: Benchmarks page: legible runaway-scripts table, size chart from npm

status: done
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

- status.rs `traps`: a cell is an outcome icon (✅ caught, 🛑 stopped, 🏁 completed,
  ⚠️ no result, ⏳ hung, 💥 crashed/trapped/guard) plus the caught error's class; the
  per-cell time moved to one `time` column (fastest–slowest run of the case, killed runs
  left out). Each case names the limit it runs into; a run ended by another limit, a
  caught `null` or classless error, a trap/crash cause or a failed fresh VM gets a
  numbered superscript footnote, listed under the table with a legend of the icons used.
- `chart engines-size`: panels npm tarball and unpacked, engines on npm only (the
  QuickJS releases built here are not); the table keeps the wasm columns.
- Owner, second round: no colored emoji, and the marks should say good or bad from the
  host's side (a stop at the budget is the wanted result). Now ✓ (kept within its
  limits; with the caught error's class, or bare where the engine ended the run) and ✗
  (no result, hung, crashed, or a memory cap that did not hold); the details are
  footnotes.
- Owner, third round: no error classes in the table; show that the memory cap holds.
  Each cell is now the mark and the run's peak memory (linear memory, which never
  shrinks; Psychoscript's V8 heap peak; a killed process's resident size), so the
  separate traps-memory table is gone (generator and region). A run whose memory went
  past 1.25x the 64 MiB cap is ✗ with a footnote (the emscripten builds, Psychoscript).
  Several footnotes on one cell are sorted and comma-separated.
- benchmarks.md: Download size prose leads with the npm comparison. Guide pages: only
  benchmarks.md.

## Result

Runaway-scripts table: icons and footnotes instead of spelled-out cells. Download-size
chart: npm tarball and unpacked size. No new data recorded.

## Follow-ups

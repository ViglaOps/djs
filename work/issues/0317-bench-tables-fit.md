# 0317: Benchmarks page: wide tables fit the text column

status: in-progress
agent: coordinator
branch: issue/0317-bench-tables-fit
depends-on: -
touches: crates/djs-docs/assets/style.css, crates/djs-docs/src/status.rs, docs/guide/benchmarks.md, docs/guide/gen/
guide: benchmarks.md

## Goal

The owner: the tables on the benchmarks page are too wide and scroll. The engine-per-
column tables (run time, memory, bridge in/out, end to end, runaway scripts) need
766-867 px at their narrowest, against a 758 px text column on a 1280 px window (832 px
at 1440), and even where they fit, headers break mid-word and cells wrap.

## Acceptance criteria

- [ ] Tables of 7 or more columns use half the side padding and keep their data cells
      on one line (style.css).
- [ ] Engine-per-column headers use short names (emscr., emscr. NG; Psychoscript may
      hyphenate); rows and charts keep the full names; the page says what the short
      names stand for.
- [ ] Every benchmarks table fits a 758 px column (measured in Chrome).

## Log

## Follow-ups

## Result

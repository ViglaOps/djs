# 0317: Benchmarks page: wide tables fit the text column

status: done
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

- [x] Tables of 7 or more columns use half the side padding and keep their data cells
      on one line (style.css).
- [x] Engine-per-column headers use short names (emscr., emscr. NG; Psychoscript may
      hyphenate); rows and charts keep the full names; the page says what the short
      names stand for.
- [x] Every benchmarks table fits a 758 px column (measured in Chrome).

## Log

- Measured in headless Chrome (built site, work/scratch/bench-tables): the narrowest
  widths of the 9-11 column tables were 766-867 px; cell padding (0.75rem a side) and the
  engine names (`quickjs-emscripten`, `Psychoscript`) set them. Shortening to
  "emscripten" alone gains nothing: the full name already breaks at its hyphen.
- style.css: tables with 7+ columns get padding-small at the inner sides and nowrap data
  cells. status.rs `column_label`: header names emscr., emscr. NG, Psycho&shy;script
  (rows, charts and footnotes keep the full names). Now 581-710 px; nothing on
  benchmarks, status or pi overflows at a 1280 or 1440 px window.
- Guide pages: benchmarks.md (one sentence under "The engines" naming the short labels;
  regenerated table headers).

## Follow-ups

- Guide site layout: no responsive breakpoints; below ~1100 px the column keeps its
  width and the page scrolls sideways (hide the TOC column, then the sidebar).

## Result

The benchmarks page's engine-per-column tables fit the text column from a ~1100 px
window up. Phones still scroll the wide tables, and the page layout itself has no
breakpoints (below ~1100 px the whole page scrolls sideways).

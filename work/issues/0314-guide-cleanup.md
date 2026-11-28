# 0314: Guide cleanup: short titles, current facts, less filler

status: done
agent: coordinator + page agents (gA..gH)
branch: issue/0314-guide-cleanup
depends-on: -
touches: docs/guide/*.md (not ref-*.md, not gen/), docs/guide/SUMMARY.md
guide: all pages

## Goal

The owner asked for a careful cleanup of the guide:

a) sidebar titles of two or three words,
b) every page true to the code as it is today,
c) the obvious LLM filler gone,
d) the pages focused on what matters to a reader.

## The brief (every page agent follows this)

All work happens in the shared worktree `.worktrees/ppsycho` on branch
`issue/0314-guide-cleanup`. Several agents edit there at once, each owning its own pages.

**Ownership.** Edit only your pages. When you rename or delete a section, grep
`docs/guide/` and the root `README.md` for links to its anchor and fix them with small,
exact `Edit`s (never rewrite another agent's file wholesale). Do not touch `ref-*.md`,
`gen/`, `SUMMARY.md` or `README.md` of the guide (the writing rules).

**Up to date.** Check every concrete claim against the current source: API names,
options, defaults, flags, commands, file paths, limits, error messages, behavior. Read the
code (crates/, js/, builtins/, scripts/) rather than trusting the page. Fix what is wrong;
delete what describes something that no longer exists. When unsure, run it (djs CLI:
`cargo run -q -p djs-cli -- ...` under `scripts/timeout.sh`).

**Filler to remove.**
- Openings that restate the title or announce the page ("This page explains ...", "How
  does X work, and what does it cost?").
- `> **In short.**` boxes longer than three short sentences. Keep the box (the writing
  rules ask for it), but make it a real summary of at most ~60 words.
- The same explanation repeated on several pages (the arena, suspend-anywhere, the
  goals table...): say it once where it belongs and link to it.
- Stacked qualifications and parentheticals, long colon/semicolon chains, "X, not Y" and
  "exactly"/"simply"/"that is the point" rhetoric, rhetorical questions, lists of three for
  rhythm, bold-lead bullets where two plain sentences do.
- Process trivia a reader does not need: how a number was measured beyond one sentence,
  internal tooling details, counts that do not inform a decision, edge cases of edge cases.
- `Trade-off` boxes that state nothing a reader would weigh. Keep the real ones, short.

**Focus.** Each page answers what its reader comes for: a user page says what you can do
and how, with examples; a "how it works" page goes from the problem to the design and its
key cost. Cut sections that do not serve that. A realistic target is a third to a half
shorter on the prose-heavy pages, without losing a fact a reader needs. Prefer plain,
short, present-tense sentences.

**Keep.** Generated regions (`<!-- gen:... -->` ... `<!-- /gen -->`, inline `<!--n ...-->`
numbers): never edit inside them; you may delete a whole region together with the section
it belongs to if the section goes. Live examples and their `gen:run` regions. "Where to
look" source links (check that they still exist). The rules in docs/guide/README.md
(no pi outside pi.md, no decision IDs, no history, goals by name, paths as links).

**Examples.** Avoid changing example code. If you must, say so in your report: the
coordinator runs `regen --examples` once at the end. Never run `regen` yourself (it
rewrites every page while others are editing).

**Checking.** `scripts/timeout.sh 900 cargo run -q -p djs-docs -- check` from the worktree.
It reports every page; fix errors on yours, ignore others' (they are mid-edit).

**Committing.** Commit only your own files: `git commit -m "0314: <page>: ..." -- <files>`.
If git's index lock is busy, wait a moment and retry. Never stash, never merge, never run
merge-to-main: the coordinator merges.

**Report.** A short summary per page: what was wrong (stale facts found), what was cut,
anything you were unsure about, any example change.

## Sidebar titles

Set by the coordinator in SUMMARY.md and each page's `#` heading (commit "0314: short
titles").

## Log

- Sidebar titles and page headings shortened to one to three words (SUMMARY.md).
- Nine page agents (gA..gI) rewrote disjoint page groups against the code; two reviewers
  (rev1: Using djs, rev2: How it works + status) read each part end to end for
  contradictions, repetition and leftover filler.
- Prose pages are about 25% shorter (92k -> ~75k words with the generated reference pages;
  benchmarks prose -42%, builtins -46%). Stale facts fixed on nearly every page; the
  agents' reports are in the session.
- snapshots.md: the `gen:snapshot` region described the host-code `ts` block (no pause)
  instead of the live example; the section moved under the example and now shows the
  real snapshot at the first pause.

## Follow-ups

- benchmarks.md download-size table predates snapshots in the shipped module (995 KB /
  364 KB brotli vs 1.2 MB / 418 KB elsewhere): re-record `scripts/status.py engines` on a
  quiet machine.
- rust-api.md Costs table and pi.md's figures are hand-typed measurements: move them to
  status.py keys.
- Stale code comments: `prepare_prefix` in crates/djs-core/src/vm/mod.rs (prefix strings
  do cache hashes now, `prefix_hashes_to_base`); `KeyedHasher` in heap/string.rs says a
  128-bit multiply (it is 64-bit with a fold).
- djs-cli: top-level usage text lacks `--bind`, the snapshot flags, `--debugger`,
  `--frozen`, `--tools`; some help texts mention decision IDs and docs paths.
- `djs run --body` accepts host-module imports but nothing binds them (unverified).
- compiler.md's last paragraph (recursion limit, strict mode, Script/Module goals) could
  be its own short section.

## Result

The guide has short sidebar titles, pages checked against the current code, and much
less filler. `djs-docs check` passes; no example code changed.

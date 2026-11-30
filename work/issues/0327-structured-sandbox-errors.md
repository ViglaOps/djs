# 0327: SandboxError: `stalled` kind; syntax errors with `line`/`column`

status: done
agent: coordinator
branch: issue/0327-structured-errors
depends-on: -
touches: js/src/sandbox.ts, js/test/sandbox.test.ts, js/test/imports.test.ts, docs/guide/js-api.md, docs/decisions.md
guide: docs/guide/js-api.md

## Goal (pi, session 21ee230d)
pi matches `/never settles/` in SandboxError.message and parses `SyntaxError: <message> at
<line>:<col>` to build `codemode.js:<line>:<col>`: both break silently on a wording change.

## Acceptance criteria
- [x] A promise result nothing can settle: SandboxError kind `stalled`
- [x] `syntax` errors: `line`, `column` fields, message without the position (compile
      errors and the import check)
- [x] tests (run, runAsync, TypeScript, imports); js-api.md; D3920

## Log
- 2026-11-29 (coordinator): `syntaxError()` splits the engine's `why at L:C` once;
  bodyImports builds the error from its own position. Tests pin message and fields.

## Result
`e.kind === "stalled"`; `e.line`, `e.column` on `syntax` errors, `e.message` =
`SyntaxError: why`. Other hosts of the message text: none in this repo.

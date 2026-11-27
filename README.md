[![make.fun](https://make.fun/badge/diff-speed-01-run-20261126.svg)](https://make.fun/bounty/diff-speed-01-run-20261126)
[![rank](https://make.fun/badge/diff-speed-01-run-20261126/Cm11w/diff-speed-01-run-20261126/rank.svg)](https://make.fun/bounty/diff-speed-01-run-20261126)
[![reward](https://make.fun/badge/diff-speed-01-run-20261126/Cm11w/diff-speed-01-run-20261126/reward.svg)](https://make.fun/bounty/diff-speed-01-run-20261126)

# Diff two texts faster — a faster drop-in for makefun-diff 1.0.0

An entry for [Diff two texts faster, 27 November 2026](https://make.fun/bounty/diff-speed-01-run-20261126) ($100, 1st–10th place $10 each).

`solve.js` answers exactly as makefun-diff 1.0.0 does on every case: the same patch,
the same edit script (common prefix, then common suffix, then Myers's greedy search
with the deletion tie-break), only faster. One WebAssembly call does the whole
case: the two texts go in as UTF-16 and the module tokenizes them, hash-interns
the lines, trims the common prefix and suffix, splits the middle at anchor runs
— maximal runs of lines that match in both texts and hold at least 4 lines
occurring exactly once in each text, chained by a max-weight increasing chain
so moved blocks fall out — solves each gap between anchors with the exact Myers
search, and writes the edit runs out. The patch is rendered back in JavaScript,
slicing each line from the original texts only when a hunk needs it. Anchors
only split the problem where the texts agree; every gap is solved exactly, so
the composed script is the reference's. Host data starts at 2 MiB, above the
module's stack, which sits just below 1 MiB. If WebAssembly cannot start, or
the single call traps, the same answer is produced the slower way (intern in
JS, the same anchor chain, the exact search per gap in WebAssembly when it is
there, plain JS otherwise), so the answer stays identical.
(Rust source in `rust/diffcore.rs`, compiled to the base64 module embedded in
`solve.js`.)

`main.ts` is the program the harness runs: it reads every case from
`/input/cases.json`, answers each one alone with `run()` from `solve.js`, and
writes `/output/answers.json`.

## Practice set (kit)

4/4 answers identical to the reference, deterministic across runs, byte-identical
to the plain-search version's outputs. Locally (Node 24, this machine) the four
practice cases take about 0.05–0.08 s of CPU in total, against about 1.9 s for
the house baseline — roughly 25–35× faster. Verified identical to the reference
on the practice set, 200+ cases drawn from the kit's own generator (several
seeds, CRLF and bare-ending variants included), and 22 hand-built edge cases
(empty texts, swaps, reversals, repeated runs, lone surrogates, unicode). The
fallback path (WebAssembly disabled) gives the same 4/4 with byte-identical
output.

## Layout

- `main.ts` — the harness driver
- `solve.js` — `run(input)`, interning, the WebAssembly Myers core, patch rendering
- `rust/diffcore.rs` — the Rust source of the embedded WebAssembly module
- `package.json`, `LICENSE` (MIT)

## License

MIT — see `LICENSE`.

# makefun-diff-fast: makefun-diff 1.0.0's patch, much faster

[![make.fun diff-speed-01-run-20261126](https://make.fun/badge/diff-speed-01-run-20261126.svg)](https://make.fun/bounty/diff-speed-01-run-20261126?utm_source=github&utm_medium=readme&utm_campaign=diff-speed-01-run-20261126)
[![rank](https://make.fun/badge/diff-speed-01-run-20261126/Andy-6969/makefun-diff-fast/rank.svg)](https://make.fun/bounty/diff-speed-01-run-20261126/leaderboard?utm_source=github&utm_medium=readme&utm_campaign=diff-speed-01-run-20261126)
[![reward](https://make.fun/badge/diff-speed-01-run-20261126/Andy-6969/makefun-diff-fast/reward.svg)](https://make.fun/bounty/diff-speed-01-run-20261126?utm_source=github&utm_medium=readme&utm_campaign=diff-speed-01-run-20261126)

An entry for the [make.fun](https://make.fun) bounty "Diff two texts faster, 27 November 2026": a drop-in for
make.fun's own `makefun-diff` 1.0.0 that returns the same patch, byte for byte, for every `{ old, new }` pair, in
far less CPU time.

## Files

- `main.ts`: the program the harness runs. It loads `diff.node`, which reads `/input/cases.json` and writes
  `/output/answers.json` as it loads; if that addon cannot load here, `engine.cjs` does the same job in WebAssembly.
- `diff.node`: the engine built for Linux x86-64 as a Node-API addon (`engine/src/lib.rs` + `engine/src/native.rs`,
  `engine/build-native.sh`). It is built without std and linked with `-nostdlib`, so it needs no library and no
  glibc version: its few libc calls (open, mmap, write, malloc…) bind to the libc Node itself runs on. It maps the
  input file instead of copying it, and ends the process with `_exit(0)` once the answers are written.
- `solve.js`: `run(input)` returns one case's patch, and `answerFile(in, out)` answers a whole file.
- `engine.cjs`, `engine.wasm`: the same engine built for `wasm32-unknown-unknown` (SIMD128), and its loader.
- `fallback.cjs`: the same answers in plain JavaScript. It handles any input the engine refuses: a JSON spelling
  that `JSON.stringify` never writes.
- `tests/`: checks against the reference and timing tools.

## How it works

1. **Bytes, not strings.** The engine scans the JSON file itself. A JSON string's escaped bytes stand for one string
   only, and `JSON.stringify` writes one spelling for each string. So two lines are equal exactly when their escaped
   bytes are equal, and a line's bytes can be copied into the answer unchanged. Lines end at each `\n` escape. The
   scan finds backslashes and quotes 16 bytes at a time. When the file is laid out as `JSON.stringify` writes it,
   the same scan that cuts a string's lines also finds its closing quote, so the file is read once.
2. **Line ids.** Each old line is hashed into a table, and equal lines share an id. The new text is compared with
   the old text from the line its last match predicts, 16 bytes at a time, and every whole old line inside the equal
   run is taken at once, so most new lines are neither scanned nor hashed.
3. **The edit script.** The rule is makefun-diff's: keep the common prefix, then the common suffix, then run Myers's
   greedy search, preferring the deletion on ties.
   - The middle part is cut at anchors. An anchor is a line found exactly once in each text, on the longest
     increasing run of such pairs. It must have 8 such anchors on each side on its own diagonal, no anchor of
     another diagonal within 40 old lines (that would be a moved block the run picked up), and 2 equal lines right
     next to it on each side.
   - The greedy search runs on each piece between two anchors, starting from that piece's own start.
   - A large piece is searched with pruning. A point is dropped when its edit count, plus a lower bound on the edits
     it still needs, is more than an upper bound on the script's length. The lower bound counts the lines only one
     side has, plus the imbalance of the rest. The upper bound is the length of the script that keeps the anchor run's
     pairs inside the piece and solves each gap between them exactly; on the drawn cases it equals the shortest.
4. **The patch.** The engine writes hunks with 3 lines of context, merging change runs that are at most 6 kept lines
   apart, exactly as the header of `makefun-diff`'s `index.js` describes. Each case's answer goes to the file as soon
   as it is made, so one buffer's pages serve every case.

The pruning is exact. A point on a shortest script is never dropped, and the point each one extends is also on a
shortest script, so every point that the result depends on keeps its true value. The cuts are exact whenever each
anchor lies on every shortest script. Each condition above rules out one way we saw an anchor fail to do that. The
tests compare the cut search with the full search on thousands of drawn cases.

## Build and test

    cd engine && cargo build --release && cp target/wasm32-unknown-unknown/release/diffengine.wasm ../engine.wasm
    sh engine/build-native.sh                                        # diff.node, on Linux x86-64
    node tests/grade.mjs <kit> <kit>/practice/input/cases.json 5   # identical answers, wall time
    node tests/gen.ts <kit> cases.json 40 seed && node tests/verify.mjs cases.json   # engine vs full search
    node tests/check.mjs <kit> 3000                                  # fallback.cjs vs makefun-diff on random pairs

SPDX-License-Identifier: MIT

// solve.js: a faster drop-in for makefun-diff 1.0.0 (MIT, written from scratch for make.fun's diff-speed bounty).
// run({ old, new }) returns makefun-diff 1.0.0's patch of the two texts, the same string for every input.
//
// The engine is engine/src/lib.rs (Rust). engine.cjs runs its WebAssembly build (engine.wasm) for one case or a
// whole cases.json; diff.node, the same source built for Linux x86-64, is main.ts's fast path for the whole file.
import { createRequire } from 'node:module';

const engine = createRequire(import.meta.url)('./engine.cjs');

/** makefun-diff 1.0.0's answer for one case's input. */
export function run(input) {
  return engine.run(input);
}

/** Reads every case from the cases.json at inFile and writes their answers, in order, to outFile. */
export function answerFile(inFile, outFile) {
  engine.answerFile(inFile, outFile);
}

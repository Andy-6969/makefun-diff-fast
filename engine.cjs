// engine.cjs: makefun-diff 1.0.0's patch from engine.wasm (MIT, written from scratch for make.fun's diff-speed bounty).
//
// engine.wasm is engine/src/lib.rs built for wasm32: it reads a cases.json's bytes and writes the answers.json's
// bytes, cutting lines on the JSON-escaped text and copying them into the patch as they are. answerFile(in, out)
// hands it a whole file; run(input) hands it one case. For an input the engine refuses (a JSON spelling
// JSON.stringify never writes), fallback.cjs answers in plain JS. main.ts comes here only when diff.node (the same
// engine built for Linux x86-64) cannot load or refuses the input.
'use strict';
const { closeSync, fstatSync, openSync, readFileSync, readSync, writeFileSync } = require('node:fs');
const { setFlagsFromString } = require('node:v8');

let E = null;

/** fallback.cjs's run, loaded only when the engine refuses an input. */
function fallbackRun(input) {
  return require('./fallback.cjs').run(input);
}

/** The engine's exports, compiled on first use (Liftoff only: tiering up would cost more CPU than it saves). */
function engine() {
  if (E === null) {
    setFlagsFromString('--liftoff-only');
    E = new WebAssembly.Instance(new WebAssembly.Module(readFileSync(`${__dirname}/engine.wasm`)), {}).exports;
  }
  return E;
}

/** The engine's answers.json bytes for the cases.json bytes `fill` writes into its memory, or null if refused. */
function solveBytes(size, fill) {
  const e = engine();
  const ptr = e.alloc(size + 16) >>> 0;
  fill(new Uint8Array(e.memory.buffer, ptr, size));
  new Uint8Array(e.memory.buffer, ptr + size, 16).fill(0);
  if (e.solve(ptr, size) !== 0) return null;
  return new Uint8Array(e.memory.buffer, e.out_ptr() >>> 0, e.out_len() >>> 0);
}

/** makefun-diff 1.0.0's answer for one case's input. */
function run(input) {
  const json = Buffer.from(JSON.stringify([{ id: '', input }]), 'utf8');
  const out = solveBytes(json.length, (view) => view.set(json));
  if (out === null) return fallbackRun(input);
  return JSON.parse(Buffer.from(out).toString('utf8'))[0];
}

/** Reads every case from the cases.json at inFile and writes their answers, in order, to outFile. */
function answerFile(inFile, outFile) {
  const fd = openSync(inFile, 'r');
  const size = fstatSync(fd).size;
  const out = solveBytes(size, (view) => {
    let got = 0;
    while (got < size) {
      const r = readSync(fd, view, got, size - got, got);
      if (r <= 0) throw new Error(`${inFile}: short read`);
      got += r;
    }
  });
  closeSync(fd);
  if (out !== null) {
    writeFileSync(outFile, out);
    return;
  }
  const cases = JSON.parse(readFileSync(inFile, 'utf8'));
  writeFileSync(outFile, JSON.stringify(cases.map((c) => fallbackRun(c.input))));
}

/** main.ts's slow path: /input/cases.json to /output/answers.json (MAKEFUN_INPUT_DIR / MAKEFUN_OUTPUT_DIR outside). */
function main() {
  const env = process.env;
  answerFile(`${env.MAKEFUN_INPUT_DIR ?? '/input'}/cases.json`, `${env.MAKEFUN_OUTPUT_DIR ?? '/output'}/answers.json`);
}

module.exports = { run, answerFile, main };

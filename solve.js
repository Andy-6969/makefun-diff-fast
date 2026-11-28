// solve.js: a faster drop-in for makefun-diff 1.0.0 (MIT, written from scratch for make.fun's diff-speed bounty).
// run({ old, new }) returns makefun-diff 1.0.0's patch of the two texts, the same string for every input.
//
// The work is done by engine.wasm (engine/src/lib.rs, Rust built for wasm32): it reads a cases.json's bytes and
// writes the answers.json's bytes, cutting lines on the JSON-escaped text and copying them into the patch as they
// are. answerFile(in, out) hands it a whole file (what main.ts does); run(input) hands it one case. For an input the
// engine refuses (a JSON spelling JSON.stringify never writes), fallback.cjs answers in plain JS.
import { closeSync, fstatSync, openSync, readFileSync, readSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { setFlagsFromString } from 'node:v8';

let E = null;

/** fallback.cjs's run, loaded only when the engine refuses an input. */
function fallbackRun(input) {
  return createRequire(import.meta.url)('./fallback.cjs').run(input);
}

/** The engine's exports, compiled on first use (Liftoff only: tiering up would cost more CPU than it saves). */
function engine() {
  if (E === null) {
    setFlagsFromString('--liftoff-only');
    const bytes = readFileSync(new URL('./engine.wasm', import.meta.url));
    E = new WebAssembly.Instance(new WebAssembly.Module(bytes), {}).exports;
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
export function run(input) {
  const json = Buffer.from(JSON.stringify([{ id: '', input }]), 'utf8');
  const out = solveBytes(json.length, (view) => view.set(json));
  if (out === null) return fallbackRun(input);
  return JSON.parse(Buffer.from(out).toString('utf8'))[0];
}

/** Reads every case from the cases.json at inFile and writes their answers, in order, to outFile. */
export function answerFile(inFile, outFile) {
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

// Compares the engine (solve.js answerFile, as main.ts runs it) with fallback.cjs, the plain search with no cuts,
// on every case of a cases.json. usage: node tests/verify.mjs <cases.json>
import { readFileSync, mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { answerFile } from '../solve.js';
import fb from '../fallback.cjs';
const plain = fb.run;

const file = process.argv[2];
const out = join(mkdtempSync(join(tmpdir(), 'mfv-')), 'answers.json');
answerFile(file, out);
const got = JSON.parse(readFileSync(out, 'utf8'));
const cases = JSON.parse(readFileSync(file, 'utf8'));
let bad = 0;
for (let i = 0; i < cases.length; i++) {
  if (got[i] !== plain(cases[i].input)) {
    bad++;
    console.log('MISMATCH', cases[i].id);
  }
}
console.log(`${cases.length - bad}/${cases.length} identical to the plain search`);
process.exit(bad ? 1 : 0);

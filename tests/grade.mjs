// Runs main.ts on a cases.json and compares answers.json with an expected.json (the kit's practice reference or
// one this script makes with makefun-diff 1.0.0). usage: node tests/grade.mjs <kit dir> [cases.json] [runs]
import { execFileSync } from 'node:child_process';
import { mkdtempSync, readFileSync, writeFileSync, copyFileSync, mkdirSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { pathToFileURL, fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const kit = process.argv[2];
const casesFile = process.argv[3] ?? join(kit, 'practice/input/cases.json');
const runs = Number(process.argv[4] ?? 5);
const dir = mkdtempSync(join(tmpdir(), 'mfd-'));
mkdirSync(join(dir, 'in'));
mkdirSync(join(dir, 'out'));
copyFileSync(casesFile, join(dir, 'in/cases.json'));
const cases = JSON.parse(readFileSync(casesFile, 'utf8'));
let expected;
if (casesFile === join(kit, 'practice/input/cases.json')) {
  expected = JSON.parse(readFileSync(join(kit, 'practice/reference/expected.json'), 'utf8')).cases.map((c) => c.output);
} else {
  const ref = await import(pathToFileURL(join(kit, 'baselines/makefun-diff/vendor/makefun-diff/index.js')).href);
  expected = cases.map((c) => ref.diffPatch(c.input));
}
const env = { ...process.env, MAKEFUN_INPUT_DIR: join(dir, 'in'), MAKEFUN_OUTPUT_DIR: join(dir, 'out') };
const times = [];
let first;
for (let r = 0; r < runs; r++) {
  const t = process.hrtime.bigint();
  execFileSync(process.execPath, [join(root, 'main.ts')], { env, stdio: 'inherit' });
  times.push(Number(process.hrtime.bigint() - t) / 1e6);
  const bytes = readFileSync(join(dir, 'out/answers.json'), 'utf8');
  if (first === undefined) first = bytes;
  else if (bytes !== first) { console.log('NONDETERMINISTIC output'); process.exit(1); }
}
const got = JSON.parse(first);
let bad = 0;
for (let i = 0; i < cases.length; i++) if (got[i] !== expected[i]) { bad++; if (bad < 4) console.log('mismatch', cases[i].id); }
times.sort((a, b) => a - b);
console.log(`${cases.length - bad}/${cases.length} identical; wall ms: min ${times[0].toFixed(1)} median ${times[times.length >> 1].toFixed(1)}`);
process.exit(bad ? 1 : 0);

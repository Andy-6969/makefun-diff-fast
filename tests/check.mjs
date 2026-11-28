// Checks fallback.cjs against the practice set's expected answers and against makefun-diff 1.0.0 on random pairs.
// usage: node tests/check.mjs <kit dir> [random cases]
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';
import fb from '../fallback.cjs';
const { run } = fb;

const kit = process.argv[2];
const nRandom = Number(process.argv[3] ?? 2000);
const ref = await import(pathToFileURL(join(kit, 'baselines/makefun-diff/vendor/makefun-diff/index.js')).href);

const cases = JSON.parse(readFileSync(join(kit, 'practice/input/cases.json'), 'utf8'));
const expected = JSON.parse(readFileSync(join(kit, 'practice/reference/expected.json'), 'utf8')).cases;
let bad = 0;
for (let i = 0; i < cases.length; i++) {
  const t = performance.now();
  const got = run(cases[i].input);
  const ms = performance.now() - t;
  const ok = got === expected[i].output;
  if (!ok) bad++;
  console.log(cases[i].id, ok ? 'ok' : 'MISMATCH', ms.toFixed(1), 'ms');
}

// Random small pairs from a tiny alphabet: many ties, so the tie-break is tested hard.
let s = 12345;
const rnd = (k) => { s ^= s << 13; s ^= s >>> 17; s ^= s << 5; return (s >>> 0) % k; };
const ALPH = ['a\n', 'b\n', '\n', '}\n', 'a\r\n', 'c', 'a', 'x\n'];
const text = (len, alph) => { let t = ''; for (let i = 0; i < len; i++) t += ALPH[rnd(alph)]; return t; };
for (let r = 0; r < nRandom; r++) {
  const alph = 2 + rnd(7);
  const o = text(rnd(40), alph);
  let nw;
  if (rnd(3) === 0) nw = text(rnd(40), alph);
  else {
    const L = o.split(/(?<=\n)/);
    for (let e = rnd(8); e > 0; e--) {
      const p = rnd(L.length + 1);
      if (rnd(2)) L.splice(p, 1); else L.splice(p, 0, ALPH[rnd(alph)]);
    }
    nw = L.join('');
  }
  const input = { old: o, new: nw };
  const want = ref.diffPatch(input);
  const got = run(input);
  if (want !== got) {
    bad++;
    if (bad < 5) console.log('random mismatch', JSON.stringify(input), '\nwant', JSON.stringify(want), '\ngot ', JSON.stringify(got));
  }
}
console.log(bad === 0 ? 'ALL OK' : `${bad} FAILED`);
process.exit(bad === 0 ? 0 : 1);

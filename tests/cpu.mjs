// CPU time of main.ts in fresh processes, as the harness counts it (all threads), less node's own start-up:
// each run imports main.ts from a tiny wrapper that reads process.cpuUsage() before and after.
// usage: node tests/cpu.mjs <cases dir> [runs] [-- node flags...]
import { spawnSync } from 'node:child_process';
import { mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const dd = process.argv.indexOf('--');
const args = dd < 0 ? process.argv.slice(2) : process.argv.slice(2, dd);
const flags = dd < 0 ? [] : process.argv.slice(dd + 1);
const [inDir, runsArg = '15'] = args;
const out = mkdtempSync(join(tmpdir(), 'mfc-'));
const main = pathToFileURL(join(root, 'main.ts')).href;
const wrapper = `const t=process.cpuUsage();const w=performance.now();await import(${JSON.stringify(main)});const u=process.cpuUsage(t);console.log(JSON.stringify({cpu:(u.user+u.system)/1000,wall:performance.now()-w}));`;
const cpu = [];
const wall = [];
for (let r = 0; r < Number(runsArg); r++) {
  const res = spawnSync(process.execPath, [...flags, '--input-type=module', '-e', wrapper], {
    env: { ...process.env, MAKEFUN_INPUT_DIR: inDir, MAKEFUN_OUTPUT_DIR: out },
    encoding: 'utf8',
  });
  if (res.status !== 0) {
    console.log(res.stderr);
    process.exit(1);
  }
  const j = JSON.parse(res.stdout.trim().split('\n').pop());
  cpu.push(j.cpu);
  wall.push(j.wall);
}
const med = (xs) => [...xs].sort((a, b) => a - b)[xs.length >> 1];
console.log(`flags [${flags.join(' ')}]: cpu ms median ${med(cpu).toFixed(1)} min ${Math.min(...cpu).toFixed(1)}; wall median ${med(wall).toFixed(1)}`);

// Draws cases with the kit's own generator from random seeds, for testing beyond the practice set.
// usage: node tests/gen.ts <kit dir> <out cases.json> <count> [seed text]
import { writeFileSync } from 'node:fs';
import { createHash } from 'node:crypto';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';

const [kit, outFile, countArg, seedText = 'pandya-test'] = process.argv.slice(2);
const gen = join(kit, 'program/generator');
const { streamFor } = await import(pathToFileURL(join(gen, 'rng.ts')).href);
const { generate } = await import(pathToFileURL(join(gen, 'subject/diff-pairs.mjs')).href);
const count = Number(countArg);
const cases = [];
for (let i = 0; i < count; i++) {
  const seed = createHash('sha256').update(`${seedText}/${i}`).digest('hex');
  // the case index decides CRLF and final newlines, so walk them all
  cases.push({ id: `t-${i}`, input: generate(streamFor(seed, 'case', i % 20), i % 20) });
}
writeFileSync(outFile, JSON.stringify(cases));
console.log(`wrote ${count} cases to ${outFile}`);

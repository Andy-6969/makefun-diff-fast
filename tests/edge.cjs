// Writes an edge-case cases.json: empty texts, missing final newlines, escapes, lone surrogates, tiny random texts.
const out = process.argv[2];
const cs = [
  { old: 'a\nb\nc\n', new: 'a\nx\nc' },
  { old: '', new: '' },
  { old: '', new: 'x' },
  { old: 'x\n', new: '' },
  { old: 'q\r\n"\\\u0001 \ud800', new: 'q\r\n"\\\u0001' },
  { old: 'same\n', new: 'same\n' },
  { old: '\n\n\n', new: '\n\n' },
];
const parts = ['a', 'b', 'c', '"q"', '\\', '\t', 'é', '\u0000', '😀'];
const r = () => {
  let s = '';
  const n = (Math.random() * 40) | 0;
  for (let i = 0; i < n; i++) s += parts[(Math.random() * parts.length) | 0] + (Math.random() < 0.8 ? '\n' : '');
  return s;
};
for (let i = 0; i < 400; i++) cs.push({ old: r(), new: r() });
require('fs').writeFileSync(out, JSON.stringify(cs.map((c, i) => ({ id: 'e' + i, input: c }))));

// fallback.cjs: makefun-diff 1.0.0 in plain JS (MIT, written from scratch for this bounty), for inputs the engine refuses.
// run({ old, new }) returns makefun-diff 1.0.0's patch, the same string for every input.
//
// How it stays identical. makefun-diff runs Myers's greedy search over the lines left after the common prefix and
// suffix, with its tie-break (the deletion when both candidates reach one point). This file runs the same search on
// integer line ids in typed arrays, and skips only work that cannot change the answer: a diagonal's furthest point is
// dropped at edit count d when d plus a lower bound on the edits still needed from it exceeds an upper bound on the
// script's length. The lower bound counts the lines that occur in only one text (each costs one edit) and the
// imbalance of the rest; it never grows along a diagonal and drops by at most one per edit, so a dropped point can
// never feed a point that is kept, and every kept point is exactly the point the full search holds.

const CONTEXT = 3;

/** Line ids of text s, interned in map (line string -> id). Returns Int32Array of ids. */
function tokenizeIds(s, map, counter) {
  const out = [];
  let start = 0;
  const len = s.length;
  while (start < len) {
    let nl = s.indexOf('\n', start);
    const end = nl < 0 ? len : nl + 1;
    const line = s.slice(start, end);
    let id = map.get(line);
    if (id === undefined) {
      id = counter.n++;
      map.set(line, id);
    }
    out.push(id);
    start = end;
  }
  return out;
}

/**
 * The kept pairs of the edit script between ids a[lo..hiA) and b[lo2..hiB): fills keepOld/keepNew flags.
 * Returns true when found within bound (always true with bound = Infinity).
 */
function myers(A, aOff, n, B, bOff, m, keepA, keepB, bound, uoS, unS) {
  // Trace: per d, the kept diagonal range [lo, hi] (step 2) and the x of each, -1 for none.
  let cap = 1 << 16;
  let trace = new Int32Array(cap);
  const base = [];
  const loArr = [];
  const hiArr = [];
  // d = 0
  let x = 0;
  while (x < n && x < m && A[aOff + x] === B[bOff + x]) x++;
  if (x >= n && x >= m) {
    for (let i = 0; i < x; i++) { keepA[aOff + i] = 1; keepB[bOff + i] = 1; }
    return true;
  }
  trace[0] = x;
  base.push(0); loArr.push(0); hiArr.push(0);
  let top = 1;
  let prevLo = 0, prevHi = 0, prevBase = 0;
  let found = -1, foundK = 0;
  const delta = n - m;
  for (let d = 1; ; d++) {
    if (d > bound) return false;
    const lo = prevLo - 1, hi = prevHi + 1;
    const width = ((hi - lo) >> 1) + 1;
    if (top + width > cap) {
      while (top + width > cap) cap *= 2;
      const t = new Int32Array(cap);
      t.set(trace.subarray(0, top));
      trace = t;
    }
    const myBase = top;
    let newLo = 1 << 30, newHi = -(1 << 30);
    for (let k = lo, i = 0; k <= hi; k += 2, i++) {
      // prev(k-1) is index (k-1-prevLo)/2 when in [prevLo, prevHi]
      let xr = -1, xa = -1;
      if (k - 1 >= prevLo) xr = trace[prevBase + ((k - 1 - prevLo) >> 1)];
      if (k + 1 <= prevHi) xa = trace[prevBase + ((k + 1 - prevLo) >> 1)];
      const canR = xr >= 0 && xr < n;
      const canA = xa >= 0 && xa - k <= m;
      let nx;
      if (canR) {
        if (canA && xa > xr + 1) nx = xa; else nx = xr + 1;
      } else if (canA) nx = xa;
      else { trace[myBase + i] = -1; continue; }
      let ny = nx - k;
      while (nx < n && ny < m && A[aOff + nx] === B[bOff + ny]) { nx++; ny++; }
      if (nx >= n && ny >= m) { trace[myBase + i] = nx; found = d; foundK = k; break; }
      if (bound !== Infinity) {
        const uo = uoS[aOff + nx], un = unS[bOff + ny];
        let diff = (n - nx - uo) - (m - ny - un);
        if (diff < 0) diff = -diff;
        if (d + uo + un + diff > bound) { trace[myBase + i] = -1; continue; }
      }
      trace[myBase + i] = nx;
      if (k < newLo) newLo = k;
      newHi = k;
    }
    base.push(myBase); loArr.push(lo); hiArr.push(hi);
    top = myBase + width;
    if (found >= 0) break;
    if (newLo > newHi) return false;
    // keep the stored range [lo, hi] (indices relative to lo); narrow reading via prevLo/prevHi offsets
    // store narrowed range: shift so that prevLo = newLo
    const shift = (newLo - lo) >> 1;
    prevBase = myBase + shift;
    prevLo = newLo; prevHi = newHi;
    base[d] = prevBase; loArr[d] = newLo; hiArr[d] = newHi;
    top = myBase + ((newHi - lo) >> 1) + 1;
  }
  // Backtrack.
  let k = foundK;
  let d = found;
  x = trace[base[d] + ((k - loArr[d]) >> 1)];
  const get = (dd, kk) => (kk < loArr[dd] || kk > hiArr[dd]) ? -1 : trace[base[dd] + ((kk - loArr[dd]) >> 1)];
  while (d > 0) {
    const xr = get(d - 1, k - 1), xa = get(d - 1, k + 1);
    const canR = xr >= 0 && xr < n;
    const canA = xa >= 0 && xa - k <= m;
    let del;
    if (canR) del = !(canA && xa > xr + 1); else del = false;
    let sx;
    if (del) { sx = xr + 1; } else { sx = xa; }
    for (let i = sx; i < x; i++) { keepA[aOff + i] = 1; keepB[bOff + i - k] = 1; }
    if (del) { x = xr; k = k - 1; } else { x = xa; k = k + 1; }
    d--;
  }
  for (let i = 0; i < x; i++) { keepA[aOff + i] = 1; keepB[bOff + i] = 1; }
  return true;
}

function written(op, line) {
  return line.endsWith('\n') ? op + line : op + line + '\n%\n';
}

function run(input) {
  const map = new Map();
  const counter = { n: 0 };
  const oldS = input.old, newS = input.new;
  const aL = [], bL = [];
  const A = tokenizeLines(oldS, map, counter, aL);
  const B = tokenizeLines(newS, map, counter, bL);
  return patch(A, B, aL, bL, counter.n);
}

function tokenizeLines(s, map, counter, lines) {
  const ids = [];
  let start = 0;
  const len = s.length;
  while (start < len) {
    const nl = s.indexOf('\n', start);
    const end = nl < 0 ? len : nl + 1;
    const line = s.slice(start, end);
    let id = map.get(line);
    if (id === undefined) { id = counter.n++; map.set(line, id); }
    ids.push(id);
    lines.push(line);
    start = end;
  }
  return Int32Array.from(ids);
}

/** Keep flags for old and new: the full script (prefix, suffix, pruned Myers). */
function script(A, B, nIds) {
  const n = A.length, m = B.length;
  const keepA = new Uint8Array(n), keepB = new Uint8Array(m);
  let p = 0;
  while (p < n && p < m && A[p] === B[p]) { keepA[p] = 1; keepB[p] = 1; p++; }
  let s = 0;
  while (s < n - p && s < m - p && A[n - 1 - s] === B[m - 1 - s]) { keepA[n - 1 - s] = 1; keepB[m - 1 - s] = 1; s++; }
  const nn = n - p - s, mm = m - p - s;
  if (nn > 0 || mm > 0) {
    // Lines of each middle that never occur in the other middle.
    const inA = new Uint8Array(nIds), inB = new Uint8Array(nIds);
    for (let i = p; i < p + nn; i++) inA[A[i]] = 1;
    for (let i = p; i < p + mm; i++) inB[B[i]] = 1;
    const uoS = new Int32Array(n + 1), unS = new Int32Array(m + 1);
    for (let i = p + nn - 1; i >= p; i--) uoS[i] = uoS[i + 1] + (inB[A[i]] ? 0 : 1);
    for (let i = p + mm - 1; i >= p; i--) unS[i] = unS[i + 1] + (inA[B[i]] ? 0 : 1);
    // uoS/unS are suffix counts within the middle: shift so index p+nn holds 0.
    for (let i = p + nn; i <= n; i++) uoS[i] = 0;
    for (let i = p + mm; i <= m; i++) unS[i] = 0;
    const lower = uoS[p] + unS[p] + Math.abs((nn - uoS[p]) - (mm - unS[p]));
    let bound = lower + 64;
    for (;;) {
      if (myers(A, p, nn, B, p, mm, keepA, keepB, bound, uoS, unS)) break;
      bound = bound + Math.max(64, bound >> 3);
    }
  }
  return { keepA, keepB };
}

function patch(A, B, aL, bL, nIds) {
  const n = A.length, m = B.length;
  const { keepA, keepB } = script(A, B, nIds);
  // change runs: walk both
  const changes = []; // flat: o, p, dels, ins
  let i = 0, j = 0, deleted = 0, inserted = 0;
  while (i < n || j < m) {
    if (i < n && j < m && keepA[i] && keepB[j]) { i++; j++; continue; }
    const o = i, q = j;
    while (i < n && !keepA[i]) i++;
    while (j < m && !keepB[j]) j++;
    changes.push(o, q, i - o, j - q);
    deleted += i - o; inserted += j - q;
  }
  const out = [];
  let hunks = 0;
  const parts = [];
  let c = 0;
  const nc = changes.length;
  while (c < nc) {
    let e = c;
    while (e + 4 < nc && changes[e + 4] - (changes[e] + changes[e + 2]) <= 2 * CONTEXT) e += 4;
    hunks++;
    const fo = changes[c], fp = changes[c + 1];
    const oldStart = Math.max(0, fo - CONTEXT);
    const newStart = fp - (fo - oldStart);
    const lo = changes[e], lp = changes[e + 1], ld = changes[e + 2], li = changes[e + 3];
    const after = Math.min(CONTEXT, n - (lo + ld));
    const oldEnd = lo + ld + after, newEnd = lp + li + after;
    parts.push(`@ ${oldStart + 1} ${oldEnd - oldStart} ${newStart + 1} ${newEnd - newStart}\n`);
    let at = oldStart;
    for (let h = c; h <= e; h += 4) {
      const co = changes[h], cp = changes[h + 1], cd = changes[h + 2], ci = changes[h + 3];
      for (; at < co; at++) parts.push(written('=', aL[at]));
      for (let t = 0; t < cd; t++) parts.push(written('-', aL[co + t]));
      for (let t = 0; t < ci; t++) parts.push(written('+', bL[cp + t]));
      at = co + cd;
    }
    for (; at < oldEnd; at++) parts.push(written('=', aL[at]));
    c = e + 4;
  }
  out.push(`makefun-diff/1 old=${n} new=${m} hunks=${hunks} deleted=${deleted} inserted=${inserted}\n`);
  return out.join('') + parts.join('');
}

module.exports = { run, script, patch, myers };

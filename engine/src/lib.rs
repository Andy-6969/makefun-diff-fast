// diffengine: makefun-diff 1.0.0's patch for every case of a cases.json, computed on the JSON-escaped bytes.
// MIT. Written from scratch for make.fun's diff-speed bounty.
//
// The host hands over the bytes of /input/cases.json (a JSON array of {"id", "input": {"old", "new"}}) and takes
// back the bytes of /output/answers.json (a JSON array of patch strings). A JSON string's escaped bytes stand for one
// string only, and JSON.stringify writes one spelling for each string, so two lines are equal exactly when their
// escaped bytes are, and a line's escaped bytes can be copied into the answer as they are.
//
// The edit script is makefun-diff's: common prefix, common suffix, then Myers's greedy search with the deletion
// preferred on ties. The search drops a point when its edit count plus a lower bound on the edits still needed
// exceeds an upper bound on the script's length (found first by a narrow beam). The lower bound (lines found in only
// one text, plus the imbalance of the rest) falls by at most one per edit and never falls along equal lines, so
// every point that can lie on a shortest script keeps its exact value and the script is the full search's.

#![allow(clippy::missing_safety_doc)]
// The native addon is built without std, so it links no libc of its own: the few libc functions it calls are
// found in the Node process that loads it, whatever glibc (or musl) that is.
#![cfg_attr(not(target_arch = "wasm32"), no_std)]

extern crate alloc;
use alloc::vec;
use alloc::vec::Vec;

#[cfg(target_arch = "wasm32")]
use core::arch::wasm32::*;
#[cfg(target_arch = "x86_64")]
use core::arch::x86_64::*;
use alloc::alloc::{alloc as sys_alloc, Layout};

#[cfg(not(target_arch = "wasm32"))]
mod native;

// Profiling (built only with --features prof): the host's clock and per-phase totals, read by tests/bench.
#[cfg(all(feature = "prof", target_arch = "wasm32"))]
#[link(wasm_import_module = "env")]
extern "C" {
    fn now() -> f64;
}
#[cfg(all(feature = "prof", not(target_arch = "wasm32")))]
unsafe fn now() -> f64 {
    native::now_ms()
}
#[cfg(feature = "prof")]
pub static mut PROF: [f64; 16] = [0.0; 16];
#[cfg(feature = "prof")]
#[no_mangle]
pub unsafe extern "C" fn prof(i: usize) -> f64 {
    PROF[i]
}
#[cfg(feature = "prof")]
macro_rules! tick {
    ($t:ident) => {
        let $t = unsafe { now() };
    };
}
#[cfg(not(feature = "prof"))]
macro_rules! tick {
    ($t:ident) => {};
}
#[cfg(feature = "prof")]
macro_rules! add {
    ($i:expr, $from:ident) => {
        unsafe {
            PROF[$i] += now() - $from;
        }
    };
}
#[cfg(not(feature = "prof"))]
macro_rules! add {
    ($i:expr, $from:ident) => {};
}
#[cfg(feature = "prof")]
macro_rules! count {
    ($i:expr, $v:expr) => {
        unsafe {
            PROF[$i] += $v as f64;
        }
    };
}
#[cfg(not(feature = "prof"))]
macro_rules! count {
    ($i:expr, $v:expr) => {};
}

static mut OUT_PTR: *const u8 = core::ptr::null();
static mut OUT_LEN: usize = 0;
/// Set by the native host: writes answer bytes out as each case is done, so the buffer is reused case to case.
pub static mut FLUSH: Option<unsafe fn(&[u8]) -> bool> = None;
/// Set when bytes went out through FLUSH and the answers then had to be made again from the start.
pub static mut FLUSH_RESET: bool = false;

#[no_mangle]
pub unsafe extern "C" fn alloc(n: usize) -> *mut u8 {
    sys_alloc(Layout::from_size_align_unchecked(n.max(1), 16))
}

#[no_mangle]
pub unsafe extern "C" fn out_ptr() -> *const u8 {
    OUT_PTR
}

#[no_mangle]
pub unsafe extern "C" fn out_len() -> usize {
    OUT_LEN
}

/// Solves every case in the JSON at (ptr, len). Returns 0 on success, else a nonzero code (the host then falls back).
#[no_mangle]
pub unsafe extern "C" fn solve(ptr: *const u8, len: usize) -> u32 {
    let buf = core::slice::from_raw_parts(ptr, len);
    let mut st = State::new();
    let mut out: Vec<u8> = Vec::with_capacity(len / 4 + 4096);
    let mut flushed = false;
    if solve_fast(buf, &mut st, &mut out, &mut flushed) {
        OUT_LEN = out.len();
        OUT_PTR = out.as_ptr();
        core::mem::forget(out);
        return 0;
    }
    FLUSH_RESET = flushed;
    out.clear();
    let mut cases: Vec<((usize, usize), (usize, usize))> = Vec::new();
    tick!(tp);
    if !parse_cases(buf, &mut cases) {
        return 1;
    }
    add!(4, tp);
    out.push(b'[');
    for (ci, &(o, nw)) in cases.iter().enumerate() {
        if ci > 0 {
            out.push(b',');
        }
        out.push(b'"');
        if !st.diff(buf, o, nw, &mut out) {
            return 2;
        }
        out.push(b'"');
    }
    out.push(b']');
    OUT_LEN = out.len();
    OUT_PTR = out.as_ptr();
    core::mem::forget(out);
    0
}

/// Answers a cases.json laid out exactly as JSON.stringify writes the harness's cases ([{"id":"…","input":{"old":"…",
/// "new":"…"}},…]), reading each case's strings in the same pass that cuts their lines. False, with out partly
/// written, on any other layout: the caller then starts over with the general parser.
unsafe fn solve_fast(buf: &[u8], st: &mut State, out: &mut Vec<u8>, flushed: &mut bool) -> bool {
    const HEAD: &[u8] = b"{\"id\":\"";
    const INPUT: &[u8] = b"\",\"input\":{\"old\":\"";
    const TAIL: &[u8] = b"\"}}";
    let len = buf.len();
    if len < 2 || buf[0] != b'[' || buf[len - 1] != b']' || buf[1] == b']' {
        return false;
    }
    out.push(b'[');
    let mut i = 1;
    loop {
        if !buf[i..].starts_with(HEAD) {
            return false;
        }
        i += HEAD.len();
        let q = find2(buf.as_ptr(), i, len, b'"', BACKSLASH);
        if q >= len || buf[q] != b'"' {
            return false;
        }
        i = q;
        if !buf[i..].starts_with(INPUT) {
            return false;
        }
        i += INPUT.len();
        out.push(b'"');
        let e = st.diff_open(buf, i, out);
        if e == usize::MAX {
            return false;
        }
        out.push(b'"');
        i = e;
        if !buf[i..].starts_with(TAIL) {
            return false;
        }
        i += TAIL.len();
        if i == len - 1 {
            out.push(b']');
            #[cfg(feature = "prof")]
            st.sizes(out.capacity());
            return true;
        }
        if buf[i] != b',' {
            return false;
        }
        out.push(b',');
        if let Some(f) = FLUSH {
            if !f(out) {
                return false;
            }
            *flushed = true;
            out.clear();
        }
        i += 1;
    }
}

// ---------------------------------------------------------------- JSON: find each case's old and new strings

struct P<'a> {
    b: &'a [u8],
    i: usize,
}

impl<'a> P<'a> {
    #[inline]
    fn ws(&mut self) {
        while self.i < self.b.len() && matches!(self.b[self.i], b' ' | b'\n' | b'\r' | b'\t') {
            self.i += 1;
        }
    }
    #[inline]
    fn eat(&mut self, c: u8) -> bool {
        self.ws();
        if self.i < self.b.len() && self.b[self.i] == c {
            self.i += 1;
            true
        } else {
            false
        }
    }
    /// A string's escaped contents (start, end), the cursor after its closing quote.
    fn string(&mut self) -> Option<(usize, usize)> {
        self.ws();
        if self.i >= self.b.len() || self.b[self.i] != b'"' {
            return None;
        }
        let s = self.i + 1;
        let mut i = s;
        let b = self.b;
        loop {
            i = unsafe { find2(b.as_ptr(), i, b.len(), b'"', BACKSLASH) };
            if i >= b.len() {
                return None;
            }
            if b[i] == b'"' {
                break;
            }
            i += 2;
        }
        self.i = i + 1;
        Some((s, i))
    }
    fn skip_value(&mut self) -> bool {
        self.ws();
        if self.i >= self.b.len() {
            return false;
        }
        match self.b[self.i] {
            b'"' => self.string().is_some(),
            b'{' => {
                self.i += 1;
                if self.eat(b'}') {
                    return true;
                }
                loop {
                    if self.string().is_none() || !self.eat(b':') || !self.skip_value() {
                        return false;
                    }
                    if self.eat(b',') {
                        continue;
                    }
                    return self.eat(b'}');
                }
            }
            b'[' => {
                self.i += 1;
                if self.eat(b']') {
                    return true;
                }
                loop {
                    if !self.skip_value() {
                        return false;
                    }
                    if self.eat(b',') {
                        continue;
                    }
                    return self.eat(b']');
                }
            }
            _ => {
                while self.i < self.b.len() && !matches!(self.b[self.i], b',' | b'}' | b']' | b' ' | b'\n' | b'\r' | b'\t') {
                    self.i += 1;
                }
                true
            }
        }
    }
    fn key_is(&self, k: (usize, usize), name: &[u8]) -> bool {
        &self.b[k.0..k.1] == name
    }
}

fn parse_cases(b: &[u8], out: &mut Vec<((usize, usize), (usize, usize))>) -> bool {
    let mut p = P { b, i: 0 };
    if !p.eat(b'[') {
        return false;
    }
    if p.eat(b']') {
        return true;
    }
    loop {
        if !p.eat(b'{') {
            return false;
        }
        let mut pair: Option<((usize, usize), (usize, usize))> = None;
        if !p.eat(b'}') {
            loop {
                let k = match p.string() {
                    Some(k) => k,
                    None => return false,
                };
                if !p.eat(b':') {
                    return false;
                }
                if p.key_is(k, b"input") {
                    // {"old": "...", "new": "..."} in any order, nothing else allowed
                    if !p.eat(b'{') {
                        return false;
                    }
                    let mut o = None;
                    let mut n = None;
                    loop {
                        let k2 = match p.string() {
                            Some(k) => k,
                            None => return false,
                        };
                        if !p.eat(b':') {
                            return false;
                        }
                        let v = match p.string() {
                            Some(v) => v,
                            None => return false,
                        };
                        if p.key_is(k2, b"old") {
                            o = Some(v);
                        } else if p.key_is(k2, b"new") {
                            n = Some(v);
                        }
                        if p.eat(b',') {
                            continue;
                        }
                        if !p.eat(b'}') {
                            return false;
                        }
                        break;
                    }
                    match (o, n) {
                        (Some(o), Some(n)) => pair = Some((o, n)),
                        _ => return false,
                    }
                } else if !p.skip_value() {
                    return false;
                }
                if p.eat(b',') {
                    continue;
                }
                if !p.eat(b'}') {
                    return false;
                }
                break;
            }
        }
        match pair {
            Some(x) => out.push(x),
            None => return false,
        }
        if p.eat(b',') {
            continue;
        }
        return p.eat(b']');
    }
}

// ---------------------------------------------------------------- lines and their ids

/// Hash table slots to start with (doubled when half full): 512 KiB, enough for the drawn cases' distinct lines.
const TB: usize = 1 << 16;
/// Chain anchors a cut needs on each side of it, all on its own diagonal.
const CUT_STABLE: usize = 8;
/// Old lines on each side of a cut with no chain anchor of another diagonal.
const CUT_SPAN: usize = 40;
/// Equal lines a cut needs right next to it on each side.
const CUT_CONTEXT: usize = 2;
/// Pieces this small (old plus new lines) are searched without pruning.
const SMALL_PIECE: usize = 600;
/// A dead diagonal's x: below every real x even after one more line.
const DEAD: i32 = -(1 << 30);

struct State {
    // hash table: per slot (hash32 << 32) | (id + 1), 0 when empty; each id's escaped bytes are buf[id_s..id_e)
    tab: Vec<u64>,
    id_s: Vec<u32>,
    id_e: Vec<u32>,
    a: Vec<u32>,
    b: Vec<u32>,
    a_s: Vec<u32>,
    b_s: Vec<u32>,
    a_nl: Vec<u8>,
    b_nl: Vec<u8>,
    keep_a: Vec<u8>,
    keep_b: Vec<u8>,
    in_a: Vec<u8>,
    in_b: Vec<u8>,
    // unique_chain's scratch per id (count, position in b): zero between uses
    ucnt: Vec<u8>,
    upos: Vec<u32>,
    uo: Vec<i32>,
    un: Vec<i32>,
    trace: Vec<i32>,
    rows: Vec<(u32, i32, u32)>,
    sa: Vec<u32>,
    sb: Vec<u32>,
    // per id: its line in the old text when it has exactly one there, else u32::MAX; the predicted old line
    id_pos: Vec<u32>,
    pred: usize,
    // the whole texts' unique-line chain (every pair, not only the cuts): large pieces take their upper bound from it
    gchain: Vec<(u32, u32)>,
    gv: Vec<i32>,
    // global_chain's scratch
    ganc: Vec<(u32, u32)>,
    gtails: Vec<u32>,
    gtail_j: Vec<u32>,
    gprev: Vec<u32>,
}

#[inline(always)]
unsafe fn rd64(p: *const u8) -> u64 {
    core::ptr::read_unaligned(p as *const u64)
}

/// A 32-bit hash of buf[s..e] (reads up to 7 bytes past e, which the host pads).
#[inline(always)]
unsafe fn hash_at(buf: *const u8, s: usize, e: usize) -> u32 {
    // the length and three words (first, middle, last 8 bytes): equal lines hash alike, and the table compares
    // the bytes of every line whose hash matches, so a collision costs a probe, never a wrong id
    let n = e - s;
    let p = buf.add(s);
    let (w1, w2, w3) = if n >= 8 {
        (rd64(p), rd64(p.add((n >> 1) - 4)), rd64(p.add(n - 8)))
    } else {
        (rd64(p) & ((1u64 << (n * 8)) - 1), 0, 0)
    };
    let mut h: u64 = (w1 ^ (n as u64).wrapping_mul(0xA076_1D64_78BD_642F)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    h = (h ^ (h >> 29) ^ w2).wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
    h = (h ^ (h >> 31) ^ w3).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    h ^= h >> 32;
    h = h.wrapping_mul(0xD6E8_FEB8_6659_FD93);
    (h >> 32) as u32
}

/// How many ids from p and from q are equal before the first that differs. The arrays end in sentinels that
/// differ (and SNAKE_PAD more past them), so the run always ends, and the 4-wide loads stay inside them.
#[cfg(target_arch = "x86_64")]
#[inline(always)]
unsafe fn snake(p: *const u32, q: *const u32) -> i32 {
    // most snakes off the best diagonals end at once: one scalar compare first
    if *p != *q {
        return 0;
    }
    let mut k = 1usize;
    loop {
        let x = _mm_loadu_si128(p.add(k) as *const __m128i);
        let y = _mm_loadu_si128(q.add(k) as *const __m128i);
        let m = !(_mm_movemask_epi8(_mm_cmpeq_epi32(x, y)) as u32) & 0xffff;
        if m != 0 {
            return (k + (m.trailing_zeros() as usize >> 2)) as i32;
        }
        k += 4;
    }
}

#[cfg(not(target_arch = "x86_64"))]
#[inline(always)]
unsafe fn snake(p: *const u32, q: *const u32) -> i32 {
    let mut k = 0usize;
    while *p.add(k) == *q.add(k) {
        k += 1;
    }
    k as i32
}

/// Entries past each sentinel, so snake's 4-wide loads never read outside the arrays.
const SNAKE_PAD: usize = 3;

/// How many bytes from s1 and from s2 are equal, at most lim (may read 15 bytes past either run; the host pads).
#[cfg(target_arch = "x86_64")]
#[inline(always)]
unsafe fn common_len(buf: *const u8, s1: usize, s2: usize, lim: usize) -> usize {
    let (p, q) = (buf.add(s1), buf.add(s2));
    let mut k = 0usize;
    while k < lim {
        let x = _mm_loadu_si128(p.add(k) as *const __m128i);
        let y = _mm_loadu_si128(q.add(k) as *const __m128i);
        let m = !(_mm_movemask_epi8(_mm_cmpeq_epi8(x, y)) as u32) & 0xffff;
        if m != 0 {
            return (k + m.trailing_zeros() as usize).min(lim);
        }
        k += 16;
    }
    lim
}

#[cfg(not(target_arch = "x86_64"))]
#[inline(always)]
unsafe fn common_len(buf: *const u8, s1: usize, s2: usize, lim: usize) -> usize {
    let (p, q) = (buf.add(s1), buf.add(s2));
    let mut k = 0usize;
    while k < lim {
        let d = rd64(p.add(k)) ^ rd64(q.add(k));
        if d != 0 {
            return (k + (d.trailing_zeros() >> 3) as usize).min(lim);
        }
        k += 8;
    }
    lim
}

/// Whether buf[s1..s1+n) equals buf[s2..s2+n).
#[inline(always)]
unsafe fn same(buf: *const u8, s1: usize, s2: usize, n: usize) -> bool {
    let (mut p, mut q) = (buf.add(s1), buf.add(s2));
    let mut left = n;
    while left >= 8 {
        if rd64(p) != rd64(q) {
            return false;
        }
        p = p.add(8);
        q = q.add(8);
        left -= 8;
    }
    if left > 0 {
        let mask = (1u64 << (left * 8)) - 1;
        return (rd64(p) ^ rd64(q)) & mask == 0;
    }
    true
}

const BACKSLASH: u8 = 0x5c;

/// The 16 bytes at p as a bitmask: bit k is set when byte k is c1 or c2 (SSE2, x86-64's baseline).
#[cfg(target_arch = "x86_64")]
#[inline(always)]
unsafe fn mask2(p: *const u8, c1: u8, c2: u8) -> u32 {
    let x = _mm_loadu_si128(p as *const __m128i);
    let m = _mm_or_si128(_mm_cmpeq_epi8(x, _mm_set1_epi8(c1 as i8)), _mm_cmpeq_epi8(x, _mm_set1_epi8(c2 as i8)));
    _mm_movemask_epi8(m) as u32
}

#[cfg(target_arch = "x86_64")]
#[inline(always)]
unsafe fn find1(bp: *const u8, i: usize, e: usize, c: u8) -> usize {
    find2(bp, i, e, c, c)
}

#[cfg(all(target_arch = "x86_64", target_feature = "avx2"))]
#[inline(always)]
unsafe fn find2(bp: *const u8, mut i: usize, e: usize, c1: u8, c2: u8) -> usize {
    let (v1, v2) = (_mm256_set1_epi8(c1 as i8), _mm256_set1_epi8(c2 as i8));
    while i < e {
        let x = _mm256_loadu_si256(bp.add(i) as *const __m256i);
        let m = _mm256_movemask_epi8(_mm256_or_si256(_mm256_cmpeq_epi8(x, v1), _mm256_cmpeq_epi8(x, v2))) as u32;
        if m != 0 {
            let r = i + m.trailing_zeros() as usize;
            return if r < e { r } else { e };
        }
        i += 32;
    }
    e
}

#[cfg(all(target_arch = "x86_64", not(target_feature = "avx2")))]
#[inline(always)]
unsafe fn find2(bp: *const u8, mut i: usize, e: usize, c1: u8, c2: u8) -> usize {
    while i < e {
        let m = mask2(bp.add(i), c1, c2);
        if m != 0 {
            let r = i + m.trailing_zeros() as usize;
            return if r < e { r } else { e };
        }
        i += 16;
    }
    e
}

/// The first index from i (before e) whose byte is c, else e. Reads up to 15 bytes past e (the host pads 16).
#[cfg(target_arch = "wasm32")]
#[inline(always)]
unsafe fn find1(bp: *const u8, mut i: usize, e: usize, c: u8) -> usize {
    let v = u8x16_splat(c);
    while i < e {
        let m = u8x16_bitmask(u8x16_eq(v128_load(bp.add(i) as *const v128), v)) as u32;
        if m != 0 {
            let r = i + m.trailing_zeros() as usize;
            return if r < e { r } else { e };
        }
        i += 16;
    }
    e
}

/// The first index from i (before e) whose byte is c1 or c2, else e. Reads up to 15 bytes past e.
#[cfg(target_arch = "wasm32")]
#[inline(always)]
unsafe fn find2(bp: *const u8, mut i: usize, e: usize, c1: u8, c2: u8) -> usize {
    let (v1, v2) = (u8x16_splat(c1), u8x16_splat(c2));
    while i < e {
        let x = v128_load(bp.add(i) as *const v128);
        let m = u8x16_bitmask(v128_or(u8x16_eq(x, v1), u8x16_eq(x, v2))) as u32;
        if m != 0 {
            let r = i + m.trailing_zeros() as usize;
            return if r < e { r } else { e };
        }
        i += 16;
    }
    e
}

impl State {
    fn new() -> State {
        State {
            tab: vec![0; TB],
            id_s: Vec::new(),
            id_e: Vec::new(),
            a: Vec::new(),
            b: Vec::new(),
            a_s: Vec::new(),
            b_s: Vec::new(),
            a_nl: Vec::new(),
            b_nl: Vec::new(),
            keep_a: Vec::new(),
            keep_b: Vec::new(),
            in_a: Vec::new(),
            in_b: Vec::new(),
            ucnt: Vec::new(),
            upos: Vec::new(),
            uo: Vec::new(),
            un: Vec::new(),
            trace: Vec::new(),
            rows: Vec::new(),
            sa: Vec::new(),
            sb: Vec::new(),
            id_pos: Vec::new(),
            pred: 0,
            gchain: Vec::new(),
            gv: Vec::new(),
            ganc: Vec::new(),
            gtails: Vec::new(),
            gtail_j: Vec::new(),
            gprev: Vec::new(),
        }
    }

    /// Cuts the escaped string buf[s..e] into lines (after every \n escape) and interns each. With OPEN, e is the
    /// buffer's end and the string ends at its first unescaped quote, found in the same scan: the end is returned
    /// (usize::MAX on a refused input), so the JSON is read once, not once to find the strings and again to cut them.
    fn lines<const OPEN: bool>(&mut self, buf: &[u8], s: usize, mut e: usize, which: u8) -> usize {
        let mut ids = core::mem::take(if which == 0 { &mut self.a } else { &mut self.b });
        let mut starts = core::mem::take(if which == 0 { &mut self.a_s } else { &mut self.b_s });
        let mut nls = core::mem::take(if which == 0 { &mut self.a_nl } else { &mut self.b_nl });
        ids.clear();
        starts.clear();
        nls.clear();
        let est = (e - s) / 24 + 16;
        ids.reserve(est);
        starts.reserve(est);
        nls.reserve(est);
        let bp = buf.as_ptr();
        let mut i = s;
        let mut ls = s;
        let mut ok = true;
        unsafe {
            'outer: while i < e {
                // A new line equal to the old line the prediction names, newline included, needs no scan: equal
                // bytes from a token boundary are the same tokens.
                if which == 1 && i == ls {
                    // Bulk: the bytes from here equal to the old text's from the predicted line, as far as they go
                    // (16 at a time), and every whole old line inside that run is taken at once, in order.
                    let p = self.pred;
                    let na = self.a.len();
                    if p < na && *self.a_nl.get_unchecked(p) == 1 {
                        let s2 = *self.a_s.get_unchecked(p) as usize;
                        let oend = *self.a_s.get_unchecked(na) as usize;
                        let lim = (oend - s2).min(e - ls);
                        let eq = common_len(bp, s2, ls, lim);
                        let mut q = p;
                        while q < na
                            && *self.a_s.get_unchecked(q + 1) as usize - s2 <= eq
                            && *self.a_nl.get_unchecked(q) == 1
                        {
                            q += 1;
                        }
                        if q > p {
                            ids.extend_from_slice(self.a.get_unchecked(p..q));
                            nls.extend_from_slice(self.a_nl.get_unchecked(p..q));
                            let delta = ls.wrapping_sub(s2) as u32;
                            starts.extend(self.a_s.get_unchecked(p..q).iter().map(|&x| x.wrapping_add(delta)));
                            self.pred = q;
                            ls += *self.a_s.get_unchecked(q) as usize - s2;
                            i = ls;
                            continue;
                        }
                    }
                }
                // the next backslash (or, OPEN, quote), 16 bytes at a time
                i = if OPEN { find2(bp, i, e, BACKSLASH, b'"') } else { find1(bp, i, e, BACKSLASH) };
                if i >= e {
                    if OPEN {
                        ok = false;
                    }
                    break 'outer;
                }
                if OPEN && *bp.add(i) == b'"' {
                    e = i;
                    break 'outer;
                }
                let mut c2 = *bp.add(i + 1);
                // \r\n, a quarter of the lines: the \n right behind needs no scan of its own
                if c2 == b'r' && *bp.add(i + 2) == BACKSLASH && *bp.add(i + 3) == b'n' && i + 3 < e {
                    i += 2;
                    c2 = b'n';
                }
                if c2 == b'n' {
                    let le = i + 2;
                    let id = self.line_id(bp, ls, le, which, ids.len());
                    ids.push(id);
                    starts.push(ls as u32);
                    nls.push(1);
                    ls = le;
                } else if c2 == b'u' {
                    // JSON.stringify writes \u only for control characters and lone surrogates, in lowercase hex.
                    if i + 6 > e || !canonical_u(&buf[i + 2..i + 6]) {
                        ok = false;
                        break;
                    }
                    i += 4;
                } else if !(c2 == b'r' || c2 == b'"' || c2 == BACKSLASH || c2 == b't' || c2 == b'b' || c2 == b'f') {
                    ok = false;
                    break;
                }
                i += 2;
            }
            if ok && ls < e {
                let id = self.line_id(bp, ls, e, which, ids.len());
                ids.push(id);
                starts.push(ls as u32);
                nls.push(0);
            }
        }
        starts.push(e as u32);
        if which == 0 {
            self.a = ids;
            self.a_s = starts;
            self.a_nl = nls;
        } else {
            self.b = ids;
            self.b_s = starts;
            self.b_nl = nls;
        }
        if ok {
            e
        } else {
            usize::MAX
        }
    }

    /// The id of the line buf[s..e) of the old text (which 0) or the new one (which 1). A new line is first compared
    /// with the old line its predecessor's match predicts (the next one); only a miss is hashed, and a miss on a line
    /// the old text has once moves the prediction there.
    #[inline(always)]
    unsafe fn line_id(&mut self, bp: *const u8, s: usize, e: usize, which: u8, idx: usize) -> u32 {
        if which == 1 {
            let p = self.pred;
            if p < self.a.len() {
                let s2 = *self.a_s.get_unchecked(p) as usize;
                let e2 = *self.a_s.get_unchecked(p + 1) as usize;
                if e2 - s2 == e - s && same(bp, s2, s, e - s) {
                    self.pred = p + 1;
                    count!(13, 1);
                    return *self.a.get_unchecked(p);
                }
            }
        }
        let fresh = self.id_s.len() as u32;
        let id = self.intern(bp, s, e);
        if which == 0 {
            if id == fresh {
                self.id_pos.push(idx as u32);
            } else {
                *self.id_pos.get_unchecked_mut(id as usize) = u32::MAX;
            }
        } else if id == fresh {
            self.id_pos.push(u32::MAX);
        } else {
            let q = *self.id_pos.get_unchecked(id as usize);
            if q != u32::MAX {
                self.pred = q as usize + 1;
            }
        }
        id
    }

    /// Doubles the hash table and re-inserts every id.
    unsafe fn grow(&mut self, bp: *const u8) {
        let nb = self.tab.len() * 2;
        self.tab = vec![0; nb];
        for id in 0..self.id_s.len() {
            let h = hash_at(bp, self.id_s[id] as usize, self.id_e[id] as usize);
            let mut slot = (h as usize) & (nb - 1);
            while self.tab[slot] != 0 {
                slot = (slot + 1) & (nb - 1);
            }
            self.tab[slot] = ((h as u64) << 32) | (id as u64 + 1);
        }
    }

    #[inline(always)]
    unsafe fn intern(&mut self, bp: *const u8, s: usize, e: usize) -> u32 {
        if self.id_s.len() * 2 >= self.tab.len() {
            self.grow(bp);
        }
        let h = hash_at(bp, s, e);
        let mask = self.tab.len() - 1;
        let mut slot = (h as usize) & mask;
        let tab = self.tab.as_mut_ptr();
        loop {
            let v = *tab.add(slot);
            if v == 0 {
                let id = self.id_s.len() as u32;
                *tab.add(slot) = ((h as u64) << 32) | (id as u64 + 1);
                self.id_s.push(s as u32);
                self.id_e.push(e as u32);
                return id;
            }
            if (v >> 32) as u32 == h {
                let id = (v as u32) - 1;
                let ps = *self.id_s.get_unchecked(id as usize) as usize;
                let pe = *self.id_e.get_unchecked(id as usize) as usize;
                if pe - ps == e - s && same(bp, ps, s, e - s) {
                    return id;
                }
            }
            slot = (slot + 1) & mask;
        }
    }

    /// Prints each buffer's capacity in KiB (profiling builds only).
    #[cfg(feature = "prof")]
    fn sizes(&self, out_cap: usize) {
        extern "C" {
            fn dprintf(fd: i32, fmt: *const u8, ...) -> i32;
        }
        let kb = |c: usize, sz: usize| ((c * sz) >> 10) as i64;
        unsafe {
            dprintf(
                2,
                b"KiB out %ld tab %ld ids %ld %ld %ld id_se %ld %ld pos %ld trace %ld rows %ld sa %ld %ld uo %ld %ld gv %ld gchain %ld ganc %ld gprev %ld keep %ld %ld\n\0".as_ptr(),
                kb(out_cap, 1),
                kb(self.tab.capacity(), 8),
                kb(self.a.capacity(), 4) + kb(self.b.capacity(), 4),
                kb(self.a_s.capacity(), 4) + kb(self.b_s.capacity(), 4),
                kb(self.a_nl.capacity(), 1) + kb(self.b_nl.capacity(), 1),
                kb(self.id_s.capacity(), 4),
                kb(self.id_e.capacity(), 4),
                kb(self.id_pos.capacity(), 4),
                kb(self.trace.capacity(), 4),
                kb(self.rows.capacity(), 12),
                kb(self.sa.capacity(), 4),
                kb(self.sb.capacity(), 4),
                kb(self.uo.capacity(), 4),
                kb(self.un.capacity(), 4),
                kb(self.gv.capacity(), 4),
                kb(self.gchain.capacity(), 8),
                kb(self.ganc.capacity(), 8),
                kb(self.gprev.capacity(), 4),
                kb(self.keep_a.capacity(), 1),
                kb(self.keep_b.capacity(), 1),
            );
        }
    }

    fn reset(&mut self) {
        self.tab.fill(0);
        self.id_pos.clear();
        self.pred = 0;
        self.id_s.clear();
        self.id_e.clear();
    }

    /// The patch of one case whose old and new strings are buf[o.0..o.1) and buf[nw.0..nw.1), appended to out.
    fn diff(&mut self, buf: &[u8], o: (usize, usize), nw: (usize, usize), out: &mut Vec<u8>) -> bool {
        self.reset();
        if self.lines::<false>(buf, o.0, o.1, 0) == usize::MAX || self.lines::<false>(buf, nw.0, nw.1, 1) == usize::MAX
        {
            return false;
        }
        self.finish(buf, out);
        true
    }

    /// The patch of one case whose old string's bytes start at os, written as JSON.stringify writes it: the old
    /// string, then `","new":"`, then the new string. Returns the index of the new string's closing quote, or
    /// usize::MAX if the bytes are laid out otherwise (the caller then reads the file the general way).
    fn diff_open(&mut self, buf: &[u8], os: usize, out: &mut Vec<u8>) -> usize {
        const MID: &[u8] = b"\",\"new\":\"";
        self.reset();
        tick!(ta);
        let oe = self.lines::<true>(buf, os, buf.len(), 0);
        add!(11, ta);
        if oe == usize::MAX || !buf[oe..].starts_with(MID) {
            return usize::MAX;
        }
        tick!(tb);
        let ne = self.lines::<true>(buf, oe + MID.len(), buf.len(), 1);
        add!(12, tb);
        if ne == usize::MAX {
            return usize::MAX;
        }
        self.finish(buf, out);
        ne
    }

    /// The edit script and patch of the lines `lines` cut, appended to out.
    fn finish(&mut self, buf: &[u8], out: &mut Vec<u8>) {
        let n = self.a.len();
        let m = self.b.len();
        let nids = self.id_s.len();
        self.keep_a.clear();
        self.keep_a.resize(n, 0);
        self.keep_b.clear();
        self.keep_b.resize(m, 0);
        let mut p = 0;
        while p < n && p < m && self.a[p] == self.b[p] {
            p += 1;
        }
        let mut s = 0;
        while s < n - p && s < m - p && self.a[n - 1 - s] == self.b[m - 1 - s] {
            s += 1;
        }
        for i in 0..p {
            self.keep_a[i] = 1;
            self.keep_b[i] = 1;
        }
        for i in 0..s {
            self.keep_a[n - 1 - i] = 1;
            self.keep_b[m - 1 - i] = 1;
        }
        let nn = n - p - s;
        let mm = m - p - s;
        if nn > 0 && mm > 0 {
            self.middle(p, nn, mm, nids);
        }
        tick!(t1);
        self.emit(buf, out);
        add!(1, t1);
    }

    /// The edit script of a[p..p+nn] into b[p..p+mm]: marks the kept lines.
    ///
    /// The middle is cut at anchors: lines that occur once in each middle, on the longest increasing run of such
    /// pairs, whose neighbours (CUT_CONTEXT lines on each side) are equal in both texts too. The greedy search runs
    /// on each piece between two anchors from the piece's own start, and the anchors are kept.
    fn middle(&mut self, p: usize, nn: usize, mm: usize, nids: usize) {
        tick!(t9);
        let chain = {
            // anchors over the whole texts; a cut needs the CUT_STABLE chain anchors on each side of it on its own
            // diagonal, and must lie inside the middle
            if self.ucnt.len() < nids {
                self.ucnt.resize(nids, 0);
                self.upos.resize(nids, 0);
            }
            tick!(tg);
            let chain = self.global_chain();
            add!(15, tg);
            let s = CUT_STABLE;
            let w = CUT_SPAN as i64;
            let mut cut: Vec<(u32, u32)> = Vec::with_capacity(chain.len());
            // runs of chain anchors on one diagonal: a cut needs CUT_STABLE anchors of its run on each side, and no
            // anchor of another diagonal within CUT_SPAN old lines (longer than any moved block the chain may hold)
            let nc = chain.len();
            let mut t0 = 0usize;
            while t0 < nc {
                let k = chain[t0].0 as i64 - chain[t0].1 as i64;
                let mut t1 = t0;
                while t1 + 1 < nc && chain[t1 + 1].0 as i64 - chain[t1 + 1].1 as i64 == k {
                    t1 += 1;
                }
                let left = if t0 == 0 { i64::MIN / 2 } else { chain[t0 - 1].0 as i64 };
                let right = if t1 + 1 == nc { i64::MAX / 2 } else { chain[t1 + 1].0 as i64 };
                let (lo, hi) = (t0 + s, t1.saturating_sub(s));
                let mut t = lo;
                while t1 >= s && t <= hi {
                    let (i, j) = chain[t];
                    let mut ok = left < i as i64 - w && right > i as i64 + w;
                    let (i, j) = (i as usize, j as usize);
                    // and CUT_CONTEXT equal lines next to it on each side, so no swap with a neighbour ties it
                    let r = CUT_CONTEXT;
                    if ok && i >= r && j >= r && i + r < self.a.len() && j + r < self.b.len() {
                        for q in 1..=r {
                            if self.a[i - q] != self.b[j - q] || self.a[i + q] != self.b[j + q] {
                                ok = false;
                                break;
                            }
                        }
                    } else {
                        ok = false;
                    }
                    if ok && i >= p && j >= p && i < p + nn && j < p + mm {
                        cut.push(((i - p) as u32, (j - p) as u32));
                    }
                    t += 1;
                }
                t0 = t1 + 1;
            }
            self.gchain = chain;
            cut
        };
        add!(9, t9);
        tick!(t10);
        let (mut pi, mut pj) = (0usize, 0usize);
        for &(i, j) in chain.iter() {
            let (i, j) = (i as usize, j as usize);
            self.solve_range(p + pi, p + pj, i - pi, j - pj, nids);
            self.keep_a[p + i] = 1;
            self.keep_b[p + j] = 1;
            pi = i + 1;
            pj = j + 1;
        }
        self.solve_range(p + pi, p + pj, nn - pi, mm - pj, nids);
        add!(10, t10);
    }

    /// unique_chain(a, b) for the whole texts, the same pairs in the same order, in fewer passes: id_pos already says
    /// which old lines are their id's only one, so only the new text is counted. ucnt (zero on entry) is left zero.
    fn global_chain(&mut self) -> Vec<(u32, u32)> {
        let mut anc = core::mem::take(&mut self.ganc);
        anc.clear();
        unsafe {
            let c = self.ucnt.as_mut_ptr();
            let pos = self.upos.as_mut_ptr();
            for (j, &x) in self.b.iter().enumerate() {
                let p = c.add(x as usize);
                *p = (*p).saturating_add(1);
                *pos.add(x as usize) = j as u32;
            }
            let idp = self.id_pos.as_ptr();
            for (i, &x) in self.a.iter().enumerate() {
                if *idp.add(x as usize) == i as u32 && *c.add(x as usize) == 1 {
                    anc.push((i as u32, *pos.add(x as usize)));
                }
            }
            for &x in self.b.iter() {
                *c.add(x as usize) = 0;
            }
        }
        let chain = lis_chain(&anc, &mut self.gtails, &mut self.gtail_j, &mut self.gprev);
        self.ganc = anc;
        chain
    }

    /// The greedy search's edit script of a[pa..pa+n] into b[pb..pb+m], from its own start: marks the kept lines.
    /// A large piece is pruned (an upper bound from patience, a lower bound from the lines only one side has).
    fn solve_range(&mut self, pa: usize, pb: usize, n: usize, m: usize, nids: usize) {
        // The search's first snake: the lines both pieces start with are kept.
        let (mut pa, mut pb, mut n, mut m) = (pa, pb, n, m);
        unsafe {
            while n > 0 && m > 0 && *self.a.get_unchecked(pa) == *self.b.get_unchecked(pb) {
                *self.keep_a.get_unchecked_mut(pa) = 1;
                *self.keep_b.get_unchecked_mut(pb) = 1;
                pa += 1;
                pb += 1;
                n -= 1;
                m -= 1;
            }
        }
        // Nothing left on one side, or one line each that differ: every line left is an edit.
        if n == 0 || m == 0 || (n == 1 && m == 1) {
            return;
        }
        // Local copies with sentinels that never match (ids are < nids).
        let mut a = core::mem::take(&mut self.sa);
        let mut b = core::mem::take(&mut self.sb);
        a.clear();
        a.extend_from_slice(&self.a[pa..pa + n]);
        a.push(u32::MAX);
        b.clear();
        b.extend_from_slice(&self.b[pb..pb + m]);
        b.push(u32::MAX - 1);
        for _ in 0..SNAKE_PAD {
            a.push(u32::MAX);
            b.push(u32::MAX - 1);
        }
        if n + m <= SMALL_PIECE {
            let d = self.search::<false>(&a, &b, n as i32, m as i32, i32::MAX);
            let _ = d;
        } else {
            // in_a, in_b, ucnt are all zero between pieces (each piece clears what it set), so a piece costs its
            // own lines, never a pass over every id
            if self.in_a.len() < nids {
                self.in_a.resize(nids, 0);
                self.in_b.resize(nids, 0);
                self.ucnt.resize(nids, 0);
                self.upos.resize(nids, 0);
            }
            for &x in &a[..n] {
                self.in_a[x as usize] = 1;
            }
            for &x in &b[..m] {
                self.in_b[x as usize] = 1;
            }
            self.uo.clear();
            self.uo.resize(n + 1, 0);
            self.un.clear();
            self.un.resize(m + 1, 0);
            for i in (0..n).rev() {
                self.uo[i] = self.uo[i + 1] + (self.in_b[a[i] as usize] ^ 1) as i32;
            }
            for i in (0..m).rev() {
                self.un[i] = self.un[i + 1] + (self.in_a[b[i] as usize] ^ 1) as i32;
            }
            for &x in &a[..n] {
                self.in_a[x as usize] = 0;
            }
            for &x in &b[..m] {
                self.in_b[x as usize] = 0;
            }
            tick!(t2);
            let ub = if GLOBAL_UB {
                chain_bound(&self.gchain, &a[..n], &b[..m], pa, pb, &mut self.gv)
            } else {
                upper_bound(&a[..n], &b[..m], &mut self.ucnt, &mut self.upos)
            };
            add!(2, t2);
            tick!(t3);
            let mut d = self.search::<true>(&a, &b, n as i32, m as i32, ub);
            add!(3, t3);
            count!(5, 1);
            count!(6, n + m);
            count!(7, d);
            count!(14, ub);
            if d < 0 {
                d = self.search::<false>(&a, &b, n as i32, m as i32, i32::MAX);
            }
            let _ = d;
        }
        count!(8, 1);
        self.backtrack(pa, pb, n as i32, m as i32);
        self.sa = a;
        self.sb = b;
    }

    /// Myers's greedy search, pruned by `bound` (an upper bound on the script's length), trace kept for backtrack.
    /// A point is dropped when its edit count plus a lower bound on the edits it still needs exceeds the bound.
    /// Returns the length found, or -1 when every point was dropped.
    fn search<const PRUNE: bool>(&mut self, a: &[u32], b: &[u32], n: i32, m: i32, bound: i32) -> i32 {
        let tr = &mut self.trace;
        let rows = &mut self.rows;
        rows.clear();
        tr.clear();
        let uo = &self.uo;
        let un = &self.un;
        let delta = n - m;
        // row 0
        let mut x: i32 = 0;
        unsafe {
            while *a.get_unchecked(x as usize) == *b.get_unchecked(x as usize) {
                x += 1;
            }
        }
        tr.push(DEAD);
        tr.push(x);
        tr.push(DEAD);
        rows.push((1, 0, 1));
        if x >= n && x >= m {
            return 0;
        }
        let mut pbase: usize = 1;
        let mut plo: i32 = 0;
        let mut pcnt: usize = 1;
        let mut d: i32 = 0;
        loop {
            d += 1;
            if d > bound {
                return -1;
            }
            let slack = bound - d;
            let cnt = pcnt + 1;
            let lo = plo - 1;
            // the new row at nb, a dead pad on each side
            let nb = pbase + pcnt + 2;
            if tr.len() < nb + cnt + 1 {
                // every entry a row uses is written below (its pads included) before any is read, so growing needs
                // no fill: pages past the rows in use are never touched
                let need = nb + cnt + 1;
                if tr.capacity() < need {
                    tr.reserve(need.max(tr.capacity() * 2) - tr.len());
                }
                unsafe { tr.set_len(need) };
            }
            unsafe {
                let t = tr.as_mut_ptr();
                *t.add(nb - 1) = DEAD;
                *t.add(nb + cnt) = DEAD;
                let prev = t.add(pbase);
                let row = t.add(nb);
                let mut first: i32 = -1;
                let mut last: i32 = -1;
                let mut k = lo;
                for i in 0..cnt {
                    let xr = *prev.add(i).sub(1);
                    let xa = *prev.add(i);
                    // a deletion from k - 1, an insertion from k + 1; the deletion when both reach one point
                    let cr = if xr < n { xr + 1 } else { DEAD };
                    let ca = if xa - k <= m { xa } else { DEAD };
                    let mut nx = if ca > cr { ca } else { cr };
                    if nx < 0 {
                        *row.add(i) = DEAD;
                        k += 2;
                        continue;
                    }
                    let mut ny = nx - k;
                    let run = snake(a.as_ptr().add(nx as usize), b.as_ptr().add(ny as usize));
                    nx += run;
                    ny += run;
                    if nx >= n && ny >= m {
                        *row.add(i) = nx;
                        rows.push((nb as u32, lo, cnt as u32));
                        return d;
                    }
                    if !PRUNE {
                        *row.add(i) = nx;
                        if first < 0 {
                            first = i as i32;
                        }
                        last = i as i32;
                        k += 2;
                        continue;
                    }
                    let ou = *uo.get_unchecked(nx as usize);
                    let nu = *un.get_unchecked(ny as usize);
                    let mut imb = delta - k - ou + nu;
                    if imb < 0 {
                        imb = -imb;
                    }
                    if ou + nu + imb > slack {
                        *row.add(i) = DEAD;
                    } else {
                        *row.add(i) = nx;
                        if first < 0 {
                            first = i as i32;
                        }
                        last = i as i32;
                    }
                    k += 2;
                }
                if first < 0 {
                    return -1;
                }
                // keep [first, last]: the entries just outside it are dead, so they serve as the pads
                pbase = nb + first as usize;
                plo = lo + 2 * first;
                pcnt = (last - first + 1) as usize;
                rows.push((pbase as u32, plo, pcnt as u32));
            }
        }
    }

    fn backtrack(&mut self, pa: usize, pb: usize, n: i32, m: i32) {
        let tr = &self.trace;
        let rows = &self.rows;
        let get = |d: usize, k: i32| -> i32 {
            let (base, lo, cnt) = rows[d];
            let off = k - lo;
            if off < 0 || (off >> 1) as u32 >= cnt {
                -1
            } else {
                tr[base as usize + (off >> 1) as usize]
            }
        };
        let mut d = rows.len() - 1;
        let mut k = n - m;
        let mut x = get(d, k);
        let ka = &mut self.keep_a;
        let kb = &mut self.keep_b;
        while d > 0 {
            let xr = get(d - 1, k - 1);
            let xa = get(d - 1, k + 1);
            let can_r = xr >= 0 && xr < n;
            let can_a = xa >= 0 && xa - k <= m;
            let del = can_r && !(can_a && xa > xr + 1);
            let sx = if del { xr + 1 } else { xa };
            let mut i = sx;
            while i < x {
                ka[pa + i as usize] = 1;
                kb[pb + (i - k) as usize] = 1;
                i += 1;
            }
            if del {
                x = xr;
                k -= 1;
            } else {
                x = xa;
                k += 1;
            }
            d -= 1;
        }
        for i in 0..x {
            ka[pa + i as usize] = 1;
            kb[pb + i as usize] = 1;
        }
    }

    /// Writes the patch, JSON-escaped, from the kept flags.
    fn emit(&mut self, buf: &[u8], out: &mut Vec<u8>) {
        let n = self.a.len();
        let m = self.b.len();
        let ka = &self.keep_a;
        let kb = &self.keep_b;
        // change runs
        let mut ch: Vec<[u32; 4]> = Vec::with_capacity(2048);
        let (mut i, mut j) = (0usize, 0usize);
        let (mut deleted, mut inserted) = (0usize, 0usize);
        const ONES: u64 = 0x0101_0101_0101_0101;
        while i < n || j < m {
            // 8 kept lines on both sides at a time
            while i + 8 <= n && j + 8 <= m && unsafe { rd64(ka.as_ptr().add(i)) & rd64(kb.as_ptr().add(j)) } == ONES {
                i += 8;
                j += 8;
            }
            if i >= n && j >= m {
                break;
            }
            if i < n && j < m && ka[i] != 0 && kb[j] != 0 {
                i += 1;
                j += 1;
                continue;
            }
            let (o, q) = (i, j);
            while i < n && ka[i] == 0 {
                i += 1;
            }
            while j < m && kb[j] == 0 {
                j += 1;
            }
            ch.push([o as u32, q as u32, (i - o) as u32, (j - q) as u32]);
            deleted += i - o;
            inserted += j - q;
        }
        // hunks
        let mut hunks: Vec<(usize, usize)> = Vec::with_capacity(ch.len());
        let mut c = 0;
        while c < ch.len() {
            let mut e = c;
            while e + 1 < ch.len() && (ch[e + 1][0] - (ch[e][0] + ch[e][2])) as usize <= 6 {
                e += 1;
            }
            hunks.push((c, e));
            c = e + 1;
        }
        out.extend_from_slice(b"makefun-diff/1 old=");
        num(out, n);
        out.extend_from_slice(b" new=");
        num(out, m);
        out.extend_from_slice(b" hunks=");
        num(out, hunks.len());
        out.extend_from_slice(b" deleted=");
        num(out, deleted);
        out.extend_from_slice(b" inserted=");
        num(out, inserted);
        out.extend_from_slice(b"\\n");
        let a_s = &self.a_s;
        let b_s = &self.b_s;
        let a_nl = &self.a_nl;
        let b_nl = &self.b_nl;
        for &(c0, c1) in &hunks {
            let f = ch[c0];
            let l = ch[c1];
            let (fo, fp) = (f[0] as usize, f[1] as usize);
            let old_start = fo.saturating_sub(3);
            let new_start = fp - (fo - old_start);
            let lend = (l[0] + l[2]) as usize;
            let after = 3.min(n - lend);
            let old_end = lend + after;
            let new_end = (l[1] + l[3]) as usize + after;
            out.extend_from_slice(b"@ ");
            num(out, old_start + 1);
            out.push(b' ');
            num(out, old_end - old_start);
            out.push(b' ');
            num(out, new_start + 1);
            out.push(b' ');
            num(out, new_end - new_start);
            out.extend_from_slice(b"\\n");
            let mut at = old_start;
            for cc in &ch[c0..=c1] {
                let (co, cp, cd, ci) = (cc[0] as usize, cc[1] as usize, cc[2] as usize, cc[3] as usize);
                while at < co {
                    line(out, b'=', buf, a_s, a_nl, at);
                    at += 1;
                }
                for t in 0..cd {
                    line(out, b'-', buf, a_s, a_nl, co + t);
                }
                for t in 0..ci {
                    line(out, b'+', buf, b_s, b_nl, cp + t);
                }
                at = co + cd;
            }
            while at < old_end {
                line(out, b'=', buf, a_s, a_nl, at);
                at += 1;
            }
        }
    }
}

#[inline(always)]
fn line(out: &mut Vec<u8>, op: u8, buf: &[u8], starts: &[u32], nls: &[u8], i: usize) {
    unsafe {
        let s = *starts.get_unchecked(i) as usize;
        let len = *starts.get_unchecked(i + 1) as usize - s;
        out.reserve(len + 8);
        let at = out.len();
        let d = out.as_mut_ptr().add(at);
        *d = op;
        core::ptr::copy_nonoverlapping(buf.as_ptr().add(s), d.add(1), len);
        let mut w = at + 1 + len;
        if *nls.get_unchecked(i) == 0 {
            core::ptr::copy_nonoverlapping(b"\\n%\\n".as_ptr(), d.add(1 + len), 5);
            w += 5;
        }
        out.set_len(w);
    }
}

/// The length of some edit script of a into b (an upper bound on the shortest): lines that occur once in each are
/// matched along their longest increasing run (patience), and each gap between two matched lines is measured by an
/// exact Myers search of its own.
/// The pairs (i, j) of lines that occur once in a and once in b, on their longest increasing run, in order.
/// cnt (all zero, one per id) and pos_b (one per id) are scratch; cnt is left all zero again.
fn unique_chain(a: &[u32], b: &[u32], cnt: &mut [u8], pos_b: &mut [u32]) -> Vec<(u32, u32)> {
    // per id: (count in a, saturating at 2) | (count in b) << 2, and its position in b
    let mut anc: Vec<(u32, u32)> = Vec::with_capacity(a.len() / 2 + 1);
    unsafe {
        let c = cnt.as_mut_ptr();
        for &x in a {
            let p = c.add(x as usize);
            if *p & 3 < 2 {
                *p += 1;
            }
        }
        for (j, &x) in b.iter().enumerate() {
            let p = c.add(x as usize);
            if *p >> 2 < 2 {
                *p += 4;
            }
            *pos_b.get_unchecked_mut(x as usize) = j as u32;
        }
        // anchors in old order: (i, j), lines found once in each
        for (i, &x) in a.iter().enumerate() {
            if *c.add(x as usize) == 5 {
                anc.push((i as u32, *pos_b.get_unchecked(x as usize)));
            }
            *c.add(x as usize) = 0;
        }
        for &x in b {
            *c.add(x as usize) = 0;
        }
    }
    lis_chain(&anc, &mut Vec::new(), &mut Vec::new(), &mut Vec::new())
}

/// The longest strictly increasing run of j among the pairs (in old order), as patience finds it: the first tail
/// not below j is replaced. tails, tail_j and prev are scratch.
fn lis_chain(anc: &[(u32, u32)], tails: &mut Vec<u32>, tail_j: &mut Vec<u32>, prev: &mut Vec<u32>) -> Vec<(u32, u32)> {
    let na = anc.len();
    tails.clear();
    tail_j.clear();
    tails.reserve(na);
    tail_j.reserve(na);
    prev.clear();
    prev.resize(na, u32::MAX);
    unsafe {
        for t in 0..na {
            let j = anc.get_unchecked(t).1;
            let len = tail_j.len();
            let lo = if len == 0 || *tail_j.get_unchecked(len - 1) < j {
                len
            } else {
                let (mut lo, mut hi) = (0usize, len);
                while lo < hi {
                    let mid = (lo + hi) / 2;
                    if *tail_j.get_unchecked(mid) < j {
                        lo = mid + 1;
                    } else {
                        hi = mid;
                    }
                }
                lo
            };
            if lo > 0 {
                *prev.get_unchecked_mut(t) = *tails.get_unchecked(lo - 1);
            }
            if lo == len {
                tails.push(t as u32);
                tail_j.push(j);
            } else {
                *tails.get_unchecked_mut(lo) = t as u32;
                *tail_j.get_unchecked_mut(lo) = j;
            }
        }
    }
    let mut chain: Vec<(u32, u32)> = vec![(0, 0); tails.len()];
    if let Some(&last) = tails.last() {
        let mut t = last;
        let mut w = tails.len();
        while t != u32::MAX {
            w -= 1;
            chain[w] = anc[t as usize];
            t = prev[t as usize];
        }
    }
    chain
}

/// Large pieces take their upper bound from the whole texts' chain (true) or a chain of their own (false).
const GLOBAL_UB: bool = true;

/// The length of an edit script of a piece (a = old lines from pa, b = new lines from pb): the whole texts' chain
/// pairs that fall inside the piece are matched (they are in increasing order in both texts, so they are a common
/// subsequence), and each gap between two is measured by an exact Myers search. An upper bound on the shortest.
fn chain_bound(chain: &[(u32, u32)], a: &[u32], b: &[u32], pa: usize, pb: usize, v: &mut Vec<i32>) -> i32 {
    let (n, m) = (a.len(), b.len());
    let lo = chain.partition_point(|&(i, _)| (i as usize) < pa);
    let hi = chain.partition_point(|&(i, _)| (i as usize) < pa + n);
    let mut total: i64 = 0;
    let (mut pi, mut pj) = (0usize, 0usize);
    for &(i, j) in &chain[lo..hi] {
        let (i, j) = (i as usize - pa, j as usize);
        if j < pb + pj || j >= pb + m {
            continue;
        }
        let j = j - pb;
        total += gap_dist(&a[pi..i], &b[pj..j], v) as i64;
        pi = i + 1;
        pj = j + 1;
    }
    total += gap_dist(&a[pi..n], &b[pj..m], v) as i64;
    total.min(i32::MAX as i64 - 1) as i32
}

fn upper_bound(a: &[u32], b: &[u32], cnt: &mut [u8], pos_b: &mut [u32]) -> i32 {
    tick!(tu);
    let chain = unique_chain(a, b, cnt, pos_b);
    add!(15, tu);
    let mut total: i64 = 0;
    let (mut pi, mut pj) = (0usize, 0usize);
    let mut v: Vec<i32> = Vec::new();
    for &(i, j) in chain.iter().chain(core::iter::once(&(a.len() as u32, b.len() as u32))) {
        total += gap_dist(&a[pi..i as usize], &b[pj..j as usize], &mut v) as i64;
        pi = i as usize + 1;
        pj = j as usize + 1;
    }
    total.min(i32::MAX as i64 - 1) as i32
}

/// The length of the shortest edit script of a into b (plain Myers, no trace).
fn gap_dist(a: &[u32], b: &[u32], v: &mut Vec<i32>) -> i32 {
    let mut s = 0;
    while s < a.len() && s < b.len() && a[s] == b[s] {
        s += 1;
    }
    let mut e = 0;
    while e < a.len() - s && e < b.len() - s && a[a.len() - 1 - e] == b[b.len() - 1 - e] {
        e += 1;
    }
    let a = &a[s..a.len() - e];
    let b = &b[s..b.len() - e];
    let n = a.len() as i32;
    let m = b.len() as i32;
    if n == 0 || m == 0 {
        return n + m;
    }
    let max = (n + m) as usize;
    let off = max + 1;
    v.clear();
    v.resize(2 * max + 3, -1);
    v[off + 1] = 0;
    for d in 0..=(n + m) {
        let mut k = -d;
        while k <= d {
            let ki = (off as i32 + k) as usize;
            let mut x = if k == -d || (k != d && v[ki - 1] < v[ki + 1]) { v[ki + 1] } else { v[ki - 1] + 1 };
            let mut y = x - k;
            while x < n && y < m && a[x as usize] == b[y as usize] {
                x += 1;
                y += 1;
            }
            v[ki] = x;
            if x >= n && y >= m {
                return d;
            }
            k += 2;
        }
    }
    n + m
}

/// Whether the 4 hex digits after a \u are JSON.stringify's own: lowercase, and a control character or a surrogate.
fn canonical_u(h: &[u8]) -> bool {
    let mut v: u32 = 0;
    for &c in h {
        let d = match c {
            b'0'..=b'9' => c - b'0',
            b'a'..=b'f' => c - b'a' + 10,
            _ => return false,
        };
        v = v * 16 + d as u32;
    }
    // control characters JSON.stringify writes as \uXXXX (not \b \t \n \f \r), or a lone surrogate
    (v < 0x20 && !matches!(v, 0x08 | 0x09 | 0x0a | 0x0c | 0x0d)) || (0xd800..0xe000).contains(&v)
}

fn num(out: &mut Vec<u8>, mut v: usize) {
    let mut tmp = [0u8; 20];
    let mut i = 20;
    if v == 0 {
        out.push(b'0');
        return;
    }
    while v > 0 {
        i -= 1;
        tmp[i] = b'0' + (v % 10) as u8;
        v /= 10;
    }
    out.extend_from_slice(&tmp[i..]);
}

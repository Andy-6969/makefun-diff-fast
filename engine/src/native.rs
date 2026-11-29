// native.rs: the engine as a Node.js native addon (Linux x86-64), for main.ts's fast path.
// MIT. Written from scratch for make.fun's diff-speed bounty.
//
// Loading the addon does the whole job: its N-API entry point reads $MAKEFUN_INPUT_DIR/cases.json (default /input),
// runs the same solve() the WebAssembly build runs, writes $MAKEFUN_OUTPUT_DIR/answers.json (default /output) and
// ends the process at once (_exit(0): the answers are written and closed, and nothing else is left to do). If
// anything fails it hands back the exports object unchanged, and main.ts answers with the WebAssembly engine.
//
// The addon is built without std and linked with -nostdlib: it needs no library, and every libc function it calls
// (open, read, write, lseek, mmap, malloc and the like, unversioned) is bound when Node loads it, to the libc Node
// itself runs on. So it loads on any glibc a Node 22 image ships, old or new, and on musl.

use alloc::vec::Vec;
use core::ffi::{c_char, c_int, c_void};

type NapiEnv = *mut c_void;
type NapiValue = *mut c_void;

extern "C" {
    fn malloc(n: usize) -> *mut c_void;
    fn calloc(n: usize, size: usize) -> *mut c_void;
    fn realloc(p: *mut c_void, n: usize) -> *mut c_void;
    fn free(p: *mut c_void);
    fn posix_memalign(out: *mut *mut c_void, align: usize, n: usize) -> c_int;
    fn abort() -> !;
    fn _exit(code: c_int) -> !;
}

/// The global allocator: libc's malloc (every block here is aligned to at most 16 bytes, which malloc gives).
pub struct Libc;

unsafe impl core::alloc::GlobalAlloc for Libc {
    #[inline]
    unsafe fn alloc(&self, l: core::alloc::Layout) -> *mut u8 {
        if l.align() <= 16 {
            return malloc(l.size()) as *mut u8;
        }
        let mut p: *mut c_void = core::ptr::null_mut();
        if posix_memalign(&mut p, l.align(), l.size()) != 0 {
            return core::ptr::null_mut();
        }
        p as *mut u8
    }
    #[inline]
    unsafe fn alloc_zeroed(&self, l: core::alloc::Layout) -> *mut u8 {
        if l.align() <= 16 {
            return calloc(1, l.size()) as *mut u8;
        }
        let p = self.alloc(l);
        if !p.is_null() {
            core::ptr::write_bytes(p, 0, l.size());
        }
        p
    }
    #[inline]
    unsafe fn dealloc(&self, p: *mut u8, _l: core::alloc::Layout) {
        free(p as *mut c_void);
    }
    #[inline]
    unsafe fn realloc(&self, p: *mut u8, l: core::alloc::Layout, new: usize) -> *mut u8 {
        if l.align() <= 16 {
            return realloc(p as *mut c_void, new) as *mut u8;
        }
        let q = self.alloc(core::alloc::Layout::from_size_align_unchecked(new, l.align()));
        if !q.is_null() {
            core::ptr::copy_nonoverlapping(p, q, l.size().min(new));
            free(p as *mut c_void);
        }
        q
    }
}

#[cfg(not(feature = "arena"))]
#[global_allocator]
static GLOBAL: Libc = Libc;

/// A panic (a bug: an index out of range) ends the process; the harness then sees no answers.
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unsafe { abort() }
}

extern "C" {
    fn open(path: *const c_char, flags: c_int, ...) -> c_int;
    fn read(fd: c_int, buf: *mut c_void, n: usize) -> isize;
    fn write(fd: c_int, buf: *const c_void, n: usize) -> isize;
    fn lseek(fd: c_int, off: i64, whence: c_int) -> i64;
    fn ftruncate(fd: c_int, len: i64) -> c_int;
    fn close(fd: c_int) -> c_int;
    fn getenv(name: *const c_char) -> *const c_char;
    fn mmap(addr: *mut c_void, len: usize, prot: c_int, flags: c_int, fd: c_int, off: i64) -> *mut c_void;
    fn napi_get_boolean(env: NapiEnv, value: bool, result: *mut NapiValue) -> c_int;
}

#[cfg(feature = "prof")]
extern "C" {
    fn clock_gettime(clk: c_int, ts: *mut [i64; 2]) -> c_int;
}

/// Minor page faults so far (profiling builds only).
#[cfg(feature = "prof")]
pub unsafe fn faults() -> f64 {
    extern "C" {
        fn getrusage(who: c_int, r: *mut [i64; 18]) -> c_int;
    }
    let mut r = [0i64; 18];
    getrusage(0, &mut r);
    r[8] as f64
}

/// Thread CPU time in ms (profiling builds only).
#[cfg(feature = "prof")]
pub unsafe fn now_ms() -> f64 {
    let mut ts = [0i64; 2];
    clock_gettime(3, &mut ts); // CLOCK_THREAD_CPUTIME_ID
    ts[0] as f64 * 1e3 + ts[1] as f64 / 1e6
}

#[cfg(feature = "prof")]
unsafe fn report(t: &[f64], f: &[f64]) {
    extern "C" {
        fn dprintf(fd: c_int, fmt: *const c_char, ...) -> c_int;
    }
    let fmt = b"read %.2f solve %.2f write %.2f | old %.2f new %.2f chain %.2f search %.2f ub %.2f srch %.2f emit %.2f arena %.0f | fread %.0f fsolve %.0f fwrite %.0f\n\0";
    let p = &crate::PROF;
    dprintf(2, fmt.as_ptr() as *const c_char, t[1] - t[0], t[2] - t[1], t[3] - t[2], p[11], p[12], p[9], p[10], p[2], p[3], p[1], arena_used() as f64, f[1] - f[0], f[2] - f[1], f[3] - f[2]);
}

const O_RDONLY: c_int = 0;
const O_WRONLY: c_int = 1;
const O_CREAT: c_int = 0o100;
const O_TRUNC: c_int = 0o1000;
const PROT_READ: c_int = 1;
const PROT_WRITE: c_int = 2;
const MAP_PRIVATE: c_int = 0x02;
const MAP_FIXED: c_int = 0x10;
const MAP_ANONYMOUS: c_int = 0x20;
const MAP_POPULATE: c_int = 0x8000;
const MAP_NORESERVE: c_int = 0x4000;
/// Arena bytes populated up front per 2 input bytes (tuned on drawn cases; pages past it fault in as usual).
const HOT_PER_2_BYTES: usize = 1;
const SEEK_SET: c_int = 0;
const SEEK_END: c_int = 2;

// ---------------------------------------------------------------- memory: one arena, mapped and faulted in at once
//
// Every allocation comes from one anonymous mapping, bumped forward. Its first ARENA_HOT bytes are populated by the
// kernel in the one mmap call (MAP_POPULATE), so the run takes almost no page faults, each of which costs far more
// than the zeroing in a sandboxed kernel. Freeing the latest block steps the bump back; any other free is a no-op.
// Memory above `ZERO` (the highest the bump has reached) is still the kernel's zeroes, so zeroed allocations there
// skip the memset.

use core::alloc::{GlobalAlloc, Layout};

const ARENA_SIZE: usize = 768 << 20;
static mut BASE: usize = 0;
static mut CUR: usize = 0;
static mut END: usize = 0;
static mut ZERO: usize = 0;

/// Maps the arena (reserved, not committed) and populates its first `hot` bytes.
unsafe fn arena_init(hot: usize) -> bool {
    let p = mmap(core::ptr::null_mut(), ARENA_SIZE, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS | MAP_NORESERVE, -1, 0);
    if p as isize == -1 {
        return false;
    }
    let hot = (hot.min(ARENA_SIZE) + 4095) & !4095;
    if hot > 0 {
        let q = mmap(p, hot, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS | MAP_FIXED | MAP_POPULATE, -1, 0);
        if q != p {
            return false;
        }
    }
    BASE = p as usize;
    CUR = BASE;
    ZERO = BASE;
    END = BASE + ARENA_SIZE;
    true
}

/// Populates the `n` arena bytes above the highest point the bump has reached (still untouched, so remapping them
/// loses nothing).
#[cfg(feature = "arena")]
unsafe fn arena_populate(n: usize) {
    if BASE == 0 && !arena_init(0) {
        return;
    }
    let s = (ZERO + 4095) & !4095;
    let n = ((n + 4095) & !4095).min(END - s);
    if n > 0 {
        mmap(s as *mut c_void, n, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS | MAP_FIXED | MAP_POPULATE, -1, 0);
    }
}

#[cfg(feature = "prof")]
pub unsafe fn arena_used() -> usize {
    ZERO - BASE
}

pub struct Arena;

/// Free blocks per size class (class c holds blocks of 1 << c bytes), each block's first word linking the next.
static mut FREE: [usize; 64] = [0; 64];

/// The class of a block that holds n bytes (aligned to `align`): a power of two, at least 16 and at least align.
#[inline(always)]
fn class_of(n: usize, align: usize) -> usize {
    let n = n.max(16).max(align);
    (usize::BITS - (n - 1).leading_zeros()) as usize
}

// Blocks are powers of two from 16 bytes up, carved from the arena in order and kept on a free list per size once
// freed, so a case reuses the blocks of the one before it and the arena stays near the largest live set.
unsafe impl GlobalAlloc for Arena {
    #[inline]
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let c = class_of(l.size(), l.align());
        let head = FREE[c];
        if head != 0 {
            FREE[c] = *(head as *const usize);
            return head as *mut u8;
        }
        if BASE == 0 && !arena_init(0) {
            return core::ptr::null_mut();
        }
        let size = 1usize << c;
        let align = size.min(4096).max(l.align());
        let p = (CUR + align - 1) & !(align - 1);
        let e = p + size;
        if e > END {
            return core::ptr::null_mut();
        }
        CUR = e;
        if e > ZERO {
            ZERO = e;
        }
        p as *mut u8
    }
    #[inline]
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        let z = ZERO;
        let p = self.alloc(l);
        if !p.is_null() && (p as usize) < z {
            core::ptr::write_bytes(p, 0, (z - p as usize).min(l.size()));
        }
        p
    }
    #[inline]
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        let c = class_of(l.size(), l.align());
        *(p as *mut usize) = FREE[c];
        FREE[c] = p as usize;
    }
    #[inline]
    unsafe fn realloc(&self, p: *mut u8, l: Layout, new: usize) -> *mut u8 {
        if class_of(new, l.align()) == class_of(l.size(), l.align()) {
            return p;
        }
        let q = self.alloc(Layout::from_size_align_unchecked(new, l.align()));
        if !q.is_null() {
            core::ptr::copy_nonoverlapping(p, q, l.size().min(new));
            self.dealloc(p, l);
        }
        q
    }
}

#[cfg(feature = "arena")]
#[global_allocator]
static GLOBAL: Arena = Arena;

/// Without the arena: glibc's malloc, told to keep freed memory (no mmap per large block, no trimming), so each
/// case reuses the pages the one before it faulted in.
#[cfg(not(feature = "arena"))]
unsafe fn arena_populate(_n: usize) {
    extern "C" {
        fn mallopt(param: c_int, value: c_int) -> c_int;
    }
    mallopt(-3, 1 << 30); // M_MMAP_THRESHOLD
    mallopt(-1, 1 << 30); // M_TRIM_THRESHOLD
    mallopt(-2, 4 << 20); // M_TOP_PAD
}

/// `dir` (from env var `var`, else `default`) joined with `file`, as a NUL-terminated path.
unsafe fn path(var: &[u8], default: &[u8], file: &[u8]) -> Vec<u8> {
    let mut p = Vec::with_capacity(256);
    let v = getenv(var.as_ptr() as *const c_char);
    if v.is_null() {
        p.extend_from_slice(default);
    } else {
        let mut q = v as *const u8;
        while *q != 0 {
            p.push(*q);
            q = q.add(1);
        }
    }
    p.push(b'/');
    p.extend_from_slice(file);
    p.push(0);
    p
}

static mut OUT_FD: c_int = -1;

unsafe fn write_all(fd: c_int, bytes: &[u8]) -> bool {
    let mut put = 0usize;
    while put < bytes.len() {
        let r = write(fd, bytes.as_ptr().add(put) as *const c_void, bytes.len() - put);
        if r <= 0 {
            return false;
        }
        put += r as usize;
    }
    true
}

unsafe fn flush(bytes: &[u8]) -> bool {
    write_all(OUT_FD, bytes)
}

unsafe fn run() -> bool {
    #[cfg(feature = "prof")]
    let mut t = [now_ms(), 0.0, 0.0, 0.0];
    #[cfg(feature = "prof")]
    let mut f = [faults(), 0.0, 0.0, 0.0];
    let inp = path(b"MAKEFUN_INPUT_DIR\0", b"/input", b"cases.json");
    let fd = open(inp.as_ptr() as *const c_char, O_RDONLY);
    if fd < 0 {
        return false;
    }
    let size = lseek(fd, 0, SEEK_END);
    if size <= 0 || lseek(fd, 0, SEEK_SET) != 0 {
        close(fd);
        return false;
    }
    let size = size as usize;
    arena_populate(size / 2 * HOT_PER_2_BYTES);
    // The file is mapped, not copied: a zeroed anonymous span one page longer than the file, with the file mapped
    // over its start, so the 16 bytes past the end that the scans may read are always mapped and zero.
    let span = (size + 4096 + 4095) & !4095;
    let base = mmap(core::ptr::null_mut(), span, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    if base as isize == -1 {
        close(fd);
        return false;
    }
    let m = mmap(base, size, PROT_READ, MAP_PRIVATE | MAP_FIXED | MAP_POPULATE, fd, 0);
    close(fd);
    if m != base {
        return false;
    }
    let buf = base as *mut u8;
    #[cfg(feature = "prof")]
    {
        t[1] = now_ms();
        f[1] = faults();
    }
    let outp = path(b"MAKEFUN_OUTPUT_DIR\0", b"/output", b"answers.json");
    let fd = open(outp.as_ptr() as *const c_char, O_WRONLY | O_CREAT | O_TRUNC, 0o644 as c_int);
    if fd < 0 {
        return false;
    }
    // each case's answer goes out as soon as it is made, so the answer buffer's pages are reused
    OUT_FD = fd;
    crate::FLUSH = Some(flush);
    if crate::solve(buf, size) != 0 {
        close(fd);
        return false;
    }
    #[cfg(feature = "prof")]
    {
        t[2] = now_ms();
        f[2] = faults();
    }
    if crate::FLUSH_RESET && (ftruncate(fd, 0) != 0 || lseek(fd, 0, SEEK_SET) != 0) {
        close(fd);
        return false;
    }
    let (op, ol) = (crate::out_ptr(), crate::out_len());
    if !write_all(fd, core::slice::from_raw_parts(op, ol)) {
        close(fd);
        return false;
    }
    #[cfg(feature = "prof")]
    {
        t[3] = now_ms();
        f[3] = faults();
        report(&t, &f);
    }
    close(fd) == 0
}

/// Node's N-API entry point: answers the cases while the addon loads, then hands back `true` (or, on failure, the
/// exports object unchanged).
#[no_mangle]
pub unsafe extern "C" fn napi_register_module_v1(env: NapiEnv, exports: NapiValue) -> NapiValue {
    if run() {
        // the answers are written and closed: nothing is left for Node to do, so the process ends here
        #[cfg(not(feature = "noexit"))]
        _exit(0);
        #[allow(unreachable_code)]
        let mut t: NapiValue = core::ptr::null_mut();
        if napi_get_boolean(env, true, &mut t) == 0 && !t.is_null() {
            return t;
        }
    }
    exports
}

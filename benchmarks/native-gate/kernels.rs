// The kernels of kernels.c in Rust, for those native.ts has. Usage and output are
// the same; so is the fairness rule. Nothing is checked, as in C.
use std::sync::atomic::{AtomicU32, Ordering};

type Words = *mut u32;

fn lcg(x: u32) -> u32 {
    x.wrapping_mul(1103515245).wrapping_add(12345)
}

unsafe fn k1(n: u64, seed: u32) -> u64 {
    let u: Vec<u32> = (0..1 << 20).map(|i| i & 4095).collect();
    let u = u.as_ptr();
    let (mut x, mut s) = (seed, 0u32);
    for _ in 0..n {
        x = lcg(x);
        let (b, k) = (((x >> 8) & 255) << 12, (x >> 16) & 4095);
        let (mut lo, mut hi) = (0u32, 4096u32);
        while lo < hi {
            let m = (lo + hi) >> 1;
            if *u.add((b + m) as usize) < k {
                lo = m + 1
            } else {
                hi = m
            }
        }
        s = s.wrapping_add(lo);
    }
    s as u64
}

unsafe fn k2(n: u64, seed: u32) -> u64 {
    let u: Vec<u32> = (0..1u32 << 20)
        .map(|i| i.wrapping_mul(0x85EBCA6B) ^ seed)
        .collect();
    let base = u.as_ptr() as *const u8;
    let mut s = 0u32;
    // The index as a byte offset: see k2_seq in kernels.c.
    for i in 0..n {
        s = s.wrapping_add(*(base.add(((i & 0xfffff) << 2) as usize) as *const u32));
    }
    s as u64
}

fn k3(n: u64, seed: u32) -> u64 {
    let mut h = 0xcbf29ce484222325u64 ^ seed as u64;
    for i in 0..n {
        h = (h ^ (i & 255)).wrapping_mul(0x100000001b3);
    }
    h
}

unsafe fn k5(n: u64, seed: u32) -> u64 {
    let buf: Vec<u8> = (0..1u32 << 20)
        .map(|i| i.wrapping_mul(131).wrapping_add(7).wrapping_add(seed) as u8)
        .collect();
    let (mut x, mut s) = (seed, 0u32);
    for _ in 0..n {
        x = lcg(x);
        let row = buf.as_ptr().add((((x >> 8) & 32767) << 5) as usize);
        let a = (row.add(12) as *const u32).read_unaligned();
        let b = (row.add(16) as *const u32).read_unaligned();
        s = s.wrapping_add(a ^ b);
    }
    s as u64
}

/// The CRC-32C instruction on 8 bytes, as kernels.c uses it.
#[cfg(target_arch = "aarch64")]
use std::arch::aarch64::__crc32cd as crc32c_word;
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "sse4.2")]
fn crc32c_word(crc: u32, word: u64) -> u32 {
    std::arch::x86_64::_mm_crc32_u64(crc as u64, word) as u32
}

#[cfg_attr(target_arch = "aarch64", target_feature(enable = "crc"))]
#[cfg_attr(target_arch = "x86_64", target_feature(enable = "sse4.2"))]
unsafe fn k6(n: u64, seed: u32) -> u64 {
    let page: Vec<u8> = (0..16384u32)
        .map(|i| (i * 7 + (i >> 8)).wrapping_add(seed) as u8)
        .collect();
    let words = page.as_ptr() as *const u64;
    let mut crc = u32::MAX;
    for _ in 0..n {
        for i in 0..2048 {
            crc = crc32c_word(crc, words.add(i).read_unaligned());
        }
    }
    crc as u64
}

unsafe fn k7(n: u64, seed: u32) -> u64 {
    let col: Vec<u32> = (0..1u32 << 20)
        .map(|i| (i * 37 + (i >> 10)).wrapping_add(seed) & 4095)
        .collect();
    let mut s = 0u64;
    for i in 0..n {
        let batch = col.as_ptr().add(((i & 1023) << 10) as usize);
        let mut sum = 0u64;
        for j in 0..1024 {
            let v = *batch.add(j);
            sum += if v > 2048 { v as u64 } else { 0 };
        }
        s += sum;
    }
    s
}

const LOG_RECORDS: u32 = 1 << 20;
const LOG_THREADS: u32 = 8;

struct LogJob {
    ring: Words,
    lsn: *const AtomicU32,
    n: u64,
    tid: u32,
}

// The threads write distinct records of the ring, and the counter is atomic.
unsafe impl Send for LogJob {}

unsafe fn log_thread(job: LogJob) {
    let (ring, lsn, n, tid) = (job.ring, job.lsn, job.n, job.tid);
    for i in 0..n {
        // The ordering of kernels.c.
        let at = (*lsn).fetch_add(1, Ordering::Relaxed);
        let h = (tid.wrapping_mul(0x9E3779B1) ^ i as u32).wrapping_mul(0x85EBCA6B);
        let rec = ring.add(((at & (LOG_RECORDS - 1)) * 4) as usize);
        *rec = at;
        *rec.add(1) = tid;
        *rec.add(2) = i as u32;
        *rec.add(3) = h;
    }
}

unsafe fn k8(n: u64) -> u64 {
    let mut ring = vec![0u32; LOG_RECORDS as usize * 4];
    let lsn = AtomicU32::new(0);
    let words = ring.as_mut_ptr();
    let (mut sum, mut left) = (0u64, n);
    while left > 0 {
        let round = left.min(LOG_RECORDS as u64);
        left -= round;
        lsn.store(0, Ordering::Relaxed);
        std::thread::scope(|scope| {
            for tid in 0..LOG_THREADS {
                let job = LogJob {
                    ring: words,
                    lsn: &lsn,
                    n: round / LOG_THREADS as u64,
                    tid,
                };
                scope.spawn(move || log_thread(job));
            }
        });
        let total = lsn.load(Ordering::Relaxed) as usize;
        for slot in 0..total {
            sum = sum.wrapping_add(*words.add(slot * 4 + 3) as u64);
        }
    }
    sum
}

const PAGE_WORDS: usize = 4096;
const PAGE_CAP: u32 = (PAGE_WORDS as u32 - 6) / 2;
const MAX_PAGES: usize = 1 << 13;

struct Tree {
    pages: Words,
    next: u32,
    root: u32,
}

unsafe fn child_index(g: Words, k: u32) -> u32 {
    let (mut lo, mut hi) = (1, *g.add(1));
    while lo < hi {
        let m = (lo + hi) >> 1;
        if *g.add(4 + 2 * m as usize) <= k {
            lo = m + 1
        } else {
            hi = m
        }
    }
    lo - 1
}

unsafe fn leaf_lower(g: Words, k: u32) -> u32 {
    let (mut lo, mut hi) = (0, *g.add(1));
    while lo < hi {
        let m = (lo + hi) >> 1;
        if *g.add(4 + 2 * m as usize) < k {
            lo = m + 1
        } else {
            hi = m
        }
    }
    lo
}

unsafe fn insert_at(g: Words, pos: u32, k: u32, v: u32) {
    let at = g.add(4 + 2 * pos as usize);
    std::ptr::copy(at, at.add(2), 2 * (*g.add(1) - pos) as usize);
    *at = k;
    *at.add(1) = v;
    *g.add(1) += 1;
}

impl Tree {
    unsafe fn page(&self, p: u32) -> Words {
        self.pages.add(p as usize * PAGE_WORDS)
    }

    unsafe fn new_page(&mut self, kind: u32) -> u32 {
        let p = self.next;
        self.next += 1;
        let g = self.page(p);
        *g = kind;
        *g.add(1) = 0;
        *g.add(2) = 0;
        p
    }

    /// Moves the pairs from `from` on to a new page.
    unsafe fn split(&mut self, g: Words, from: u32, kind: u32) -> u32 {
        let q = self.new_page(kind);
        let h = self.page(q);
        let moved = *g.add(1) - from;
        std::ptr::copy_nonoverlapping(g.add(4 + 2 * from as usize), h.add(4), 2 * moved as usize);
        *h.add(1) = moved;
        *g.add(1) = from;
        q
    }

    unsafe fn insert(&mut self, k: u32, v: u32) {
        let (mut path, mut idx) = ([0u32; 16], [0u32; 16]);
        let (mut depth, mut p) = (0, self.root);
        while *self.page(p) != 1 {
            let g = self.page(p);
            let i = child_index(g, k);
            *path.get_unchecked_mut(depth) = p;
            *idx.get_unchecked_mut(depth) = i;
            depth += 1;
            p = *g.add(5 + 2 * i as usize);
        }
        let g = self.page(p);
        insert_at(g, leaf_lower(g, k), k, v);
        if *g.add(1) <= PAGE_CAP {
            return;
        }
        let mut right = self.split(g, *g.add(1) / 2, 1);
        let h = self.page(right);
        *h.add(2) = *g.add(2);
        *g.add(2) = right;
        let mut sep = *h.add(4);
        while depth > 0 {
            depth -= 1;
            let pg = self.page(*path.get_unchecked(depth));
            insert_at(pg, *idx.get_unchecked(depth) + 1, sep, right);
            if *pg.add(1) <= PAGE_CAP {
                return;
            }
            right = self.split(pg, *pg.add(1) / 2, 0);
            let rg = self.page(right);
            sep = *rg.add(4);
            *rg.add(4) = 0;
        }
        let root = self.new_page(0);
        let rg = self.page(root);
        *rg.add(4) = 0;
        *rg.add(5) = self.root;
        *rg.add(6) = sep;
        *rg.add(7) = right;
        *rg.add(1) = 2;
        self.root = root;
    }

    unsafe fn lookup(&self, k: u32) -> u32 {
        let mut p = self.root;
        loop {
            let g = self.page(p);
            if *g == 1 {
                let i = leaf_lower(g, k);
                let is_found = i < *g.add(1) && *g.add(4 + 2 * i as usize) == k;
                return if is_found {
                    *g.add(5 + 2 * i as usize) + 1
                } else {
                    0
                };
            }
            p = *g.add(5 + 2 * child_index(g, k) as usize);
        }
    }
}

unsafe fn k9(n: u64, seed: u32) -> u64 {
    let mut pages = vec![0u32; MAX_PAGES * PAGE_WORDS];
    let mut tree = Tree {
        pages: pages.as_mut_ptr(),
        next: 0,
        root: 0,
    };
    tree.root = tree.new_page(1);
    let (mut x, mut s) = (seed, 0u32);
    for i in 0..n {
        x = lcg(x);
        tree.insert(x, i as u32);
        s = s.wrapping_add(tree.lookup(x));
    }
    s as u64
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (name, n, seed) = (&args[1], args[2].parse().unwrap(), args[3].parse().unwrap());
    let result = unsafe {
        match name.as_str() {
            "k1_private" => k1(n, seed),
            "k2_seq_u32" => k2(n, seed),
            "k3_fnv64" => k3(n, seed),
            "k5_row_field" => k5(n, seed),
            "k6_crc32c_page" => k6(n, seed),
            "k7_filter_sum" => k7(n, seed),
            "k8_log_append" => k8(n),
            "k9_btree" => k9(n, seed),
            _ => panic!("unknown kernel {name}"),
        }
    };
    println!("{name} {n} {result}");
}

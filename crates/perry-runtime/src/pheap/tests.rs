//! Unit tests of the page heap: a model checker that runs random programs
//! against a reference model of reachability and ageing, and targeted tests
//! for the edge cases.
//!
//! Test objects: `GcHeader` (size = the object's total bytes), one word with
//! the object's id, then reference slots (a header address or 0) to the end.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};

use super::classes::GEOM;
use super::region::REGION;
use super::*;

const ARENA: u8 = GC_FLAG_ARENA;
const TENURED: u8 = GC_FLAG_TENURED;

fn put_header(c: usize, total: usize, flags: u8) {
    unsafe { *(c as *mut u64) = 7 | (flags as u64) << 8 | (total as u64) << 32 }
}
fn total_of(c: usize) -> usize {
    unsafe { (*(c as *const u64) >> 32) as usize }
}
fn flags(c: usize) -> u8 {
    unsafe { *((c + 1) as *const u8) }
}
fn id_of(c: usize) -> u64 {
    unsafe { *((c + 8) as *const u64) }
}
fn slots(total: usize) -> usize {
    (total - 16) / 8
}
fn slot(c: usize, i: usize) -> usize {
    c + 16 + 8 * i
}
fn read(c: usize, i: usize) -> usize {
    unsafe { *(slot(c, i) as *const usize) }
}
fn init_obj(c: usize, total: usize, flags: u8, id: u64) {
    put_header(c, total, flags);
    unsafe {
        *((c + 8) as *mut u64) = id;
        std::ptr::write_bytes(slot(c, 0) as *mut u8, 0, slots(total) * 8);
    }
}

static NEXT_ID: AtomicU64 = AtomicU64::new(1);
fn fresh_id() -> u64 {
    NEXT_ID.fetch_add(1, Ordering::Relaxed)
}

/// A new young object.
fn young(total: usize, finalize: bool) -> usize {
    let c = if total > MAX_SMALL_BYTES {
        alloc_large(total, false, finalize)
    } else {
        alloc_small(class_of(total), finalize)
    } as usize;
    init_obj(c, total, ARENA, fresh_id());
    c
}
/// A new object that is old from birth.
fn born_old(total: usize, finalize: bool) -> usize {
    let c = alloc_old(total, finalize) as usize;
    init_obj(c, total, ARENA | TENURED, fresh_id());
    c
}
/// An object outside the heap (a malloc object) with `n` reference slots.
fn outside(n: usize) -> usize {
    let c = Box::leak(vec![0u64; n + 2].into_boxed_slice()).as_mut_ptr() as usize;
    init_obj(c, 16 + 8 * n, 0, fresh_id());
    c
}
fn store(parent: usize, i: usize, child: usize) {
    unsafe { *(slot(parent, i) as *mut usize) = child };
    record_store(parent as *mut u8, slot(parent, i), child);
}
fn generation_of(c: usize) -> Option<Gen> {
    cell_of(c)
        .filter(|x| x.header as usize == c)
        .map(|x| x.generation)
}
fn remembered(c: usize) -> bool {
    flags(c) & REMEMBERED != 0
}

#[derive(Default)]
struct TestHost {
    roots: Vec<usize>,
    /// Objects outside the heap: not traced by a young collection.
    outside: Vec<usize>,
    finalized: Vec<u64>,
    /// `(parent, lo, hi)` of every partial scan asked for.
    ranges: Vec<(usize, usize, usize)>,
    /// Allocate an old cell of this size from inside the next finalize hook.
    birth: Option<(usize, bool)>,
    births: Vec<usize>,
    /// Allocate YOUNG cells of these sizes from inside the next finalize hook.
    fresh: Vec<(usize, bool)>,
}

impl Host for TestHost {
    fn roots(&mut self, kind: Kind, visit: &mut dyn FnMut(usize)) {
        for &r in &self.roots {
            visit(r);
        }
        if kind == Kind::Full {
            for &e in &self.outside {
                for i in 0..slots(total_of(e)) {
                    if read(e, i) != 0 {
                        visit(read(e, i));
                    }
                }
            }
        }
    }
    fn trace(&mut self, cell: *mut u8, lo: usize, hi: usize, visit: &mut dyn FnMut(usize, usize)) {
        let c = cell as usize;
        // The calls below and above a run (`for_each_remembered`) are not
        // ranges of dirty pages.
        if lo != 0 && hi != usize::MAX {
            self.ranges.push((c, lo, hi));
        }
        for i in 0..slots(total_of(c)) {
            let s = slot(c, i);
            if s >= lo && s < hi && read(c, i) != 0 {
                visit(s, read(c, i));
            }
        }
    }
    fn finalize(&mut self, cell: *mut u8) {
        self.finalized.push(id_of(cell as usize));
        for (total, finalize) in std::mem::take(&mut self.fresh) {
            self.births.push(young(total, finalize));
        }
        if let Some((total, finalize)) = self.birth.take() {
            self.births.push(born_old(total, finalize));
        }
    }
}

/// `PHEAP_TEST_NO_VERIFY` runs the tests on their own assertions alone
/// (used to show that they catch a broken heap without the verifier).
fn verifying() -> bool {
    std::env::var_os("PHEAP_TEST_NO_VERIFY").is_none()
}
fn check_now(h: &mut TestHost) {
    if verifying() {
        verify(When::Mutator, Some(h));
    }
}

fn host(roots: &[usize]) -> TestHost {
    set_verify(verifying());
    TestHost {
        roots: roots.to_vec(),
        ..TestHost::default()
    }
}

// ---------------------------------------------------------------------------
// Model checker

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

struct Obj {
    addr: usize,
    total: usize,
    /// Bytes of the cell from its header.
    extent: usize,
    /// Bytes the heap counts for it when old.
    counted: usize,
    finalize: bool,
    generation: Gen,
    /// Non-null slots: `(index, child id)`.
    refs: Vec<(usize, u64)>,
    outside: bool,
}

struct Model {
    objs: HashMap<u64, Obj>,
    by_addr: BTreeMap<usize, u64>,
    roots: Vec<u64>,
    outside: Vec<u64>,
    dead_finalizable: HashSet<u64>,
    rng: Rng,
    host: TestHost,
    collections: usize,
    promoted: usize,
}

impl Model {
    fn new(seed: u64) -> Model {
        let mut m = Model {
            objs: HashMap::new(),
            by_addr: BTreeMap::new(),
            roots: Vec::new(),
            outside: Vec::new(),
            dead_finalizable: HashSet::new(),
            rng: Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1),
            host: host(&[]),
            collections: 0,
            promoted: 0,
        };
        for _ in 0..4 {
            let c = outside(16);
            let id = id_of(c);
            m.objs.insert(
                id,
                Obj {
                    addr: c,
                    total: total_of(c),
                    extent: 0,
                    counted: 0,
                    finalize: false,
                    generation: Gen::Old,
                    refs: Vec::new(),
                    outside: true,
                },
            );
            m.outside.push(id);
        }
        m
    }

    fn alloc(&mut self) -> u64 {
        let r = self.rng.below(1000);
        let total = if r < 2 {
            REGION + self.rng.below(2 * REGION)
        } else if r < 40 {
            MAX_SMALL_BYTES + 1 + self.rng.below(60_000)
        } else {
            let c = self.rng.below(SMALL_CLASSES) as u8;
            let lo = if c == 0 { 16 } else { cell_bytes(c - 1) + 1 };
            lo + self.rng.below(cell_bytes(c) - lo + 1)
        };
        let finalize = self.rng.below(100) < 15;
        let old = self.rng.below(100) < 5;
        let c = if old {
            alloc_old(total, finalize)
        } else if total > MAX_SMALL_BYTES {
            alloc_large(total, false, finalize)
        } else {
            alloc_small(class_of(total), finalize)
        } as usize;
        let (extent, counted) = if total > MAX_SMALL_BYTES {
            let mut n = (16 + total).div_ceil(PAGE);
            if n > 64 && 16 + total + n.div_ceil(64) * 8 > n * PAGE {
                n += 1;
            }
            (n * PAGE - 16, n * PAGE)
        } else {
            let b = cell_bytes(class_of(total));
            (b, b)
        };
        if let Some((&a, id)) = self.by_addr.range(..c + extent).next_back() {
            assert!(
                a + self.objs[id].extent <= c,
                "allocation {c:#x} lands on the cell at {a:#x}"
            );
        }
        let id = fresh_id();
        init_obj(c, total, if old { ARENA | TENURED } else { ARENA }, id);
        self.by_addr.insert(c, id);
        self.objs.insert(
            id,
            Obj {
                addr: c,
                total,
                extent,
                counted,
                finalize,
                generation: if old { Gen::Old } else { Gen::New },
                refs: Vec::new(),
                outside: false,
            },
        );
        id
    }

    /// A reachable object: a root or outside object, or one a few references away.
    fn pick(&mut self) -> u64 {
        let k = self.rng.below(self.roots.len() + self.outside.len());
        let mut id = if k < self.roots.len() {
            self.roots[k]
        } else {
            self.outside[k - self.roots.len()]
        };
        for _ in 0..self.rng.below(4) {
            let n = self.objs[&id].refs.len();
            if n == 0 {
                break;
            }
            id = self.objs[&id].refs[self.rng.below(n)].1;
        }
        id
    }

    fn store(&mut self) {
        let p = self.pick();
        let n = slots(self.objs[&p].total);
        if n == 0 {
            return;
        }
        let i = if self.rng.below(2) == 0 {
            self.rng.below(n)
        } else {
            self.rng.below(n.min(8))
        };
        let child = if self.rng.below(3) == 0 {
            self.alloc()
        } else {
            self.pick()
        };
        store(self.objs[&p].addr, i, self.objs[&child].addr);
        let refs = &mut self.objs.get_mut(&p).unwrap().refs;
        refs.retain(|&(j, _)| j != i);
        refs.push((i, child));
    }

    fn store_null(&mut self) {
        let p = self.pick();
        let n = self.objs[&p].refs.len();
        if n == 0 {
            return;
        }
        let k = self.rng.below(n);
        let (i, _) = self.objs.get_mut(&p).unwrap().refs.swap_remove(k);
        store(self.objs[&p].addr, i, 0);
    }

    fn sync_host(&mut self) {
        self.host.roots = self.roots.iter().map(|id| self.objs[id].addr).collect();
        self.host.outside = self.outside.iter().map(|id| self.objs[id].addr).collect();
    }

    fn collect(&mut self, kind: Kind) {
        // What must be live afterwards. A young collection frees no old cell
        // and treats every old cell and outside object as a root.
        let mut work: Vec<u64> = self
            .roots
            .iter()
            .chain(self.outside.iter())
            .copied()
            .collect();
        if kind == Kind::Young {
            work.extend(
                self.objs
                    .iter()
                    .filter(|(_, o)| o.generation == Gen::Old)
                    .map(|(&id, _)| id),
            );
        }
        let mut live: HashSet<u64> = work.iter().copied().collect();
        while let Some(id) = work.pop() {
            for &(_, ch) in &self.objs[&id].refs {
                if live.insert(ch) {
                    work.push(ch);
                }
            }
        }
        let dead: Vec<u64> = self
            .objs
            .keys()
            .filter(|id| !live.contains(id))
            .copied()
            .collect();
        for id in dead {
            let o = self.objs.remove(&id).unwrap();
            self.by_addr.remove(&o.addr);
            if o.finalize {
                self.dead_finalizable.insert(id);
            }
        }
        for o in self.objs.values_mut().filter(|o| !o.outside) {
            if o.generation != Gen::Old && (kind == Kind::Full || o.generation == Gen::Survivor) {
                self.promoted += 1;
            }
            o.generation = match (kind, o.generation) {
                (Kind::Young, Gen::New) => Gen::Survivor,
                _ => Gen::Old,
            };
        }
        self.sync_host();
        match kind {
            Kind::Young => collect_young(&mut self.host),
            Kind::Full => collect_full(&mut self.host),
        }
        self.collections += 1;
        self.check();
    }

    /// The heap holds exactly the model's objects, in the model's generations.
    fn check(&mut self) {
        let mut cells: HashMap<usize, Cell> = HashMap::new();
        for_each_cell(&mut |c| {
            assert!(cells.insert(c.header as usize, c).is_none());
        });
        let mut old = 0;
        let mut inside = 0;
        for (id, o) in &self.objs {
            for &(i, ch) in &o.refs {
                assert_eq!(
                    read(o.addr, i),
                    self.objs[&ch].addr,
                    "slot {i} of object {id}"
                );
            }
            if o.outside {
                continue;
            }
            inside += 1;
            let c = cells
                .get(&o.addr)
                .unwrap_or_else(|| panic!("live object {id} at {:#x} was freed", o.addr));
            assert_eq!(c.generation, o.generation, "object {id} at {:#x}", o.addr);
            assert_eq!(
                (c.bytes, c.finalize, c.large),
                (o.extent, o.finalize, o.total > MAX_SMALL_BYTES)
            );
            assert_eq!(
                (id_of(o.addr), total_of(o.addr)),
                (*id, o.total),
                "object {id} was overwritten"
            );
            assert_eq!(
                flags(o.addr) & TENURED != 0,
                o.generation == Gen::Old,
                "TENURED of {id}"
            );
            assert_eq!(is_old(o.addr as *mut u8), o.generation == Gen::Old);
            assert_eq!(is_young_cell(o.addr), o.generation != Gen::Old);
            let inner = o.addr + (*id as usize * 7919) % o.total;
            assert_eq!(cell_of(inner).map(|c| c.header as usize), Some(o.addr));
            if o.generation == Gen::Old {
                old += o.counted;
            }
        }
        assert_eq!(cells.len(), inside, "the heap holds cells the model freed");
        assert_eq!(old_bytes(), old);
        assert_eq!(young_bytes_since_gc(), 0);
        let seen: HashSet<u64> = self.host.finalized.iter().copied().collect();
        assert_eq!(
            seen.len(),
            self.host.finalized.len(),
            "a finalize hook ran twice"
        );
        assert_eq!(
            seen, self.dead_finalizable,
            "finalize hooks do not match the dead cells"
        );
    }

    fn run(&mut self, steps: usize) {
        for step in 0..steps {
            match self.rng.below(100) {
                0..45 => {
                    let id = self.alloc();
                    self.roots.push(id);
                }
                45..62 => self.store(),
                62..67 => self.store_null(),
                67..92 => {
                    if !self.roots.is_empty() {
                        let k = self.rng.below(self.roots.len());
                        self.roots.swap_remove(k);
                    }
                }
                92..99 => self.collect(Kind::Young),
                _ => self.collect(Kind::Full),
            }
            while self.roots.len() > 150 {
                let k = self.rng.below(self.roots.len());
                self.roots.swap_remove(k);
            }
            if step % 512 == 511 {
                self.sync_host();
                check_now(&mut self.host);
            }
        }
    }

    /// Drop everything: the heap must end with no cell and no mapped region.
    fn finish(mut self) -> (usize, usize) {
        self.roots.clear();
        for id in self.outside.clone() {
            for (i, _) in std::mem::take(&mut self.objs.get_mut(&id).unwrap().refs) {
                store(self.objs[&id].addr, i, 0);
            }
        }
        self.collect(Kind::Full);
        assert_eq!(self.objs.len(), self.outside.len());
        assert_eq!((committed_bytes(), old_bytes(), remset_len()), (0, 0, 0));
        thread_exit();
        (self.collections, self.promoted)
    }
}

fn model(seeds: std::ops::Range<u64>, gaps_first: bool) {
    for seed in seeds {
        let mut m = Model::new(seed);
        set_gaps_first(gaps_first);
        m.run(6000);
        let (collections, promoted) = m.finish();
        assert!(
            collections > 200 && promoted > 100,
            "seed {seed}: {collections} collections, {promoted} promoted"
        );
    }
}

#[test]
fn model_free_pages_first() {
    model(1..7, false);
}

#[test]
fn model_gaps_first() {
    model(11..17, true);
}

// ---------------------------------------------------------------------------
// Targeted tests

#[test]
fn class_table_and_page_geometry() {
    let of = |bytes: usize| GEOM[class_of(bytes) as usize];
    assert_eq!(
        (of(16).hdr_words as usize * 8, of(16).nslots, of(16).bw),
        (136, 247, 4)
    );
    assert_eq!(
        (of(32).hdr_words as usize * 8, of(32).nslots, of(32).bw),
        (72, 125, 2)
    );
    assert_eq!(
        (of(256).hdr_words as usize * 8, of(256).nslots, of(256).bw),
        (40, 15, 1)
    );
    assert_eq!(STATES, 62);
    for c in 0..SMALL_CLASSES {
        let g = GEOM[c];
        let (hb, bytes, n) = (
            g.hdr_words as usize * 8,
            cell_bytes(c as u8),
            g.nslots as usize,
        );
        assert_eq!(bytes, g.words as usize * 8);
        // Four bitmap rows: mark, age, born, fmark (the full marker).
        assert!(1 + 4 * g.bw as usize <= g.hdr_words as usize && n <= g.bw as usize * 64);
        assert!(hb + n * bytes <= PAGE && hb + (n + 1) * bytes > PAGE && hb <= 136);
        // A cell never starts at offset 16, which marks a large cell.
        assert!(hb >= 32);
        let pg = page::Page(alloc_small(c as u8, false) as usize & !(PAGE - 1));
        for off in hb..hb + n * bytes {
            assert_eq!(pg.slot_of(pg.0 + off), (off - hb) / bytes);
        }
    }
    thread_exit();
}

#[test]
fn headers_have_the_documented_layout() {
    let mut h = host(&[]);
    let a = young(32, false);
    let f = young(32, true);
    let rd8 = |x: usize| unsafe { *(x as *const u8) };
    let rd16 = |x: usize| unsafe { *(x as *const u16) };
    let rd32 = |x: usize| unsafe { *(x as *const u32) };
    let rd64 = |x: usize| unsafe { *(x as *const u64) };
    let region = a & !(REGION - 1);
    let (pa, pf) = (a & !(PAGE - 1), f & !(PAGE - 1));
    // Small page: u16 cell words, u8 class, u8 flags, u16 nslots, u8 header words, u8 scan.
    assert_eq!(
        (
            rd16(pa),
            rd8(pa + 2),
            rd8(pa + 3),
            rd16(pa + 4),
            rd8(pa + 6),
            rd8(pa + 7)
        ),
        (4, 2, 0, 125, 9, 125)
    );
    assert_eq!(rd8(pf + 3), 1);
    assert_eq!((a - pa, f - pf), (72, 72));
    // Region header.
    assert_eq!(rd64(region) >> 48, 0x5048);
    let (ia, i_f) = ((pa - region) / PAGE, (pf - region) / PAGE);
    assert_eq!(
        (rd8(region + 8), rd8(region + 8 + ia), rd8(region + 8 + i_f)),
        (4, 1, 1)
    );
    let bit = |map: usize, p: usize| rd64(region + map + 8 * (p / 64)) >> (p % 64) & 1;
    assert_eq!(
        (bit(1544, ia), bit(1544, i_f), bit(1736, ia), bit(1736, i_f)),
        (1, 1, 0, 1)
    );
    assert_eq!(
        (
            rd32(region + 1800),
            rd32(region + 1804),
            rd32(region + 1808)
        ),
        (509, 2, 0)
    );
    // Large run: {npages u32, state u8}, cell at +16; tails name the head page.
    let l = young(3 * PAGE, false);
    let run = l - 16;
    let il = (run - region) / PAGE;
    assert_eq!((run % PAGE, rd32(run), rd8(run + 4)), (0, 4, 4));
    assert_eq!((rd8(region + 8 + il), rd8(region + 8 + il + 3)), (2, 3));
    assert_eq!(
        (
            rd16(region + 520 + 2 * (il + 1)) as usize,
            rd16(region + 520 + 2 * (il + 3)) as usize
        ),
        (il, il)
    );
    assert_eq!((rd32(region + 1800), rd32(region + 1808)), (505, 4));
    // Survivor bit (1608) after one collection, dirty bit (second word of the
    // run header) after a store into an old run.
    h.roots = vec![a, l];
    collect_young(&mut h);
    assert_eq!((bit(1608, ia), bit(1544, ia), rd8(run + 4)), (1, 0, 2));
    collect_young(&mut h);
    assert_eq!(
        (bit(1608, ia), rd8(run + 4), rd64(pa + 8), rd64(pa + 8 + 16)),
        (0, 3, 1, 1)
    );
    let c = young(32, false);
    store(l, PAGE / 8, c);
    assert_eq!(rd64(run + 8), 1 << 1);
    thread_exit();
}

#[test]
fn cells_age_new_survivor_old() {
    let (a, b, dead) = (young(40, false), young(40, false), young(40, false));
    let mut h = host(&[a, b]);
    assert_eq!(generation_of(a), Some(Gen::New));
    collect_young(&mut h);
    assert_eq!(
        (generation_of(a), generation_of(b), generation_of(dead)),
        (Some(Gen::Survivor), Some(Gen::Survivor), None)
    );
    assert!(!is_old(a as *mut u8) && old_bytes() == 0);
    h.roots = vec![a];
    collect_young(&mut h);
    assert_eq!((generation_of(a), generation_of(b)), (Some(Gen::Old), None));
    assert!(is_old(a as *mut u8) && old_bytes() == 40);
    // An old cell is not freed by a young collection, only by a full one.
    h.roots.clear();
    collect_young(&mut h);
    assert_eq!(generation_of(a), Some(Gen::Old));
    collect_full(&mut h);
    assert_eq!(
        (generation_of(a), committed_bytes(), old_bytes()),
        (None, 0, 0)
    );
    // A full collection makes every reached cell old at once.
    let n = young(40, false);
    h.roots = vec![n];
    collect_full(&mut h);
    assert_eq!(
        (
            generation_of(n),
            is_old(n as *mut u8),
            old_bytes_after_full()
        ),
        (Some(Gen::Old), true, 40)
    );
    thread_exit();
}

fn refill_stays_off_live_cells(gaps_first: bool) {
    let mut h = host(&[]);
    set_gaps_first(gaps_first);
    let per_page = GEOM[class_of(48) as usize].nslots as usize;
    let mut live: HashSet<usize> = HashSet::new();
    let mut pages: HashSet<usize> = HashSet::new();
    for round in 0..4 {
        let mut reused = 0;
        for i in 0..3 * per_page {
            let c = young(48, false);
            assert!(
                !live.contains(&c),
                "round {round}: allocation on live cell {c:#x}"
            );
            reused += pages.contains(&(c & !(PAGE - 1))) as usize;
            // Keep a scattered third: single cells, pairs and longer gaps between them.
            if i % 3 == round % 3 || i % 17 == 0 {
                h.roots.push(c);
                live.insert(c);
            }
        }
        if gaps_first && round > 0 {
            assert!(
                reused > per_page,
                "round {round}: gaps in used pages were not refilled"
            );
        }
        check_now(&mut h);
        collect_young(&mut h);
        pages = live.iter().map(|c| c & !(PAGE - 1)).collect();
        for &c in &live {
            assert!(generation_of(c).is_some() && id_of(c) != 0 && total_of(c) == 48);
        }
    }
    thread_exit();
}

#[test]
fn refill_stays_off_live_cells_gaps_first() {
    refill_stays_off_live_cells(true);
}

#[test]
fn refill_stays_off_live_cells_free_pages_first() {
    refill_stays_off_live_cells(false);
}

#[test]
fn old_parent_keeps_its_young_child() {
    let p = young(64, false);
    let mut h = host(&[p]);
    collect_young(&mut h);
    collect_young(&mut h);
    assert_eq!(generation_of(p), Some(Gen::Old));
    let c = young(64, false);
    store(p, 0, c);
    assert!(remembered(p) && remset_len() == 1);
    store(p, 1, c);
    assert_eq!(remset_len(), 1);
    collect_young(&mut h);
    // The child is a survivor, so the parent stays remembered.
    assert_eq!(
        (generation_of(c), remembered(p), remset_len()),
        (Some(Gen::Survivor), true, 1)
    );
    collect_young(&mut h);
    assert_eq!(
        (generation_of(c), remembered(p), remset_len()),
        (Some(Gen::Old), false, 0)
    );
    // A parent whose young child was overwritten leaves the list at the next collection.
    let c2 = young(64, false);
    store(p, 2, c2);
    store(p, 2, 0);
    assert_eq!(remset_len(), 1);
    collect_young(&mut h);
    assert_eq!(
        (generation_of(c2), remembered(p), remset_len()),
        (None, false, 0)
    );
    // A store of an old child or into a young parent records nothing.
    let y = young(64, false);
    h.roots.push(y);
    store(p, 3, c);
    store(y, 0, young(64, false));
    assert_eq!(remset_len(), 0);
    thread_exit();
}

#[test]
fn promotion_repairs_parents_of_young_children() {
    let s = young(64, false);
    let mut h = host(&[s]);
    collect_young(&mut h);
    let n = young(64, false);
    store(s, 0, n);
    assert_eq!((generation_of(s), remset_len()), (Some(Gen::Survivor), 0));
    // `s` becomes old while `n` is only a survivor: `s` must be remembered now,
    // because the next collection stops at `s` without scanning it.
    collect_young(&mut h);
    assert_eq!(
        (generation_of(s), generation_of(n)),
        (Some(Gen::Old), Some(Gen::Survivor))
    );
    assert!(remembered(s) && remset_len() == 1);
    collect_young(&mut h);
    assert_eq!(
        (generation_of(n), id_of(n) != 0, remset_len()),
        (Some(Gen::Old), true, 0)
    );
    // The same through a large parent: only the page of the slot is dirty.
    let big = young(6 * PAGE, false);
    h.roots = vec![big];
    collect_young(&mut h);
    let k = young(64, false);
    store(big, 2 * PAGE / 8, k);
    collect_young(&mut h);
    assert_eq!(
        (generation_of(big), generation_of(k), remset_len()),
        (Some(Gen::Old), Some(Gen::Survivor), 1)
    );
    h.ranges.clear();
    collect_young(&mut h);
    let page = slot(big, 2 * PAGE / 8) & !(PAGE - 1);
    assert_eq!(h.ranges, vec![(big, page, page + PAGE)]);
    assert_eq!((generation_of(k), remset_len()), (Some(Gen::Old), 0));
    thread_exit();
}

#[test]
fn large_parents_are_rescanned_by_dirty_page() {
    let big = born_old(10 * PAGE - 16, false);
    let run = big - 16;
    let mut h = host(&[big]);
    let (c0, c3) = (young(64, false), young(64, false));
    store(big, 5, c0);
    store(big, 3 * PAGE / 8 + 1, c3);
    store(big, 3 * PAGE / 8 + 2, c3);
    assert_eq!(remset_len(), 1);
    for expected in [Gen::Survivor, Gen::Old] {
        h.ranges.clear();
        collect_young(&mut h);
        assert_eq!(
            h.ranges,
            vec![
                (big, run, run + PAGE),
                (big, run + 3 * PAGE, run + 4 * PAGE)
            ]
        );
        assert_eq!(
            (generation_of(c0), generation_of(c3)),
            (Some(expected), Some(expected))
        );
    }
    assert_eq!(remset_len(), 0);
    h.ranges.clear();
    collect_young(&mut h);
    assert!(h.ranges.is_empty());
    // A run that spans regions: a store past the first 2 MiB.
    let huge = born_old(3 * REGION, false);
    h.roots.push(huge);
    let far = (2 * REGION + 5 * PAGE) / 8;
    let c = young(64, false);
    store(huge, far, c);
    h.ranges.clear();
    collect_young(&mut h);
    let page = slot(huge, far) & !(PAGE - 1);
    assert!(
        h.ranges
            .iter()
            .any(|&(p, lo, hi)| p == huge && lo <= page && page < hi)
    );
    assert_eq!(h.ranges, vec![(huge, page, page + PAGE)]);
    assert_eq!(
        (
            generation_of(c),
            cell_of(slot(huge, far)).map(|x| x.header as usize)
        ),
        (Some(Gen::Survivor), Some(huge))
    );
    collect_young(&mut h);
    assert_eq!((generation_of(c), remset_len()), (Some(Gen::Old), 0));
    h.roots.clear();
    collect_full(&mut h);
    assert_eq!(committed_bytes(), 0);
    thread_exit();
}

/// The slot of `c` that is the first one in page `page` of its run.
fn first_slot(c: usize, page: usize) -> usize {
    ((c - 16 + page * PAGE).max(slot(c, 0)) - slot(c, 0)).div_ceil(8)
}
/// The pages of the ranges asked for since the last call.
fn pages_scanned(h: &mut TestHost, c: usize) -> Vec<usize> {
    std::mem::take(&mut h.ranges)
        .into_iter()
        .filter(|&(p, ..)| p == c)
        .flat_map(|(_, lo, hi)| (lo..hi).step_by(PAGE).map(move |a| (a - (c - 16)) / PAGE))
        .collect()
}

#[test]
fn a_dirty_page_stands_for_one_page_of_a_run_of_many_regions() {
    let big = born_old(5 * REGION, false);
    let mut h = host(&[big]);
    // The same page number in every region, the last page of a word of bits,
    // the first of the next, and the last page that has a slot.
    let n = REGION / PAGE;
    let last = (slot(big, slots(total_of(big)) - 1) - (big - 16)) / PAGE;
    let pages = [3, 63, 64, n + 3, 2 * n + 3, 3 * n + 3, 4 * n + 3, last];
    let children = pages.map(|page| {
        let c = young(64, false);
        store(big, first_slot(big, page), c);
        c
    });
    for expected in [Gen::Survivor, Gen::Old] {
        collect_young(&mut h);
        assert_eq!(pages_scanned(&mut h, big), pages);
        for c in children {
            assert_eq!(generation_of(c), Some(expected));
        }
        check_now(&mut h);
    }
    collect_young(&mut h);
    assert!(h.ranges.is_empty() && remset_len() == 0);
    // An element replaced by a young cell: its page alone, and the old child
    // of the slot is not held by the young collection.
    let c = young(64, false);
    store(big, first_slot(big, 2 * n + 3), c);
    collect_young(&mut h);
    assert_eq!(pages_scanned(&mut h, big), [2 * n + 3]);
    assert_eq!(generation_of(c), Some(Gen::Survivor));
    // A slot overwritten by a scalar leaves nothing to keep the run listed.
    unsafe { *(slot(big, first_slot(big, 2 * n + 3)) as *mut usize) = 0 };
    collect_young(&mut h);
    assert_eq!((generation_of(c), remset_len()), (None, 0));
    // A store whose slot is not known: every page.
    let c = young(64, false);
    unsafe { *(slot(big, first_slot(big, n + 9)) as *mut usize) = c };
    remember_all(big as *mut u8);
    h.ranges.clear();
    collect_young(&mut h);
    let run = large::run_pages(big - 16);
    assert_eq!(pages_scanned(&mut h, big), (0..run).collect::<Vec<_>>());
    assert_eq!(generation_of(c), Some(Gen::Survivor));
    thread_exit();
}

#[test]
fn a_young_run_that_becomes_old_lists_the_pages_of_its_young_children() {
    let big = young(3 * REGION, false);
    let mut h = host(&[big]);
    collect_young(&mut h);
    let n = REGION / PAGE;
    // Stores into a young parent are not recorded.
    let children = [1, n + 1, 2 * n + 1].map(|page| {
        let c = young(64, false);
        store(big, first_slot(big, page), c);
        c
    });
    assert_eq!(remset_len(), 0);
    collect_young(&mut h);
    assert_eq!((generation_of(big), remset_len()), (Some(Gen::Old), 1));
    h.ranges.clear();
    check_now(&mut h);
    collect_young(&mut h);
    assert_eq!(pages_scanned(&mut h, big), [1, n + 1, 2 * n + 1]);
    for c in children {
        assert_eq!(generation_of(c), Some(Gen::Old));
    }
    thread_exit();
}

#[test]
fn a_run_that_grows_with_dirty_pages_keeps_its_children() {
    // Growth copies the slots into a larger run: young, or old from birth.
    for old_copy in [false, true] {
        let from = born_old(REGION + 7 * PAGE, false);
        let mut h = host(&[from]);
        let pages = [2, 300, 515];
        let children = pages.map(|page| {
            let c = young(64, false);
            store(from, first_slot(from, page), c);
            c
        });
        collect_young(&mut h);
        let to = if old_copy {
            born_old(2 * REGION, false)
        } else {
            young(2 * REGION, false)
        };
        for i in 0..slots(total_of(from)) {
            if read(from, i) != 0 {
                store(to, i, read(from, i));
            }
        }
        h.roots = vec![to];
        for _ in 0..2 {
            check_now(&mut h);
            collect_young(&mut h);
        }
        for (page, c) in pages.into_iter().zip(children) {
            assert_eq!(read(to, first_slot(to, page)), c);
            assert_eq!(generation_of(c), Some(Gen::Old));
        }
        collect_full(&mut h);
        assert_eq!(generation_of(from), None);
        assert_eq!(generation_of(to), Some(Gen::Old));
        thread_exit();
    }
}

/// The dirty bits of a run lie outside its cell, for every size around the
/// two forms (`large::dirty_words`).
#[test]
fn dirty_bits_never_overlap_the_cell() {
    for pages in [1, 2, 63, 64, 65, 127, 128, 129, 1024, 1025] {
        for less in [0, 8, 16, 24, 32, 40] {
            let total = pages * PAGE - less;
            let c = born_old(total, false);
            let run = c - 16;
            let (words, count) = large::dirty_words(run);
            let (lo, n) = (words as usize, large::run_pages(run));
            assert!(count * 64 >= n && lo + count * 8 <= run + n * PAGE);
            assert!(lo + count * 8 <= c && lo >= run + 8 || lo >= c + total);
            unsafe { std::ptr::write_bytes(slot(c, 0) as *mut u8, 0xff, total - 16) };
            for p in 0..n {
                assert!(!remset::is_dirty(run, p), "{total}: page {p}");
            }
            remember_all(c as *mut u8);
            for p in 0..n {
                assert!(remset::is_dirty(run, p), "{total}: page {p}");
            }
            assert_eq!(read(c, slots(total) - 1), usize::MAX);
            unsafe { std::ptr::write_bytes(slot(c, 0) as *mut u8, 0, total - 16) };
        }
    }
    thread_exit();
}

/// A store that lists the run and leaves its page clean is an error of the
/// verifier, whatever other pages are dirty.
#[test]
#[should_panic(expected = "is not dirty")]
fn the_verifier_reports_a_young_child_in_a_clean_page() {
    let big = born_old(3 * REGION, false);
    let mut h = host(&[big]);
    let c = young(64, false);
    store(big, first_slot(big, 5), c);
    set_sabotage_dirty(true);
    store(big, first_slot(big, REGION / PAGE + 5), c);
    set_sabotage_dirty(false);
    verify(When::Mutator, Some(&mut h));
}

#[test]
fn finalize_hooks_run_once_for_dead_cells() {
    let dead_new = young(48, true);
    let dead_survivor = young(48, true);
    let dead_old = young(48, true);
    let live = young(48, true);
    let dead_large = young(5 * PAGE, true);
    let dead_old_large = young(5 * PAGE, true);
    let plain = young(48, false);
    let (i_new, i_survivor, i_old, i_large, i_old_large) = (
        id_of(dead_new),
        id_of(dead_survivor),
        id_of(dead_old),
        id_of(dead_large),
        id_of(dead_old_large),
    );
    let _ = plain;
    let mut h = host(&[dead_survivor, dead_old, live, dead_old_large]);
    let seen = |h: &TestHost| h.finalized.iter().copied().collect::<HashSet<u64>>();
    collect_young(&mut h);
    assert_eq!(seen(&h), HashSet::from([i_new, i_large]));
    h.roots = vec![dead_old, live, dead_old_large];
    collect_young(&mut h);
    assert_eq!(seen(&h), HashSet::from([i_new, i_large, i_survivor]));
    // Old cells die only in a full collection; young ones in between do not repeat a hook.
    h.roots = vec![live];
    collect_young(&mut h);
    collect_young(&mut h);
    assert_eq!(h.finalized.len(), 3);
    collect_full(&mut h);
    assert_eq!(
        seen(&h),
        HashSet::from([i_new, i_large, i_survivor, i_old, i_old_large])
    );
    collect_full(&mut h);
    collect_young(&mut h);
    assert_eq!(h.finalized.len(), 5);
    assert_eq!(generation_of(live), Some(Gen::Old));
    // The freed cells are handed out again with a zero header word.
    set_gaps_first(true);
    for _ in 0..200 {
        let c = alloc_small(class_of(48), true) as usize;
        assert_eq!(unsafe { *(c as *const u64) }, 0);
        init_obj(c, 48, ARENA, fresh_id());
    }
    h.roots.clear();
    collect_full(&mut h);
    assert_eq!((h.finalized.len(), committed_bytes()), (206, 0));
    thread_exit();
}

#[test]
fn large_runs_return_their_pages() {
    let mut h = host(&[]);
    let a = young(10 * PAGE - 16, false);
    let b = young(100 * PAGE - 16, false);
    let c = young(600 * PAGE, false);
    assert_eq!(committed_bytes(), REGION + 2 * REGION);
    // A run above 64 pages has room for its dirty bits behind the cell.
    for (x, pages) in [(a, 10), (b, 101), (c, 601)] {
        let cell = cell_of(x + pages * PAGE - 17).unwrap();
        assert_eq!(
            (
                cell.header as usize,
                cell.bytes,
                cell.large,
                cell.generation
            ),
            (x, pages * PAGE - 16, true, Gen::New)
        );
        assert!(is_cell_start(x) && !is_cell_start(x + 8) && cell_of(x - 8).is_none());
    }
    // First fit: a smaller run goes into the hole of the freed one.
    h.roots = vec![b];
    collect_young(&mut h);
    assert_eq!(committed_bytes(), REGION);
    let d = young(8 * PAGE - 16, false);
    assert_eq!(d, a);
    let e = young(3 * PAGE - 16, false);
    assert!(e > b && cell_of(a + 9 * PAGE).is_none());
    // A second collection: the kept run is old, with TENURED.
    collect_young(&mut h);
    assert_eq!(
        (generation_of(b), is_old(b as *mut u8), old_bytes()),
        (Some(Gen::Old), true, 101 * PAGE)
    );
    h.roots.clear();
    collect_young(&mut h);
    assert_eq!(committed_bytes(), REGION);
    collect_full(&mut h);
    assert_eq!(committed_bytes(), 0);
    thread_exit();
}

#[test]
fn queries_tell_cells_from_free_space() {
    let mut h = host(&[]);
    let a = young(48, false);
    let page = a & !(PAGE - 1);
    let region = a & !(REGION - 1);
    let g = GEOM[class_of(48) as usize];
    let first = page + g.hdr_words as usize * 8;
    assert!(contains(a) && contains(region) && !contains(&h as *const _ as usize) && !contains(0));
    // Open run: the bumped cell is a cell, the slot after it is not yet.
    assert!(
        is_cell_start(a) && !is_cell_start(a + 8) && cell_of(a + 47).unwrap().header as usize == a
    );
    assert!(cell_of(a + 48).is_none() && !is_young_cell(a + 48) && is_young_cell(a + 40));
    retire_all();
    assert!(is_cell_start(a) && cell_of(a + 48).is_none());
    // Page header, region header, free pages and the unused tail of a page hold no cell.
    assert!(
        cell_of(page).is_none() && cell_of(first - 1).is_none() && cell_of(region + 100).is_none()
    );
    assert!(cell_of(page + PAGE).is_none());
    let tail = first + g.nslots as usize * 48;
    assert!(tail < page + PAGE && cell_of(tail).is_none() && cell_of(page + PAGE - 1).is_none());
    h.roots = vec![a];
    collect_young(&mut h);
    assert!(is_young_cell(a) && !is_old(a as *mut u8));
    collect_young(&mut h);
    assert!(!is_young_cell(a) && is_old(a as *mut u8) && is_cell_start(a));
    let mut n = 0;
    for_each_cell(&mut |c| {
        n += 1;
        assert_eq!(
            (c.header as usize, c.bytes, c.generation),
            (a, 48, Gen::Old)
        );
    });
    assert_eq!(n, 1);
    thread_exit();
}

#[test]
fn nursery_budget_stops_refills_not_allocation() {
    let mut h = host(&[]);
    set_young_budget(3 * PAGE);
    let (id, class) = (state_of(64, false), class_of(64));
    let mut n = 0;
    loop {
        let c = try_alloc_small(class, false) as usize;
        if c == 0 {
            break;
        }
        init_obj(c, 64, ARENA, fresh_id());
        n += 1;
    }
    assert!(young_due() && !refill(id) && young_bytes_since_gc() >= 3 * PAGE);
    assert!(n >= 3 * (PAGE / 64) - 6 && n <= 4 * (PAGE / 64));
    // The collecting path still allocates; other classes are refused a run too.
    assert!(
        !alloc_small(class, false).is_null() && try_alloc_small(class_of(200), false).is_null()
    );
    collect_young(&mut h);
    assert!(!young_due() && young_bytes_since_gc() == 0 && refill(id));
    assert!(!try_alloc_small(class, false).is_null());
    set_young_budget(usize::MAX);
    thread_exit();
}

#[test]
fn old_births_during_a_collection_survive_it() {
    for kind in [Kind::Young, Kind::Full] {
        let keep = young(64, false);
        let mut h = host(&[keep]);
        set_gaps_first(true);
        // Fill a page of the class the hook will allocate from, half of it live.
        for i in 0..60 {
            let c = young(64, false);
            if i % 2 == 0 {
                h.roots.push(c);
            }
        }
        young(64, true);
        h.birth = Some((64, false));
        match kind {
            Kind::Young => collect_young(&mut h),
            Kind::Full => collect_full(&mut h),
        }
        let born = h.births[0];
        assert_eq!(
            (
                h.finalized.len(),
                generation_of(born),
                is_old(born as *mut u8)
            ),
            (1, Some(Gen::Old), true)
        );
        assert!(!h.roots.contains(&born));
        for &r in &h.roots {
            assert!(generation_of(r).is_some() && r != born);
        }
        check_now(&mut h);
        h.roots.clear();
        collect_full(&mut h);
        assert_eq!((generation_of(born), committed_bytes()), (None, 0));
        thread_exit();
    }
}

/// A young collection returns only the wholly free regions the
/// next window cannot reach; the rest stay resident.
#[test]
fn only_regions_beyond_the_next_window_are_returned() {
    let mut h = host(&[]);
    for _ in 0..120_000 {
        young(64, false);
    }
    let mapped = committed_bytes();
    assert!(mapped >= 4 * REGION);
    collect_young(&mut h);
    let n = returned_regions();
    // The window took every page below the last region: the next reaches them all.
    return_surplus(0);
    assert_eq!(returned_regions(), n);
    // A window of less than one region under a limit of one region (512
    // pages): the first region has 511 free pages, so the second is kept too.
    for _ in 0..10_000 {
        young(64, false);
    }
    collect_young(&mut h);
    return_surplus(REGION);
    let regions = (mapped / REGION) as u64;
    assert_eq!(returned_regions(), n + regions - 2);
    // A returned region is not returned twice, and stays the heap's.
    return_surplus(REGION);
    assert_eq!(
        (returned_regions(), committed_bytes()),
        (n + regions - 2, mapped)
    );
    for _ in 0..120_000 {
        young(64, false);
    }
    assert_eq!(committed_bytes(), mapped);
    collect_young(&mut h);
    // That window took them all again: nothing more goes back.
    return_surplus(0);
    assert_eq!(returned_regions(), n + regions - 2);
    collect_full(&mut h);
    assert_eq!(committed_bytes(), 0);
    thread_exit();
}

/// A full collection unmaps only the empty regions the next window cannot
/// reach: a window as large as the last one maps nothing again, and after a
/// small window the regions of the large one go.
#[test]
fn a_full_unmaps_only_regions_beyond_the_next_window() {
    let mut h = host(&[]);
    let window = |cells: usize| {
        for _ in 0..cells {
            young(64, false);
        }
    };
    window(120_000);
    let mapped = committed_bytes();
    assert!(mapped >= 4 * REGION);
    let calls = |h: &Heap| (h.map_calls, h.unmap_calls);
    let before = calls(heap());
    // Shrinking and growing limits: the window that ended bounds the next.
    for limit in [REGION, 3 * REGION, 0] {
        collect_full_before(&mut h, Some(limit));
        assert_eq!(committed_bytes(), mapped);
        window(120_000);
    }
    assert_eq!(
        calls(heap()),
        before,
        "no region was unmapped or mapped again"
    );
    // The limit alone reaches as far.
    collect_full_before(&mut h, Some(mapped));
    window(10_000);
    collect_full_before(&mut h, Some(mapped));
    assert_eq!(committed_bytes(), mapped);
    // Demand drops: a window of less than one region under a limit of one
    // region (512 pages; a region has 511) reaches two regions.
    window(10_000);
    collect_full_before(&mut h, Some(REGION));
    assert_eq!(committed_bytes(), 2 * REGION);
    // No window follows.
    collect_full(&mut h);
    assert_eq!(committed_bytes(), 0);
    thread_exit();
}

#[test]
fn freed_pages_go_back_to_the_pool() {
    let mut h = host(&[]);
    for i in 0..40_000 {
        let c = young(64, i % 7 == 0);
        if i < 10_000 && i % 1000 == 0 {
            h.roots.push(c);
        }
    }
    assert!(committed_bytes() >= 2 * REGION);
    collect_young(&mut h);
    // A young collection keeps its regions mapped (their pages go back to the
    // pool, and to the system when the whole region is free); a full unmaps.
    let mapped = committed_bytes();
    assert!(mapped >= 2 * REGION);
    assert_eq!(h.finalized.len(), 40_000 / 7 + 1 - 2);
    // The next allocations reuse the lowest free pages instead of mapping more.
    let before = h.roots.iter().copied().max().unwrap();
    for _ in 0..10_000 {
        young(64, false);
    }
    assert_eq!(committed_bytes(), mapped);
    assert!(young(64, false) < before + REGION);
    h.roots.clear();
    collect_young(&mut h);
    assert_eq!(committed_bytes(), mapped);
    collect_full(&mut h);
    assert_eq!(committed_bytes(), 0);
    thread_exit();
}

#[test]
fn parents_outside_the_heap_are_remembered() {
    let e = outside(4);
    let mut h = host(&[]);
    h.outside = vec![e];
    let c = young(64, false);
    store(e, 1, c);
    assert!(remembered(e) && remset_len() == 1);
    collect_young(&mut h);
    assert_eq!(
        (generation_of(c), remembered(e)),
        (Some(Gen::Survivor), true)
    );
    collect_young(&mut h);
    assert_eq!(
        (generation_of(c), remembered(e), remset_len()),
        (Some(Gen::Old), false, 0)
    );
    // A parent that its own sweep frees is taken off the list first.
    let c2 = young(64, false);
    store(e, 2, c2);
    remset_retain(&mut |p| p as usize != e);
    assert_eq!(remset_len(), 0);
    store(e, 2, 0);
    collect_young(&mut h);
    assert_eq!(generation_of(c2), None);
    thread_exit();
}

#[test]
fn thread_exit_gives_everything_back() {
    let _ = host(&[]);
    let a = young(64, false);
    young(9 * PAGE, false);
    young(3 * REGION, false);
    assert_eq!(committed_bytes(), 5 * REGION);
    thread_exit();
    assert_eq!(
        (committed_bytes(), young_bytes_since_gc(), contains(a)),
        (0, 0, false)
    );
    let b = young(64, false);
    assert!(is_cell_start(b) && committed_bytes() == REGION);
    thread_exit();
}

/// The birth rule: a cell born by a finalize hook while a collection
/// runs (small and large, with and without a hook of its own) is kept by that
/// collection's pass, then lives and dies like any other cell.
fn births_in_a_collection(kind: Kind) -> (TestHost, Vec<usize>) {
    let keep = young(64, false);
    let mut h = host(&[keep]);
    for _ in 0..300 {
        young(64, false);
    }
    young(64, true);
    h.fresh = vec![(64, false), (64, true), (3 * PAGE, false), (3 * PAGE, true)];
    match kind {
        Kind::Young => collect_young(&mut h),
        Kind::Full => collect_full(&mut h),
    }
    let born = h.births.clone();
    (h, born)
}

#[test]
fn births_during_a_collection_are_kept_by_its_pass() {
    for kind in [Kind::Young, Kind::Full] {
        let (mut h, born) = births_in_a_collection(kind);
        assert_eq!((h.finalized.len(), born.len()), (1, 4));
        let want = if kind == Kind::Young {
            Gen::Survivor
        } else {
            Gen::Old
        };
        for &b in &born {
            assert_eq!(
                generation_of(b),
                Some(want),
                "{kind:?}: cell born in the collection"
            );
            assert_eq!(is_old(b as *mut u8), kind == Kind::Full);
            assert!(total_of(b) == 64 || total_of(b) == 3 * PAGE);
        }
        h.roots.extend(&born);
        check_now(&mut h);
        collect_young(&mut h);
        for &b in &born {
            assert_eq!(generation_of(b), Some(Gen::Old));
        }
        h.roots.clear();
        collect_full(&mut h);
        for &b in &born {
            assert_eq!(generation_of(b), None);
        }
        assert_eq!((h.finalized.len(), committed_bytes()), (3, 0));
        thread_exit();
    }
}

/// Without the rule the pass frees those cells (the tests' own assertions,
/// verifier off: check (g) would stop the collection first).
#[test]
fn sabotaged_birth_rule_frees_the_cells_born_in_a_collection() {
    for kind in [Kind::Young, Kind::Full] {
        set_sabotage_births(true);
        let keep = young(64, false);
        let mut h = host(&[keep]);
        set_verify(false);
        young(64, true);
        h.fresh = vec![(64, false), (3 * PAGE, false)];
        match kind {
            Kind::Young => collect_young(&mut h),
            Kind::Full => collect_full(&mut h),
        }
        for &b in &h.births {
            assert_eq!(generation_of(b), None, "{kind:?}: freed without the rule");
        }
        set_sabotage_births(false);
        thread_exit();
    }
}

// ---------------------------------------------------------------------------
// The conservative scan (`pheap::scan`, rules NP-2..NP-4).
//
// Each test holds ONE word made from a cell's address across a collection, in
// r12 or in a stack slot of a naked trampoline, and nowhere else: the test
// only ever has the address xor-ed with `MASK` (the trampoline undoes it), and
// the dead stack below the test is overwritten before the call. The control
// of every test collects without the word and expects the cell freed, so a
// stray copy of the address anywhere in the scanned range fails the test.
// `PHEAP_SABOTAGE=noregs|noheader|nobias|noend` must each fail a test here.
// ---------------------------------------------------------------------------
// The x86-64 trampolines are written for the SysV convention; Windows x64 has
// `capture_tests`.
#[cfg(any(all(target_arch = "x86_64", not(windows)), target_arch = "aarch64"))]
mod scan_tests {
    use super::*;
    use crate::pheap::scan::{self, Form, ScanOrigin};

    const MASK: usize = 0xA5A5_0000_0000_0000;
    const FLOOR: usize = perry_abi::RECEIVER_HANDLE_FLOOR;

    type Body = extern "C" fn(usize, *const ScanOrigin);

    /// r12 = `(disguised ^ mask) + delta` across `body(arg, origin)`. The scan
    /// origin is captured here, so the word is in the captured r12 and in no
    /// scanned stack word (the r12 pushed here is the caller's).
    #[cfg(target_arch = "x86_64")]
    #[unsafe(naked)]
    extern "C" fn hold_in_r12(disguised: usize, mask: usize, body: Body, arg: usize, delta: usize) {
        core::arch::naked_asm!(
            "push r12",
            "sub rsp, 64",
            "xor rdi, rsi",
            "add rdi, r8",
            "mov r12, rdi",
            "mov qword ptr [rsp], rsp",
            "mov qword ptr [rsp + 8], rbx",
            "mov qword ptr [rsp + 16], rbp",
            "mov qword ptr [rsp + 24], r12",
            "mov qword ptr [rsp + 32], r13",
            "mov qword ptr [rsp + 40], r14",
            "mov qword ptr [rsp + 48], r15",
            "mov rdi, rcx",
            "mov rsi, rsp",
            "call rdx",
            "xor r12d, r12d",
            "add rsp, 64",
            "pop r12",
            "ret",
        )
    }

    /// The word in a stack slot of this frame (above the origin record), in no register.
    #[cfg(target_arch = "x86_64")]
    #[unsafe(naked)]
    extern "C" fn hold_in_slot(
        disguised: usize,
        mask: usize,
        body: Body,
        arg: usize,
        delta: usize,
    ) {
        core::arch::naked_asm!(
            "sub rsp, 88",
            "xor rdi, rsi",
            "add rdi, r8",
            "mov qword ptr [rsp + 64], rdi",
            "mov qword ptr [rsp], rsp",
            "mov qword ptr [rsp + 8], rbx",
            "mov qword ptr [rsp + 16], rbp",
            "mov qword ptr [rsp + 24], r12",
            "mov qword ptr [rsp + 32], r13",
            "mov qword ptr [rsp + 40], r14",
            "mov qword ptr [rsp + 48], r15",
            "mov rdi, rcx",
            "mov rsi, rsp",
            "call rdx",
            "mov qword ptr [rsp + 64], 0",
            "add rsp, 88",
            "ret",
        )
    }

    /// The word in r12, no origin: `body` captures its own with `scan_origin!`,
    /// as the collector's entries do.
    #[cfg(target_arch = "x86_64")]
    #[unsafe(naked)]
    extern "C" fn hold_in_r12_plain(
        disguised: usize,
        mask: usize,
        body: Body,
        arg: usize,
        delta: usize,
    ) {
        core::arch::naked_asm!(
            "push r12",
            "xor rdi, rsi",
            "add rdi, r8",
            "mov r12, rdi",
            "mov rdi, rcx",
            "xor esi, esi",
            "call rdx",
            "xor r12d, r12d",
            "pop r12",
            "ret",
        )
    }

    /// The word in a stack slot of this frame, in no register; no origin (`body` or a caller captures one).
    #[cfg(target_arch = "x86_64")]
    #[unsafe(naked)]
    extern "C" fn hold_in_slot_plain(
        disguised: usize,
        mask: usize,
        body: Body,
        arg: usize,
        delta: usize,
    ) {
        core::arch::naked_asm!(
            "sub rsp, 24",
            "xor rdi, rsi",
            "add rdi, r8",
            "mov qword ptr [rsp + 8], rdi",
            "mov rdi, rcx",
            "xor esi, esi",
            "call rdx",
            "mov qword ptr [rsp + 8], 0",
            "add rsp, 24",
            "ret",
        )
    }

    // AArch64 forms: the general register is x19, the record is 160 bytes
    // (sp, x19..x28, x29, d8..d15), and the link register is saved by hand.
    #[cfg(target_arch = "aarch64")]
    #[unsafe(naked)]
    extern "C" fn hold_in_r12(disguised: usize, mask: usize, body: Body, arg: usize, delta: usize) {
        core::arch::naked_asm!(
            "sub sp, sp, #176",
            "stp x19, x30, [sp, #160]",
            "eor x0, x0, x1",
            "add x19, x0, x4",
            "mov x9, sp",
            "str x9, [sp]",
            "stp x19, x20, [sp, #8]",
            "stp x21, x22, [sp, #24]",
            "stp x23, x24, [sp, #40]",
            "stp x25, x26, [sp, #56]",
            "stp x27, x28, [sp, #72]",
            "str x29, [sp, #88]",
            "stp d8, d9, [sp, #96]",
            "stp d10, d11, [sp, #112]",
            "stp d12, d13, [sp, #128]",
            "stp d14, d15, [sp, #144]",
            "mov x0, x3",
            "mov x1, sp",
            "blr x2",
            "mov x19, xzr",
            "ldp x19, x30, [sp, #160]",
            "add sp, sp, #176",
            "ret",
        )
    }

    #[cfg(target_arch = "aarch64")]
    #[unsafe(naked)]
    extern "C" fn hold_in_slot(
        disguised: usize,
        mask: usize,
        body: Body,
        arg: usize,
        delta: usize,
    ) {
        core::arch::naked_asm!(
            "sub sp, sp, #192",
            "str x30, [sp, #176]",
            "eor x0, x0, x1",
            "add x0, x0, x4",
            "str x0, [sp, #160]",
            "mov x9, sp",
            "str x9, [sp]",
            "stp x19, x20, [sp, #8]",
            "stp x21, x22, [sp, #24]",
            "stp x23, x24, [sp, #40]",
            "stp x25, x26, [sp, #56]",
            "stp x27, x28, [sp, #72]",
            "str x29, [sp, #88]",
            "stp d8, d9, [sp, #96]",
            "stp d10, d11, [sp, #112]",
            "stp d12, d13, [sp, #128]",
            "stp d14, d15, [sp, #144]",
            "mov x0, x3",
            "mov x1, sp",
            "blr x2",
            "str xzr, [sp, #160]",
            "ldr x30, [sp, #176]",
            "add sp, sp, #192",
            "ret",
        )
    }

    #[cfg(target_arch = "aarch64")]
    #[unsafe(naked)]
    extern "C" fn hold_in_r12_plain(
        disguised: usize,
        mask: usize,
        body: Body,
        arg: usize,
        delta: usize,
    ) {
        core::arch::naked_asm!(
            "stp x19, x30, [sp, #-16]!",
            "eor x0, x0, x1",
            "add x19, x0, x4",
            "mov x0, x3",
            "mov x1, xzr",
            "blr x2",
            "mov x19, xzr",
            "ldp x19, x30, [sp], #16",
            "ret",
        )
    }

    #[cfg(target_arch = "aarch64")]
    #[unsafe(naked)]
    extern "C" fn hold_in_slot_plain(
        disguised: usize,
        mask: usize,
        body: Body,
        arg: usize,
        delta: usize,
    ) {
        core::arch::naked_asm!(
            "sub sp, sp, #32",
            "str x30, [sp, #16]",
            "eor x0, x0, x1",
            "add x0, x0, x4",
            "str x0, [sp, #8]",
            "mov x0, x3",
            "mov x1, xzr",
            "blr x2",
            "str xzr, [sp, #8]",
            "ldr x30, [sp, #16]",
            "add sp, sp, #32",
            "ret",
        )
    }

    /// The word in d8 (a callee-saved FP register: where compiled code keeps
    /// a NaN-boxed `double` across a call) and nowhere else; `body` captures
    /// its own origin. The d8 saved here is the caller's.
    #[cfg(target_arch = "aarch64")]
    #[unsafe(naked)]
    extern "C" fn hold_in_d8_plain(
        disguised: usize,
        mask: usize,
        body: Body,
        arg: usize,
        delta: usize,
    ) {
        core::arch::naked_asm!(
            "sub sp, sp, #32",
            "str x30, [sp, #16]",
            "str d8, [sp, #8]",
            "eor x0, x0, x1",
            "add x0, x0, x4",
            "fmov d8, x0",
            "mov x0, x3",
            "mov x1, xzr",
            "blr x2",
            "ldr d8, [sp, #8]",
            "ldr x30, [sp, #16]",
            "add sp, sp, #32",
            "ret",
        )
    }

    /// A host whose roots are the test host's and what the scan names.
    struct Ctx {
        kind: Kind,
        host: TestHost,
        /// (cell, form) of everything the scan named.
        named: Vec<(usize, Form)>,
        /// Cells the scan handed to the collection as roots.
        visited: Vec<usize>,
        /// Calls of `roots` so far (the verifier asks again; only the collection's own call is recorded).
        calls: usize,
    }

    impl Host for Ctx {
        fn roots(&mut self, kind: Kind, visit: &mut dyn FnMut(usize)) {
            self.host.roots(kind, visit);
            let first = self.calls == 0;
            self.calls += 1;
            let (named, visited) = (&mut self.named, &mut self.visited);
            scan::for_each_word(&mut |word, _| {
                scan::named(word, &mut |cell, form| {
                    if first {
                        named.push((cell.header as usize, form));
                    }
                    // An old target in a young collection is left alone.
                    if kind == Kind::Young && cell.generation == Gen::Old {
                        return;
                    }
                    if first {
                        visited.push(cell.header as usize);
                    }
                    visit(cell.header as usize);
                });
            });
        }
        fn trace(
            &mut self,
            cell: *mut u8,
            lo: usize,
            hi: usize,
            visit: &mut dyn FnMut(usize, usize),
        ) {
            self.host.trace(cell, lo, hi, visit);
        }
        fn finalize(&mut self, cell: *mut u8) {
            self.host.finalize(cell);
        }
    }

    #[inline(never)]
    fn run(ctx: &mut Ctx) {
        match ctx.kind {
            Kind::Young => collect_young(ctx),
            Kind::Full => collect_full(ctx),
        }
    }

    extern "C" fn collect(arg: usize, origin: *const ScanOrigin) {
        let ctx = unsafe { &mut *(arg as *mut Ctx) };
        if origin.is_null() {
            scan::scan_origin!();
            run(ctx);
        } else {
            let _published = scan::OriginGuard::enter(unsafe { &*origin });
            run(ctx);
        }
    }

    /// Rule NP-5: the collection is asked for through an early entry.
    extern "C" fn collect_entered(arg: usize, _origin: *const ScanOrigin) {
        let ctx = unsafe { &mut *(arg as *mut Ctx) };
        scan::from_entry(|| run(ctx));
    }

    /// A new young cell: its address xor `MASK`, and its slot's bytes.
    #[inline(never)]
    fn make(total: usize) -> (usize, usize) {
        let c = young(total, false);
        (c ^ MASK, cell_of(c).unwrap().bytes)
    }

    /// Overwrite the dead stack below the caller.
    #[inline(never)]
    fn wipe() {
        let mut pad = [0usize; 4096];
        for word in pad.iter_mut() {
            unsafe { core::ptr::write_volatile(word, 0) };
        }
        std::hint::black_box(&pad);
    }

    #[derive(Clone, Copy, Debug)]
    enum Hold {
        Reg,
        Slot,
        RegPlain,
        /// In d8 (AArch64): the collection's own entry captures the origin.
        #[cfg(target_arch = "aarch64")]
        FpRegPlain,
        /// In d8 of a frame that calls the early entry.
        #[cfg(target_arch = "aarch64")]
        FpRegAboveEntry,
        Nothing,
        /// In a slot; the collection's own entry captures the origin (below the slot).
        SlotPlain,
        /// In a slot of a frame BELOW an early entry.
        SlotBelowEntry,
        /// In a slot / in r12 of a frame that calls the early entry.
        SlotAboveEntry,
        RegAboveEntry,
        /// In a slot between an outer early entry and an inner one.
        SlotBetweenEntries,
    }

    struct Seen {
        /// The forms under which the scan named the cell `d ^ MASK`.
        forms: Vec<Form>,
        /// Was that cell handed to the collection as a root?
        visited: bool,
    }

    /// One collection while `(d ^ MASK) + delta` is held as `hold` says.
    /// The caller has called `wipe()` after the last call that saw the plain address: this
    /// frame and the ones below it lie where that call's frames were.
    #[inline(never)]
    fn collect_holding(hold: Hold, kind: Kind, d: usize, delta: usize) -> Seen {
        let mut ctx = Ctx {
            kind,
            host: host(&[]),
            named: Vec::new(),
            visited: Vec::new(),
            calls: 0,
        };
        let arg = &mut ctx as *mut Ctx as usize;
        match hold {
            Hold::Reg => hold_in_r12(d, MASK, collect, arg, delta),
            Hold::Slot => hold_in_slot(d, MASK, collect, arg, delta),
            Hold::RegPlain => hold_in_r12_plain(d, MASK, collect, arg, delta),
            #[cfg(target_arch = "aarch64")]
            Hold::FpRegPlain => hold_in_d8_plain(d, MASK, collect, arg, delta),
            #[cfg(target_arch = "aarch64")]
            Hold::FpRegAboveEntry => hold_in_d8_plain(d, MASK, collect_entered, arg, delta),
            Hold::Nothing => hold_in_r12(MASK, MASK, collect, arg, 0),
            Hold::SlotPlain => hold_in_slot_plain(d, MASK, collect, arg, delta),
            Hold::SlotBelowEntry => {
                scan::from_entry(|| hold_in_slot_plain(d, MASK, collect, arg, delta))
            }
            Hold::SlotAboveEntry => hold_in_slot_plain(d, MASK, collect_entered, arg, delta),
            Hold::RegAboveEntry => hold_in_r12_plain(d, MASK, collect_entered, arg, delta),
            Hold::SlotBetweenEntries => {
                scan::from_entry(|| hold_in_slot_plain(d, MASK, collect_entered, arg, delta))
            }
        }
        let c = d ^ MASK;
        Seen {
            forms: ctx.named.iter().filter(|e| e.0 == c).map(|e| e.1).collect(),
            visited: ctx.visited.contains(&c),
        }
    }

    /// The held word keeps the cell and is named as `want`; without the word the cell is freed.
    fn held(hold: Hold, total: usize, delta: impl Fn(usize) -> usize, want: Form) {
        for kind in [Kind::Young, Kind::Full] {
            let (d, bytes) = make(total);
            wipe();
            let seen = collect_holding(hold, kind, d, delta(bytes));
            assert!(
                seen.forms.contains(&want),
                "{hold:?} {kind:?}: the scan named the cell as {:?}, not as {want:?}",
                seen.forms
            );
            assert!(
                generation_of(d ^ MASK).is_some(),
                "{hold:?} {kind:?}: the held cell was freed"
            );
            let (d, _) = make(total);
            wipe();
            let seen = collect_holding(Hold::Nothing, kind, d, 0);
            assert!(
                seen.forms.is_empty(),
                "control {kind:?}: a word names the cell nobody holds: {:?}",
                seen.forms
            );
            assert!(
                cell_of(d ^ MASK).is_none(),
                "control {kind:?}: the cell nobody holds survived"
            );
        }
    }

    #[test]
    fn scan_finds_register_only_reference() {
        held(Hold::Reg, 64, |_| 8, Form::Start);
    }

    #[test]
    fn scan_origin_macro_captures_the_registers() {
        held(Hold::RegPlain, 64, |_| 8, Form::Start);
    }

    /// A boxed reference that lives only in a callee-saved FP register
    /// (`PHEAP_SABOTAGE=nofpreg` and `noregs` must fail this).
    #[cfg(target_arch = "aarch64")]
    #[test]
    fn scan_finds_a_boxed_reference_held_only_in_d8() {
        held(
            Hold::FpRegPlain,
            64,
            |_| (crate::value::POINTER_TAG as usize).wrapping_add(8),
            Form::Boxed,
        );
    }

    #[cfg(target_arch = "aarch64")]
    #[test]
    fn early_origin_keeps_a_cell_held_in_a_callee_saved_fp_register() {
        scan::test_force_scan();
        for kind in [Kind::Young, Kind::Full] {
            assert!(
                kept_when(Hold::FpRegAboveEntry, kind),
                "{kind:?}: d8 of the entry's caller was not scanned"
            );
        }
    }

    #[test]
    fn scan_finds_header_address() {
        held(Hold::Slot, 64, |_| 0, Form::Header);
    }

    #[test]
    fn scan_finds_interior() {
        held(Hold::Slot, 64, |_| 24, Form::Interior);
        held(Hold::Slot, 64, |_| 29, Form::Interior);
    }

    #[test]
    fn scan_finds_end_address() {
        held(Hold::Slot, 64, |bytes| bytes, Form::End);
    }

    #[test]
    fn scan_finds_biased_receiver() {
        held(Hold::Slot, 64, |_| 8usize.wrapping_sub(FLOOR), Form::Bias);
    }

    /// The bias form names a cell by its exact start only (`word + floor == header + header size`): a word
    /// whose biased value is the header address, an interior address or the end address names nothing.
    #[test]
    fn scan_bias_form_names_a_cell_by_its_exact_start_only() {
        for kind in [Kind::Young, Kind::Full] {
            for pick in 0..3 {
                let (d, bytes) = make(64);
                let delta = [0, 24, bytes][pick];
                wipe();
                let seen = collect_holding(Hold::Slot, kind, d, delta.wrapping_sub(FLOOR));
                assert!(
                    seen.forms.is_empty(),
                    "{kind:?}: a biased word {delta} bytes past the header named the cell: {:?}",
                    seen.forms
                );
                assert!(
                    cell_of(d ^ MASK).is_none(),
                    "{kind:?}: a biased word {delta} bytes past the header kept the cell"
                );
            }
        }
    }

    /// The floor is added once: a word two floors below the start, or one floor above it, is not the bias
    /// form of this cell.
    #[test]
    fn scan_bias_form_adds_the_floor_exactly_once() {
        let (d, _) = make(64);
        let c = d ^ MASK;
        let mut n = 0;
        for word in [
            (c + 8).wrapping_sub(2 * FLOOR),
            c + 8 + FLOOR,
            (c + 8).wrapping_sub(FLOOR - 4096),
            (c + 8).wrapping_sub(FLOOR + 4096),
        ] {
            scan::named(word as u64, &mut |cell, _| {
                n += (cell.header as usize == c) as usize
            });
        }
        assert_eq!(
            n, 0,
            "a word that is not `cell address - floor` named the cell through the bias form"
        );
        let mut forms = Vec::new();
        scan::named((c + 8).wrapping_sub(FLOOR) as u64, &mut |cell, form| {
            if cell.header as usize == c {
                forms.push(form as u8);
            }
        });
        assert_eq!(forms, [Form::Bias as u8]);
    }

    #[test]
    fn scan_finds_boxed_start() {
        held(Hold::Slot, 64, |_| 8 + 0x7FFD_0000_0000_0000, Form::Boxed);
        // A boxed word names a start only.
        let (d, _) = make(64);
        wipe();
        let seen = collect_holding(Hold::Slot, Kind::Young, d, 24 + 0x7FFD_0000_0000_0000);
        assert!(
            seen.forms.is_empty() && cell_of(d ^ MASK).is_none(),
            "a boxed interior word kept a cell"
        );
    }

    #[test]
    fn scan_finds_large_run_interior() {
        let total = MAX_SMALL_BYTES + 4 * PAGE;
        held(Hold::Slot, total, |_| 3 * PAGE + 5, Form::Interior);
        held(Hold::Slot, total, |bytes| bytes, Form::End);
    }

    #[test]
    fn free_slot_word_keeps_nothing() {
        let (d, bytes) = make(64);
        wipe();
        let seen = collect_holding(Hold::Nothing, Kind::Young, d, 0);
        assert!(seen.forms.is_empty() && cell_of(d ^ MASK).is_none());
        for delta in [
            0,
            8,
            24,
            bytes - 1,
            8usize.wrapping_sub(FLOOR),
            8 + 0x7FFD_0000_0000_0000,
        ] {
            for kind in [Kind::Young, Kind::Full] {
                let seen = collect_holding(Hold::Slot, kind, d, delta);
                assert!(
                    seen.forms.is_empty(),
                    "a word into a free slot named it: {:?}",
                    seen.forms
                );
                assert!(
                    cell_of(d ^ MASK).is_none(),
                    "a word into a free slot made it a cell"
                );
            }
        }
    }

    #[test]
    fn foreign_heap_word_is_ignored() {
        let _own = young(64, false);
        let (cell_tx, cell_rx) = std::sync::mpsc::channel::<usize>();
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
        let other = std::thread::spawn(move || {
            cell_tx.send(young(64, false)).unwrap();
            done_rx.recv().unwrap();
            thread_exit();
        });
        let c = cell_rx.recv().unwrap();
        // The cell is allocated in the other thread's heap for as long as it waits.
        for a in [c, c + 8, c + 24, c + 64] {
            let (holds, ends) = cells_named(a);
            assert!(
                holds.is_none() && ends.is_none(),
                "a cell of another heap answered"
            );
            assert!(!contains(a));
        }
        let mut n = 0;
        for word in [
            c,
            c + 8,
            c + 24,
            c + 64,
            (c + 8).wrapping_sub(FLOOR),
            c + 8 + 0x7FFD_0000_0000_0000,
        ] {
            // The biased word may fall into this thread's own heap; it must not name the foreign cell.
            scan::named(word as u64, &mut |cell, _| {
                n += (cell.header as usize == c) as usize
            });
        }
        assert_eq!(n, 0, "a word into another thread's heap named a cell");
        done_tx.send(()).unwrap();
        other.join().unwrap();
    }

    /// One collection of `kind` with a fresh young cell held as `hold` says: was it kept?
    #[inline(never)]
    fn kept_when(hold: Hold, kind: Kind) -> bool {
        let (d, _) = make(64);
        wipe();
        let seen = collect_holding(hold, kind, d, 8);
        let alive = generation_of(d ^ MASK).is_some();
        assert_eq!(
            seen.visited, alive,
            "{hold:?} {kind:?}: named {:?}, visited {}, alive {alive}",
            seen.forms, seen.visited
        );
        alive
    }

    #[test]
    fn early_origin_frees_a_cell_held_only_below_it() {
        scan::test_force_scan();
        for kind in [Kind::Young, Kind::Full] {
            assert!(
                !kept_when(Hold::SlotBelowEntry, kind),
                "{kind:?}: a frame below the early entry was scanned"
            );
            // Control: the same holder with no early entry above it is scanned.
            assert!(
                kept_when(Hold::SlotPlain, kind),
                "{kind:?}: the holder's slot was not scanned from the collection's own entry"
            );
        }
    }

    #[test]
    fn early_origin_keeps_a_cell_held_in_a_caller_slot() {
        scan::test_force_scan();
        for kind in [Kind::Young, Kind::Full] {
            assert!(
                kept_when(Hold::SlotAboveEntry, kind),
                "{kind:?}: a slot of the entry's caller was not scanned"
            );
        }
    }

    #[test]
    fn early_origin_keeps_a_cell_held_in_a_callee_saved_register() {
        scan::test_force_scan();
        for kind in [Kind::Young, Kind::Full] {
            assert!(
                kept_when(Hold::RegAboveEntry, kind),
                "{kind:?}: r12 of the entry's caller was not scanned"
            );
        }
    }

    #[test]
    fn inner_early_entry_takes_over_from_an_outer_one() {
        scan::test_force_scan();
        for kind in [Kind::Young, Kind::Full] {
            assert!(
                kept_when(Hold::SlotBetweenEntries, kind),
                "{kind:?}: a frame between two early entries was not scanned"
            );
        }
    }

    #[test]
    fn early_entry_outside_scan_mode_captures_nothing() {
        // Not in scan mode the collection's own entry is the origin: a holder below `from_entry` is scanned.
        for kind in [Kind::Young, Kind::Full] {
            assert!(
                kept_when(Hold::SlotBelowEntry, kind),
                "{kind:?}: from_entry captured an origin outside scan mode"
            );
        }
    }

    #[test]
    fn old_target_in_young_is_left_alone() {
        let old = born_old(64, false);
        let before = flags(old);
        let seen = collect_holding(Hold::Slot, Kind::Young, old ^ MASK, 8);
        assert!(
            seen.forms.contains(&Form::Start),
            "the scan did not name the old cell: {:?}",
            seen.forms
        );
        assert!(
            !seen.visited,
            "an old cell was made a root of a young collection"
        );
        assert_eq!(generation_of(old), Some(Gen::Old));
        assert_eq!(
            flags(old),
            before,
            "the old cell's flags changed (pinned or remembered)"
        );
        // A full collection takes the same word as a root.
        let seen = collect_holding(Hold::Slot, Kind::Full, old ^ MASK, 8);
        assert!(seen.visited && generation_of(old).is_some());
    }
}

/// `PHEAP_POISON`.
mod poison_tests {
    use super::super::poison::{HEADER, L_ZOMBIE, WORD};
    use super::super::region::{K_QUAR, Region};
    use super::*;

    fn word(a: usize) -> u64 {
        unsafe { *(a as *const u64) }
    }
    fn kind(a: usize) -> u8 {
        Region::of(a).kind(Region::page_index(a))
    }

    #[test]
    fn a_freed_cell_on_a_kept_page_holds_the_pattern_and_is_not_handed_out_again() {
        set_poison(true);
        let (a, dead, b) = (young(40, false), young(40, false), young(40, false));
        let mut h = host(&[a, b]);
        collect_young(&mut h);
        assert_eq!(generation_of(dead), None);
        assert_eq!(
            (word(dead), word(dead + 8), word(dead + 32)),
            (HEADER, WORD, WORD)
        );
        for _ in 0..300 {
            let n = young(40, false);
            assert!(
                n & !(PAGE - 1) != a & !(PAGE - 1),
                "the page of a freed cell was refilled"
            );
        }
        // The next passes find the pattern intact; a full collection keeps a and b.
        collect_young(&mut h);
        collect_full(&mut h);
        assert_eq!((word(dead), word(dead + 8)), (HEADER, WORD));
        assert_eq!(
            (generation_of(a), generation_of(b)),
            (Some(Gen::Old), Some(Gen::Old))
        );
        thread_exit();
    }

    #[test]
    fn a_page_or_run_without_a_reached_cell_is_quarantined() {
        set_poison(true);
        let keep = young(40, false);
        let mut h = host(&[keep]);
        let small = young(200, false);
        let fin = young(72, true);
        let run = young(10 * PAGE - 16, false);
        let own = young(600 * PAGE, false);
        let mapped = committed_bytes();
        collect_young(&mut h);
        assert_eq!(h.finalized.len(), 1);
        assert_eq!(
            (kind(small), kind(fin), kind(run), kind(run + 9 * PAGE)),
            (K_QUAR, K_QUAR, K_QUAR, K_QUAR)
        );
        assert!(
            cell_of(small).is_none()
                && cell_of(run).is_none()
                && cell_of(own).is_none()
                && cell_of(own + 300 * PAGE).is_none()
        );
        // The run with a mapping of its own is a zombie: listed, first page overwritten.
        assert_eq!(
            unsafe { *super::super::large::run_state(own - 16) },
            L_ZOMBIE
        );
        assert_eq!(
            (word(own), word(own + 8), committed_bytes()),
            (HEADER, WORD, mapped)
        );
        // Nothing comes back: a new run does not take the freed one's pages.
        let again = young(8 * PAGE - 16, false);
        assert!(again != run && kind(again) != K_QUAR);
        collect_young(&mut h);
        collect_full(&mut h);
        collect_full(&mut h);
        assert_eq!(generation_of(keep), Some(Gen::Old));
        thread_exit();
    }

    #[test]
    #[should_panic(expected = "was written after it was freed: word 2")]
    fn a_store_through_a_stale_reference_is_fatal_at_the_next_pass() {
        set_poison(true);
        let (a, dead) = (young(40, false), young(40, false));
        let mut h = host(&[a]);
        collect_young(&mut h);
        unsafe { *((dead + 16) as *mut u64) = 1 };
        collect_young(&mut h);
    }

    #[test]
    #[should_panic(expected = "was written after it was freed: word 3")]
    fn a_store_into_a_zombie_is_fatal_at_the_next_pass() {
        set_poison(true);
        let own = young(600 * PAGE, false);
        let mut h = host(&[]);
        collect_young(&mut h);
        unsafe { *((own + 24) as *mut u64) = 1 };
        collect_young(&mut h);
    }
}

/// R-YOUNG-TRACE.
mod young_rule_tests {
    use super::*;

    const MB: usize = 1 << 20;

    fn rule_on() {
        heap().read_env();
        heap().young_rule = YoungRule::Trace;
    }
    fn feed(cells: usize) {
        heap().young_reads = [cells, heap().young_reads[0]];
    }
    fn window() -> usize {
        young_window_bytes().unwrap()
    }

    #[test]
    fn r1_window_pages_are_the_cells_the_collection_traced() {
        // Old generation large enough not to bound; both readings equal.
        assert_eq!(trace_window_bytes([1000, 1000], 1 << 40), 1000 * PAGE);
        assert_eq!(trace_window_bytes([27_000, 27_000], 1 << 40), 27_000 * PAGE);
        rule_on();
        heap().old_bytes = 1 << 40;
        feed(3000);
        feed(3000);
        assert_eq!(window(), 3000 * PAGE);
        heap().old_bytes = 0;
        thread_exit();
    }

    #[test]
    fn r2_the_smaller_of_the_last_two_readings_counts() {
        rule_on();
        heap().old_bytes = 1 << 40;
        feed(2000);
        // One reading only: the one before it is "nothing traced".
        assert_eq!(window(), REGION);
        feed(2000);
        assert_eq!(window(), 2000 * PAGE);
        // One burst does not set the window ...
        feed(47_000);
        assert_eq!(window(), 2000 * PAGE);
        // ... and the reading after it does not either.
        feed(1500);
        assert_eq!(window(), 1500 * PAGE);
        // Two large readings in a row do.
        feed(40_000);
        feed(30_000);
        assert_eq!(window(), 30_000 * PAGE);
        assert_eq!(young_reads(), [30_000, 40_000]);
        heap().old_bytes = 0;
        thread_exit();
        assert_eq!(young_reads(), [0, 0]);
    }

    #[test]
    fn r3_never_below_one_region() {
        assert_eq!(trace_window_bytes([0, 0], 0), REGION);
        assert_eq!(trace_window_bytes([0, 0], 1 << 40), REGION);
        assert_eq!(trace_window_bytes([5, 9], 1 << 40), REGION);
        assert_eq!(
            trace_window_bytes([REGION / PAGE, REGION / PAGE], 1 << 40),
            REGION
        );
        assert_eq!(
            trace_window_bytes([REGION / PAGE + 1, REGION / PAGE + 7], 1 << 40),
            REGION + PAGE
        );
        // Nothing promoted yet: one region, whatever was traced.
        assert_eq!(trace_window_bytes([50_000, 50_000], 0), REGION);
        assert_eq!(trace_window_bytes([50_000, 50_000], REGION - 8), REGION);
    }

    #[test]
    fn r3_never_above_the_old_generation() {
        assert_eq!(trace_window_bytes([50_000, 50_000], 3 * MB), 3 * MB);
        assert_eq!(
            trace_window_bytes([50_000, 60_000], 25 * MB + 40),
            25 * MB + 40
        );
        assert_eq!(
            trace_window_bytes([usize::MAX, usize::MAX], 64 * MB),
            64 * MB
        );
        // The window grows as the old generation grows and follows it down after a full collection.
        rule_on();
        feed(50_000);
        feed(50_000);
        for old in [0, MB, 2 * MB, 5 * MB, 80 * MB, 195 * MB, 400 * MB, 6 * MB] {
            heap().old_bytes = old;
            let w = window();
            assert_eq!(w, (50_000 * PAGE).min(old).max(REGION));
            assert!(w <= old.max(REGION));
        }
        heap().old_bytes = 0;
        thread_exit();
    }

    #[test]
    fn a_young_collection_records_the_cells_born_in_its_window() {
        rule_on();
        let (a, b, _dead) = (young(40, false), young(40, false), young(40, false));
        let big = young(3 * PAGE, false);
        let mut h = host(&[a, b, big]);
        collect_young(&mut h);
        // Two small cells and one large run (one cell, whatever its pages).
        assert_eq!(young_reads(), [3, 0]);
        let c = young(40, false);
        h.roots = vec![a, c];
        collect_young(&mut h);
        // `a` was a survivor (promoted now): only `c` was born in this window.
        assert_eq!(young_reads(), [1, 3]);
        assert_eq!(window(), REGION);
        h.roots.clear();
        collect_young(&mut h);
        assert_eq!(young_reads(), [0, 1]);
        collect_full(&mut h);
        // A full collection takes no reading.
        assert_eq!(young_reads(), [0, 1]);
        thread_exit();
    }

    #[test]
    fn the_env_word_values_keep_the_other_rules() {
        heap().read_env();
        heap().young_rule = YoungRule::Inherited;
        assert_eq!(young_window_bytes(), None);
        heap().young_rule = YoungRule::Regions(4);
        heap().young_reads = [100_000, 100_000];
        heap().old_bytes = 1 << 40;
        assert_eq!(young_window_bytes(), Some(4 * REGION));
        heap().old_bytes = 0;
        thread_exit();
    }
}

/// The two candidate rules (`PHEAP_YOUNG=trace2|trace3`, vii/NURSERY3.md).
mod young_rule2_tests {
    use super::*;

    fn rule_on(r: YoungRule) {
        heap().read_env();
        heap().young_rule = r;
    }
    fn feed(cells: usize) {
        heap().young_reads = [cells, heap().young_reads[0]];
    }
    fn window() -> usize {
        young_window_bytes().unwrap()
    }
    fn done() {
        heap().old_bytes = 0;
        heap().outcome.new_live_bytes = 0;
        thread_exit();
    }

    #[test]
    fn trace2_has_no_upper_bound_and_keeps_r1_r2_and_the_region() {
        assert_eq!(trace2_window_bytes([48_000, 96_000]), 48_000 * PAGE);
        assert_eq!(trace2_window_bytes([0, 96_000]), REGION);
        assert_eq!(trace2_window_bytes([100, 100]), REGION);
        rule_on(YoungRule::Trace2);
        // No old data at all: build 24's rule holds one region here, this one follows the cells.
        heap().old_bytes = 0;
        feed(3000);
        assert_eq!(window(), REGION);
        feed(3000);
        assert_eq!(window(), 3000 * PAGE);
        heap().young_rule = YoungRule::Trace;
        assert_eq!(window(), REGION);
        heap().young_rule = YoungRule::Trace2;
        // One burst does not set the window; two large readings do, whatever the heap holds.
        feed(47_000);
        assert_eq!(window(), 3000 * PAGE);
        feed(40_000);
        assert_eq!(window(), 40_000 * PAGE);
        done();
    }

    #[test]
    fn trace3_is_the_root_of_cells_times_pages_held() {
        // 10_000 cells, 40_000 pages held: 20_000 pages.
        assert_eq!(
            trace3_window_bytes([10_000, 10_000], 40_000 * PAGE),
            20_000 * PAGE
        );
        // The smaller reading counts.
        assert_eq!(
            trace3_window_bytes([90_000, 10_000], 40_000 * PAGE),
            20_000 * PAGE
        );
        // Between "window = data held" and "window = what the cells ask" when the cells ask for more.
        let w = trace3_window_bytes([48_000, 48_000], 3000 * PAGE);
        assert!(w > 3000 * PAGE && w < 48_000 * PAGE);
        assert_eq!(w, 12_000 * PAGE);
        // Never below one region.
        assert_eq!(trace3_window_bytes([0, 0], 1 << 30), REGION);
        assert_eq!(trace3_window_bytes([10, 10], 100 * PAGE), REGION);
    }

    #[test]
    fn trace3_counts_data_held_as_at_least_one_region() {
        let region_pages = REGION / PAGE;
        // Nothing held: one region of data is assumed (2048 cells x 512 pages = 1024^2).
        assert_eq!(region_pages, 512);
        assert_eq!(trace3_window_bytes([2048, 2048], 0), 1024 * PAGE);
        assert_eq!(trace3_window_bytes([2048, 2048], REGION), 1024 * PAGE);
        assert_eq!(trace3_window_bytes([2048, 2048], 4 * REGION), 2048 * PAGE);
    }

    #[test]
    fn trace3_reads_old_bytes_and_the_survivor_bytes_of_the_last_collection() {
        rule_on(YoungRule::Trace3);
        feed(10_000);
        feed(10_000);
        heap().old_bytes = 30_000 * PAGE;
        heap().outcome.new_live_bytes = 10_000 * PAGE;
        assert_eq!(window(), 20_000 * PAGE);
        // The data held shrinks (a full collection recounts old bytes): so does the window.
        heap().old_bytes = 0;
        assert_eq!(window(), 10_000 * PAGE);
        // One burst does not move it (R2).
        feed(1_000_000);
        assert_eq!(window(), 10_000 * PAGE);
        feed(0);
        assert_eq!(window(), REGION);
        done();
    }

    #[test]
    fn the_words_select_the_rules_and_the_default_is_unchanged() {
        heap().read_env();
        heap().young_reads = [100_000, 100_000];
        heap().old_bytes = 4 * REGION;
        heap().outcome.new_live_bytes = 0;
        heap().young_rule = YoungRule::Trace;
        assert_eq!(young_window_bytes(), Some(4 * REGION));
        heap().young_rule = YoungRule::Trace2;
        assert_eq!(young_window_bytes(), Some(100_000 * PAGE));
        heap().young_rule = YoungRule::Trace3;
        assert_eq!(
            young_window_bytes(),
            Some(trace3_window_bytes([100_000, 100_000], 4 * REGION))
        );
        heap().young_rule = YoungRule::Regions(4);
        assert_eq!(young_window_bytes(), Some(4 * REGION));
        heap().young_rule = YoungRule::Inherited;
        assert_eq!(young_window_bytes(), None);
        heap().young_reads = [0; 2];
        done();
    }
}

/// R-ONE-TRACE: the window is bounded by the data held, and a full collection
/// takes the readings of a young one.
mod one_trace_tests {
    use super::*;

    const CELL: usize = 64;
    const CELLS: usize = 20_000;

    fn window_of(held: usize, cells: usize) -> usize {
        test_rule_on();
        test_set_reads(cells);
        test_set_bytes(held, 0);
        young_window_bytes().unwrap()
    }

    fn done() {
        test_rule_on();
        thread_exit();
    }

    /// A heap that keeps every byte: whatever the last windows asked for,
    /// one window per doubling, not one per fixed step.
    #[test]
    fn a_growing_heap_collects_once_per_doubling() {
        let ceiling = crate::gc::gc_trigger_absolute_ceiling_bytes();
        let (mut held, mut windows) = (0usize, 0u32);
        while held < 64 * ceiling {
            held += window_of(held, usize::MAX >> 20);
            windows += 1;
        }
        // One fills the ceiling, then six doublings to 64 ceilings.
        assert_eq!(windows, 7);
        done();
    }

    /// The phase change: readings of a window that lived wholly ask for a
    /// long next one; it is bounded by the data held, or by what the ceiling
    /// leaves. The reading of the garbage window ends it (R2).
    #[test]
    fn a_wrong_guess_costs_at_most_the_data_held() {
        let ceiling = crate::gc::gc_trigger_absolute_ceiling_bytes();
        for held in [0, ceiling / 4, ceiling / 2, ceiling, 8 * ceiling] {
            assert_eq!(
                window_of(held, usize::MAX >> 20),
                held.max(ceiling - held.min(ceiling)),
                "held {held}"
            );
        }
        // The bound never asks for more than the smallest space-time product.
        let cells = 100;
        assert_eq!(
            window_of(8 * ceiling, cells),
            trace3_window_bytes([cells; 2], 8 * ceiling)
        );
        heap().young_reads = [0, usize::MAX >> 20];
        assert_eq!(young_window_bytes(), Some(REGION));
        done();
    }

    /// `kept` of a window of CELLS cells and one large run (rooted if any
    /// cell is), beside old cells and survivors, ended by `kind`: the cell
    /// reading and the share.
    fn reading(kept: usize, kind: Kind) -> (usize, f64) {
        test_rule_on();
        let old: Vec<usize> = (0..50).map(|_| young(CELL, false)).collect();
        let mut h = host(&old);
        collect_full(&mut h);
        let aged: Vec<usize> = (0..70).map(|_| young(CELL, false)).collect();
        h.roots.extend(&aged);
        collect_young(&mut h);
        let window: Vec<usize> = (0..CELLS).map(|_| young(CELL, false)).collect();
        let large = young(8 * PAGE, false);
        h.roots.extend(&window[..kept]);
        if kept != 0 {
            h.roots.push(large);
        }
        match kind {
            Kind::Young => collect_young(&mut h),
            Kind::Full => collect_full(&mut h),
        }
        let read = (heap().young_reads[0], heap().stay_new[0].unwrap());
        thread_exit();
        read
    }

    #[test]
    fn a_full_records_the_readings_of_a_young() {
        assert_eq!(reading(0, Kind::Full), (0, 0.0), "an all-garbage window");
        let (cells, share) = reading(CELLS, Kind::Full);
        assert_eq!(cells, CELLS + 1, "an all-kept window");
        assert!((0.9..=1.0).contains(&share), "{share}");
        for kept in [0, 1, CELLS / 3, CELLS] {
            assert_eq!(
                reading(kept, Kind::Full),
                reading(kept, Kind::Young),
                "kept {kept}"
            );
        }
    }

    /// What is expected to stay: the last survivors and the surviving share
    /// of the window, times the share that survives again; the smaller of two
    /// readings each.
    #[test]
    fn the_expected_bytes_follow_the_readings() {
        test_rule_on();
        test_set_bytes(0, 1000);
        test_set_young_bytes(4000);
        assert_eq!(
            expected_old_bytes(),
            Some(1000),
            "no reading: survivors only"
        );
        heap().stay_new = [Some(0.5), None];
        assert_eq!(expected_old_bytes(), Some(3000));
        heap().stay_new = [Some(1.0), Some(0.25)];
        heap().stay_again = [Some(0.5), Some(1.0)];
        assert_eq!(expected_old_bytes(), Some(1000));
        heap().young_rule = YoungRule::Inherited;
        assert_eq!(expected_old_bytes(), None);
        test_set_young_bytes(0);
        done();
    }
}

/// Every callee-saved register of the ABI reaches the scan, on every host the
/// tests run on. A trampoline puts a pattern of its own in each register and
/// calls the body; the patterns are nowhere else in plain form (they are
/// loaded xor-ed with `MASK`). `PHEAP_SABOTAGE=nogpreg` fails this test, and
/// `nofpreg` where the ABI has callee-saved FP registers.
#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
mod capture_tests {
    use crate::pheap::scan::{self, REGS};
    use std::cell::RefCell;

    const MASK: u64 = 0xA5A5_0000_0000_0000;

    type Body = extern "C" fn();

    #[cfg(all(target_arch = "x86_64", not(windows)))]
    #[unsafe(naked)]
    extern "C" fn fill(masked: *const u64, body: Body) {
        core::arch::naked_asm!(
            "push rbx",
            "push rbp",
            "push r12",
            "push r13",
            "push r14",
            "push r15",
            "sub rsp, 8",
            "mov r11, 0xA5A5000000000000",
            "mov rbx, qword ptr [rdi]",
            "xor rbx, r11",
            "mov rbp, qword ptr [rdi + 8]",
            "xor rbp, r11",
            "mov r12, qword ptr [rdi + 16]",
            "xor r12, r11",
            "mov r13, qword ptr [rdi + 24]",
            "xor r13, r11",
            "mov r14, qword ptr [rdi + 32]",
            "xor r14, r11",
            "mov r15, qword ptr [rdi + 40]",
            "xor r15, r11",
            "call rsi",
            "add rsp, 8",
            "pop r15",
            "pop r14",
            "pop r13",
            "pop r12",
            "pop rbp",
            "pop rbx",
            "ret",
        )
    }

    #[cfg(all(target_arch = "x86_64", windows))]
    #[unsafe(naked)]
    extern "C" fn fill(masked: *const u64, body: Body) {
        core::arch::naked_asm!(
            "push rbx",
            "push rbp",
            "push r12",
            "push r13",
            "push r14",
            "push r15",
            "push rdi",
            "push rsi",
            // The callee's shadow space, then the caller's xmm6..xmm15.
            "sub rsp, 200",
            "movups xmmword ptr [rsp + 32], xmm6",
            "movups xmmword ptr [rsp + 48], xmm7",
            "movups xmmword ptr [rsp + 64], xmm8",
            "movups xmmword ptr [rsp + 80], xmm9",
            "movups xmmword ptr [rsp + 96], xmm10",
            "movups xmmword ptr [rsp + 112], xmm11",
            "movups xmmword ptr [rsp + 128], xmm12",
            "movups xmmword ptr [rsp + 144], xmm13",
            "movups xmmword ptr [rsp + 160], xmm14",
            "movups xmmword ptr [rsp + 176], xmm15",
            "mov r11, 0xA5A5000000000000",
            "movq xmm0, r11",
            "punpcklqdq xmm0, xmm0",
            "mov rbx, qword ptr [rcx]",
            "xor rbx, r11",
            "mov rbp, qword ptr [rcx + 8]",
            "xor rbp, r11",
            "mov r12, qword ptr [rcx + 16]",
            "xor r12, r11",
            "mov r13, qword ptr [rcx + 24]",
            "xor r13, r11",
            "mov r14, qword ptr [rcx + 32]",
            "xor r14, r11",
            "mov r15, qword ptr [rcx + 40]",
            "xor r15, r11",
            "mov rdi, qword ptr [rcx + 48]",
            "xor rdi, r11",
            "mov rsi, qword ptr [rcx + 56]",
            "xor rsi, r11",
            "movups xmm6, xmmword ptr [rcx + 64]",
            "pxor xmm6, xmm0",
            "movups xmm7, xmmword ptr [rcx + 80]",
            "pxor xmm7, xmm0",
            "movups xmm8, xmmword ptr [rcx + 96]",
            "pxor xmm8, xmm0",
            "movups xmm9, xmmword ptr [rcx + 112]",
            "pxor xmm9, xmm0",
            "movups xmm10, xmmword ptr [rcx + 128]",
            "pxor xmm10, xmm0",
            "movups xmm11, xmmword ptr [rcx + 144]",
            "pxor xmm11, xmm0",
            "movups xmm12, xmmword ptr [rcx + 160]",
            "pxor xmm12, xmm0",
            "movups xmm13, xmmword ptr [rcx + 176]",
            "pxor xmm13, xmm0",
            "movups xmm14, xmmword ptr [rcx + 192]",
            "pxor xmm14, xmm0",
            "movups xmm15, xmmword ptr [rcx + 208]",
            "pxor xmm15, xmm0",
            "call rdx",
            "movups xmm6, xmmword ptr [rsp + 32]",
            "movups xmm7, xmmword ptr [rsp + 48]",
            "movups xmm8, xmmword ptr [rsp + 64]",
            "movups xmm9, xmmword ptr [rsp + 80]",
            "movups xmm10, xmmword ptr [rsp + 96]",
            "movups xmm11, xmmword ptr [rsp + 112]",
            "movups xmm12, xmmword ptr [rsp + 128]",
            "movups xmm13, xmmword ptr [rsp + 144]",
            "movups xmm14, xmmword ptr [rsp + 160]",
            "movups xmm15, xmmword ptr [rsp + 176]",
            "add rsp, 200",
            "pop rsi",
            "pop rdi",
            "pop r15",
            "pop r14",
            "pop r13",
            "pop r12",
            "pop rbp",
            "pop rbx",
            "ret",
        )
    }

    #[cfg(target_arch = "aarch64")]
    #[unsafe(naked)]
    extern "C" fn fill(masked: *const u64, body: Body) {
        core::arch::naked_asm!(
            "sub sp, sp, #160",
            "stp x19, x20, [sp]",
            "stp x21, x22, [sp, #16]",
            "stp x23, x24, [sp, #32]",
            "stp x25, x26, [sp, #48]",
            "stp x27, x28, [sp, #64]",
            "stp x29, x30, [sp, #80]",
            "stp d8, d9, [sp, #96]",
            "stp d10, d11, [sp, #112]",
            "stp d12, d13, [sp, #128]",
            "stp d14, d15, [sp, #144]",
            "movz x9, #0xA5A5, lsl #48",
            "ldp x19, x20, [x0]",
            "ldp x21, x22, [x0, #16]",
            "ldp x23, x24, [x0, #32]",
            "ldp x25, x26, [x0, #48]",
            "ldp x27, x28, [x0, #64]",
            "ldr x29, [x0, #80]",
            "eor x19, x19, x9",
            "eor x20, x20, x9",
            "eor x21, x21, x9",
            "eor x22, x22, x9",
            "eor x23, x23, x9",
            "eor x24, x24, x9",
            "eor x25, x25, x9",
            "eor x26, x26, x9",
            "eor x27, x27, x9",
            "eor x28, x28, x9",
            "eor x29, x29, x9",
            "ldr x10, [x0, #88]",
            "eor x10, x10, x9",
            "fmov d8, x10",
            "ldr x10, [x0, #96]",
            "eor x10, x10, x9",
            "fmov d9, x10",
            "ldr x10, [x0, #104]",
            "eor x10, x10, x9",
            "fmov d10, x10",
            "ldr x10, [x0, #112]",
            "eor x10, x10, x9",
            "fmov d11, x10",
            "ldr x10, [x0, #120]",
            "eor x10, x10, x9",
            "fmov d12, x10",
            "ldr x10, [x0, #128]",
            "eor x10, x10, x9",
            "fmov d13, x10",
            "ldr x10, [x0, #136]",
            "eor x10, x10, x9",
            "fmov d14, x10",
            "ldr x10, [x0, #144]",
            "eor x10, x10, x9",
            "fmov d15, x10",
            "mov x10, xzr",
            "blr x1",
            "ldp x19, x20, [sp]",
            "ldp x21, x22, [sp, #16]",
            "ldp x23, x24, [sp, #32]",
            "ldp x25, x26, [sp, #48]",
            "ldp x27, x28, [sp, #64]",
            "ldp x29, x30, [sp, #80]",
            "ldp d8, d9, [sp, #96]",
            "ldp d10, d11, [sp, #112]",
            "ldp d12, d13, [sp, #128]",
            "ldp d14, d15, [sp, #144]",
            "add sp, sp, #160",
            "ret",
        )
    }

    /// The pattern of register word `i` (`0x5151_0000_0000_1000 + i`), xor-ed
    /// with `MASK`: the plain pattern is never computed outside `fill`.
    fn masked(i: usize) -> u64 {
        0xF4F4_0000_0000_1000 + i as u64
    }

    thread_local! {
        /// Which patterns the scan read (kept xor-ed).
        static SEEN: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
    }

    extern "C" fn read_all() {
        scan::from_entry(|| {
            SEEN.with(|seen| {
                let mut seen = seen.borrow_mut();
                scan::for_each_word(&mut |word, _| {
                    if word >> 32 == 0x5151_0000 {
                        seen.push(word ^ MASK);
                    }
                });
            });
        });
    }

    fn every_register_is_read() {
        scan::test_force_scan();
        let words: Vec<u64> = (0..REGS).map(masked).collect();
        fill(words.as_ptr(), read_all);
        let seen = SEEN.with(|seen| seen.take());
        for (i, word) in words.iter().enumerate() {
            assert!(
                seen.contains(word),
                "callee-saved register word {i} of {REGS} did not reach the scan"
            );
        }
    }

    #[test]
    fn the_scan_reads_every_callee_saved_register() {
        every_register_is_read();
        std::thread::spawn(every_register_is_read).join().unwrap();
    }

    /// A thread the Rust runtime did not start, as a UI toolkit's or a JNI
    /// caller's thread is: its stack has bounds and is scanned to its top.
    #[cfg(unix)]
    #[test]
    fn a_foreign_thread_is_scanned() {
        extern "C" fn body(top: *mut libc::c_void) -> *mut libc::c_void {
            let here = 0u8;
            let at = &raw const here as usize;
            let (low, high) = crate::pheap::os::stack_bounds();
            if low < at && at < high && high % 8 == 0 {
                every_register_is_read();
                unsafe { *(top as *mut usize) = high };
            }
            core::ptr::null_mut()
        }
        let mut high = 0usize;
        unsafe {
            let mut attr: libc::pthread_attr_t = core::mem::zeroed();
            assert_eq!(libc::pthread_attr_init(&mut attr), 0);
            assert_eq!(libc::pthread_attr_setstacksize(&mut attr, 1 << 20), 0);
            let mut id: libc::pthread_t = core::mem::zeroed();
            let arg = (&raw mut high).cast::<libc::c_void>();
            assert_eq!(libc::pthread_create(&mut id, &attr, body, arg), 0);
            assert_eq!(libc::pthread_join(id, core::ptr::null_mut()), 0);
            libc::pthread_attr_destroy(&mut attr);
        }
        assert_ne!(high, 0, "the thread's own frame lies outside its bounds");
        assert_ne!(high, crate::pheap::os::stack_bounds().1);
    }

    /// The bounds hold for a frame deep in the stack (a caller that enters
    /// compiled code far below the thread's first frame).
    #[test]
    fn the_bounds_hold_a_deep_frame() {
        #[inline(never)]
        fn deep(n: usize) -> bool {
            let pad = std::hint::black_box([n as u8; 4096]);
            let at = &raw const pad as usize;
            let (low, top) = crate::pheap::os::stack_bounds();
            let held = low <= at && at < top;
            held && (n == 0 || deep(n - 1)) && std::hint::black_box(&pad)[0] == n as u8
        }
        let ok = std::thread::Builder::new()
            .stack_size(4 << 20)
            .spawn(|| deep(200))
            .unwrap()
            .join()
            .unwrap();
        assert!(ok);
    }
}

/// Raw words with a tag in the top byte (bionic's `malloc`, memory tagging).
mod tagged_words {
    use super::*;
    use crate::pheap::scan::{Form, address_bits, named_as};

    fn forms(word: u64, tagged_pointers: bool, header: usize) -> Vec<Form> {
        let mut forms = Vec::new();
        named_as(word, tagged_pointers, &mut |cell, form| {
            if cell.header as usize == header {
                forms.push(form);
            }
        });
        forms
    }

    #[test]
    fn a_tagged_word_names_its_cell_only_where_pointers_carry_tags() {
        let header = young(64, false);
        let start = header as u64 + 8;
        // bionic's fixed tag, and tags as the memory tagging extension makes them.
        for tag in [0xB4u64, 0x01, 0x0F] {
            for (at, form) in [
                (start - 8, Form::Header),
                (start, Form::Start),
                (start + 16, Form::Interior),
            ] {
                let word = at | tag << 56;
                assert_eq!(forms(word, true, header), [form], "{word:#x}");
                assert!(forms(word, false, header).is_empty(), "{word:#x}");
            }
        }
        assert_eq!(forms(start, true, header), [Form::Start]);
    }

    /// Only the top byte is a tag: bits 48..56 still say "not an address",
    /// and a boxed value is decoded as a box, never as a tagged address.
    #[test]
    fn the_tag_rule_does_not_reach_boxed_values_and_numbers() {
        let header = young(64, false);
        let start = header as u64 + 8;
        assert!(forms(start | 0x00F0 << 48, true, header).is_empty());
        assert!(forms(start | 0x3FF0 << 48, true, header).is_empty());
        let boxed = crate::value::POINTER_TAG | start;
        assert_eq!(forms(boxed, true, header), [Form::Boxed]);
        assert!(forms(boxed + 16, true, header).is_empty());
        assert_eq!(address_bits(boxed, false), boxed);
    }
}

/// The raw words of a target with 32-bit pointers lie on 4-byte boundaries, two
/// to an aligned 8-byte word; a value fills the word. (The wasm side of the
/// same rule runs in the module: `wasm_checks`.)
#[test]
fn an_eight_byte_word_holds_two_raw_words_of_a_32_bit_layout() {
    #[repr(C, align(8))]
    struct Frame {
        first: u32,
        second: u32,
        value: u64,
        third: u32,
    }
    let frame = Frame {
        first: 0x20_1008,
        second: 0xFFE0_1008,
        value: crate::value::STRING_TAG | 0x40_1008,
        third: 0x60_1008,
    };
    assert_eq!(core::mem::offset_of!(Frame, value), 8);
    let word = |i: usize| unsafe { *(&raw const frame as *const u64).add(i) };
    assert_eq!(super::scan::halves(word(0)), [0x20_1008, 0xFFE0_1008]);
    assert!(crate::value::is_heap_ref_bits(word(1)));
    assert_eq!(super::scan::halves(word(1))[0], 0x40_1008);
    assert_eq!(super::scan::halves(word(2))[0], frame.third);
}

/// cmark: interleaving tests of the marker advanced on the program thread.
/// Each test runs `step(k)`, one program action, `step(k)` for every k up to
/// the cell size, ends the cycle, and requires the equality check to hold
/// (`check_after_trace` panics on a missed cell). Objects here are shaped as
/// the mass kinds are (words inside the cell, one hop to a storage cell);
/// reference words are user pointers (`header + 8`), logged through the real
/// pre-store barrier (`gc::satb_pre_store`).
mod cmark_tests {
    use super::super::cmark::{
        self, SAB_EARLYEND, SAB_NOBORNMARK, SAB_NOLOG, SAB_NOSTART, SAB_NOVALIDATE, SAB_NOYOUNGSNAP,
    };
    use super::*;

    const W: usize = 8;
    const TOTAL: usize = 16 + 8 * W;

    #[derive(Default)]
    struct CmHost {
        roots: Vec<usize>,
    }
    fn get(c: usize, i: usize) -> usize {
        read(c, i).wrapping_sub(8)
    }
    impl Host for CmHost {
        fn roots(&mut self, _: Kind, visit: &mut dyn FnMut(usize)) {
            for &r in &self.roots {
                visit(r);
            }
        }
        fn trace(
            &mut self,
            cell: *mut u8,
            lo: usize,
            hi: usize,
            visit: &mut dyn FnMut(usize, usize),
        ) {
            let c = cell as usize;
            for i in 0..slots(total_of(c)) {
                let s = slot(c, i);
                if s >= lo && s < hi && read(c, i) != 0 {
                    visit(s, get(c, i));
                }
            }
        }
        fn finalize(&mut self, _: *mut u8) {}
    }
    /// A store as compiled code does it: log the old word, write, record.
    fn put(parent: usize, i: usize, child: usize) {
        unsafe {
            crate::gc::satb_pre_store(slot(parent, i) as *const u64);
            *(slot(parent, i) as *mut usize) = if child == 0 { 0 } else { child + 8 };
        }
        if child != 0 {
            record_store(parent as *mut u8, slot(parent, i), child);
        }
    }
    /// An initialising store (no log).
    fn init(parent: usize, i: usize, child: usize) {
        unsafe { *(slot(parent, i) as *mut usize) = child + 8 };
        record_store(parent as *mut u8, slot(parent, i), child);
    }
    fn log_range(c: usize, from: usize, n: usize) {
        unsafe { crate::gc::satb_log_range(slot(c, from) as *const u64, n) };
    }

    /// An old parent whose `W` slots name old cells, each with one old child.
    fn family() -> (usize, Vec<usize>) {
        let p = born_old(TOTAL, false);
        let mut kids = Vec::new();
        for i in 0..W {
            let k = born_old(TOTAL, false);
            init(k, 0, born_old(32, false));
            init(p, i, k);
            kids.push(k);
        }
        // A stale word shaped like a reference, where the exact trace does not
        // read (the id word): it names a young cell that dies at t0.
        let dead = super::young(32, false);
        unsafe { *((kids[2] + 8) as *mut usize) = dead + 8 };
        (p, kids)
    }

    /// One cycle with `action` between two `step(k)`.
    fn cycle(
        k: usize,
        sab: u16,
        action: &mut dyn FnMut(&mut CmHost, usize, &[usize]),
        young: bool,
    ) {
        set_verify(false);
        cmark::configure(true, 1, sab);
        let mut h = CmHost::default();
        let (p, kids) = family();
        h.roots.push(p);
        let y = if young {
            // A young cell that holds the only reference to an old cell.
            let (y, z) = (super::young(TOTAL, false), born_old(TOTAL, false));
            init(z, 0, born_old(32, false));
            init(y, 0, z);
            h.roots.push(y);
            y
        } else {
            0
        };
        assert!(cmark::request_start());
        collect_young(&mut h);
        assert!(cmark::phase() == cmark::Phase::Marking);
        cmark::step_words(k);
        action(&mut h, if young { y } else { p }, &kids);
        cmark::step_words(k);
        cmark::run_to_end(0);
        assert!(cmark::phase() == cmark::Phase::Done);
        let before = cmark::stats().0;
        collect_full(&mut h);
        assert!(cmark::stats().0 == before + 1 && cmark::phase() == cmark::Phase::Idle);
    }
    fn every_k(sab: u16, young: bool, action: &mut dyn FnMut(&mut CmHost, usize, &[usize])) {
        for k in 0..=TOTAL / 8 + 1 {
            cycle(k, sab, action, young);
        }
    }

    #[test]
    fn no_action_marks_everything() {
        every_k(0, true, &mut |_, _, _| {});
        // A cycle whose graph died: the old cells it marked are floating, none is missed.
        cmark::configure(true, 1, 0);
        let mut h = CmHost::default();
        let (p, _) = family();
        h.roots.push(p);
        assert!(cmark::request_start());
        collect_young(&mut h);
        h.roots.clear();
        cmark::run_to_end(0);
        collect_full(&mut h);
        assert!(cmark::stats().2 >= 1 + 2 * W as u64);
    }

    /// The cycle ends by the marker's row: nothing old is freed in the pause,
    /// a dead old cell goes with the sweep of its page, a live one stays, and
    /// young cells are judged at once.
    #[test]
    fn the_end_by_row_leaves_the_sweep_to_refills() {
        set_verify(false);
        cmark::configure(true, 0, 0);
        cmark::end_by_row_in_tests();
        let mut h = CmHost::default();
        let ((p, kids), (dead, dead_kids)) = (family(), family());
        h.roots.push(p);
        assert!(cmark::request_start());
        collect_young(&mut h);
        assert!(cmark::phase() == cmark::Phase::Marking);
        // Born during the cycle: one young cell held by an old one, one by nobody, one old birth.
        let (y, garbage) = (super::young(TOTAL, false), super::young(TOTAL, false));
        let o = born_old(TOTAL, false);
        put(o, 0, y);
        h.roots.push(o);
        cmark::run_to_end(0);
        collect_end(&mut h);
        assert!(sweep::pending());
        assert!(!cmark::request_start(), "no cycle starts on unswept pages");
        let mut live = 0;
        for_each_cell(&mut |c| {
            let c = c.header as usize;
            assert!(c != dead && !dead_kids.contains(&c) && c != garbage);
            live += [p, y, o].contains(&c) as usize + kids.contains(&c) as usize;
        });
        assert_eq!(live, 3 + W);
        let old = old_bytes();
        // A young collection over unswept pages, then the program's own refills.
        collect_young(&mut h);
        let mut n = 0;
        while sweep::pending() && n < 1 << 20 {
            super::young(TOTAL, false);
            n += 1;
            if n % 4096 == 0 {
                collect_young(&mut h);
                sweep::after_young(&mut |_| {});
            }
        }
        sweep::finish(&mut |_| {});
        collect_young(&mut h);
        assert_eq!(old_bytes(), old, "the marker's count is the swept heap's");
        for &k in &kids {
            assert!(is_cell_start(k) && get(p, kids.iter().position(|&x| x == k).unwrap()) == k);
        }
        // The next cycle starts from a clean row.
        assert!(cmark::request_start());
        collect_young(&mut h);
        cmark::run_to_end(0);
        collect_end(&mut h);
        sweep::finish(&mut |_| {});
        assert_eq!(old_bytes(), old);
        // A thread that ends with a cycle open closes the log.
        assert!(cmark::request_start());
        collect_young(&mut h);
        assert!(cmark::owns_log());
        collect_full(&mut h);
        assert!(!cmark::owns_log() && cmark::phase() == cmark::Phase::Idle);
    }

    /// `PHEAP_POISON` across the sweep of a marked cycle: the cells it frees are
    /// overwritten, not taken for cells freed before and written since.
    #[test]
    fn poison_overwrites_what_the_sweep_after_a_cycle_frees() {
        set_verify(false);
        set_poison(true);
        cmark::configure(true, 0, 0);
        cmark::end_by_row_in_tests();
        let mut h = CmHost::default();
        let ((p, kids), (dead, dead_kids)) = (family(), family());
        h.roots.push(p);
        for _ in 0..2 {
            assert!(cmark::request_start());
            collect_young(&mut h);
            cmark::run_to_end(0);
            collect_end(&mut h);
            sweep::finish(&mut |_| {});
        }
        for c in dead_kids.into_iter().chain([dead]) {
            assert!(!is_cell_start(c));
            assert_eq!(unsafe { *(c as *const u64) }, super::super::poison::HEADER);
        }
        assert!(kids.iter().all(|&k| is_cell_start(k)));
        set_poison(false);
    }

    /// An old array with young children on many separate pages is one parent:
    /// the ending collection scans it once, not once per range of dirty pages.
    #[test]
    fn the_end_scans_a_large_remembered_parent_once() {
        struct Counting {
            inner: CmHost,
            big: usize,
            scans: usize,
        }
        impl Host for Counting {
            fn roots(&mut self, kind: Kind, visit: &mut dyn FnMut(usize)) {
                self.inner.roots(kind, visit);
            }
            fn trace(
                &mut self,
                cell: *mut u8,
                lo: usize,
                hi: usize,
                visit: &mut dyn FnMut(usize, usize),
            ) {
                self.scans += (cell as usize == self.big) as usize;
                self.inner.trace(cell, lo, hi, visit);
            }
            fn finalize(&mut self, _: *mut u8) {}
        }
        const PER_PAGE: usize = PAGE / 8;
        set_verify(false);
        cmark::configure(true, 0, 0);
        cmark::end_by_row_in_tests();
        let big = born_old(16 + 8 * 20 * PER_PAGE, false);
        let inner = CmHost { roots: vec![big] };
        let mut h = Counting {
            inner,
            big,
            scans: 0,
        };
        assert!(cmark::request_start());
        collect_young(&mut h);
        cmark::run_to_end(0);
        let kids: Vec<usize> = (0..9)
            .map(|i| {
                let kid = super::young(TOTAL, false);
                put(big, (2 * i + 1) * PER_PAGE, kid);
                kid
            })
            .collect();
        h.scans = 0;
        collect_end(&mut h);
        sweep::finish(&mut |_| {});
        assert_eq!(h.scans, 1);
        assert!(kids.iter().all(|&k| is_cell_start(k)));
    }

    /// A large young array with a mapping of its own is named by an old cell at
    /// t0, dropped, and freed by a young collection inside the cycle. The
    /// marker takes the dropped word from the log after the mapping is gone.
    #[test]
    fn a_logged_word_may_name_a_mapping_that_is_gone() {
        set_verify(false);
        cmark::configure(true, 0, 0);
        cmark::end_by_row_in_tests();
        let mut h = CmHost::default();
        let (p, kids) = family();
        h.roots.push(p);
        let big = super::young(2 * REGION, false);
        init(kids[0], 1, big);
        assert!(cmark::request_start());
        collect_young(&mut h);
        put(kids[0], 1, 0);
        assert!(contains(big), "alive until a young collection judges it");
        collect_young(&mut h);
        assert!(!contains(big), "its mapping is gone");
        assert!(cmark::phase() == cmark::Phase::Marking);
        cmark::run_to_end(0);
        collect_end(&mut h);
        sweep::finish(&mut |_| {});
        assert!(kids.iter().all(|&k| is_cell_start(k)));
    }

    /// Plain object: a slot is overwritten; the old value lives on in a "register".
    #[test]
    fn store_into_an_old_object() {
        for j in [0, W - 1] {
            every_k(0, false, &mut |h, p, kids| {
                put(p, j, kids[(j + 1) % W]);
                h.roots.push(kids[j]);
            });
        }
    }

    /// Hide in a new object: the loaded reference moves to a cell born after t0.
    #[test]
    fn store_then_hide_in_a_new_object() {
        every_k(0, false, &mut |h, p, kids| {
            let n = super::young(TOTAL, false);
            init(n, 0, kids[W - 1]);
            put(p, W - 1, 0);
            h.roots.push(n);
        });
    }

    /// Array growth: a new cell, the source range logged, the copy, the owner slot swapped.
    #[test]
    fn grow_to_a_new_cell() {
        every_k(0, false, &mut |_, p, kids| {
            let (a, n) = (kids[0], super::young(TOTAL + 64, false));
            log_range(a, 0, W);
            init(n, 0, get(a, 0));
            unsafe { *(slot(a, 0) as *mut usize) = 0 };
            put(p, 0, n);
        });
    }

    /// Truncate: the dropped range is logged first; a dropped element lives on in a register.
    #[test]
    fn truncate_logs_the_dropped_range() {
        every_k(0, false, &mut |h, p, kids| {
            log_range(p, W / 2, W - W / 2);
            for i in W / 2..W {
                unsafe { *(slot(p, i) as *mut usize) = 0 };
            }
            h.roots.push(kids[W - 1]);
        });
    }

    /// Delete with a left shift inside the cell: the moved range is logged first.
    #[test]
    fn delete_shifts_left_after_logging() {
        every_k(0, false, &mut |_, p, _| {
            log_range(p, 0, W);
            for i in 0..W - 1 {
                unsafe { *(slot(p, i) as *mut usize) = read(p, i + 1) };
            }
            unsafe { *(slot(p, W - 1) as *mut usize) = 0 };
        });
    }

    /// Promotion while the cycle runs: the promoted cell is born marked.
    #[test]
    fn promote_during_the_cycle() {
        every_k(0, true, &mut |h, _, _| {
            collect_young(h);
        });
    }

    /// Old birth while the cycle runs: born marked, and what it names is kept by the log.
    #[test]
    fn old_birth_during_the_cycle() {
        every_k(0, false, &mut |h, p, kids| {
            let n = born_old(TOTAL, false);
            init(n, 0, kids[W - 1]);
            put(p, W - 1, 0);
            h.roots.push(n);
        });
    }

    /// Map/Set shape: header -> store cell -> entries; a rehash swaps in a new old store.
    #[test]
    fn rehash_to_a_new_store() {
        every_k(0, false, &mut |_, p, kids| {
            let (old_store, n) = (kids[1], born_old(TOTAL, false));
            log_range(old_store, 0, W);
            init(n, 3, get(old_store, 0));
            put(p, 1, n);
        });
    }

    /// The log chunk is flushed by the termination test: one word logged after the stack is empty.
    #[test]
    fn a_word_logged_at_the_end_is_marked() {
        cycle(
            0,
            0,
            &mut |h, _, kids| {
                let g = get(kids[0], 0);
                put(kids[0], 0, 0);
                h.roots.push(g);
            },
            false,
        );
    }

    // The sabotage words: each makes the equality check fail.
    #[test]
    #[should_panic(expected = "missed by the marker")]
    fn sabotage_nostart_is_caught() {
        cycle(0, SAB_NOSTART, &mut |_, _, _| {}, false);
    }
    #[test]
    #[should_panic(expected = "missed by the marker")]
    fn sabotage_noyoungsnap_is_caught() {
        cycle(0, SAB_NOYOUNGSNAP, &mut |_, _, _| {}, true);
    }
    #[test]
    #[should_panic(expected = "missed by the marker")]
    fn sabotage_nobornmark_is_caught_by_a_promotion() {
        cycle(0, SAB_NOBORNMARK, &mut |h, _, _| collect_young(h), true);
    }
    #[test]
    #[should_panic(expected = "missed by the marker")]
    fn sabotage_nobornmark_is_caught_by_an_old_birth() {
        cycle(
            0,
            SAB_NOBORNMARK,
            &mut |h, _, _| h.roots.push(born_old(TOTAL, false)),
            false,
        );
    }
    #[test]
    #[should_panic(expected = "missed by the marker")]
    fn sabotage_earlyend_is_caught() {
        // Nothing is scanned yet; a slot is cleared: its old word is in the
        // unflushed chunk only, and the marker later reads the cleared slot.
        cycle(
            0,
            SAB_EARLYEND,
            &mut |h, _, kids| {
                let g = get(kids[0], 0);
                put(kids[0], 0, 0);
                h.roots.push(g);
            },
            false,
        );
    }
    /// The hand-over drops the chunk: the cleared slot's old word never reaches the marker.
    #[test]
    #[should_panic(expected = "missed by the marker")]
    fn sabotage_nolog_is_caught() {
        cycle(
            0,
            SAB_NOLOG,
            &mut |h, _, kids| {
                let g = get(kids[0], 0);
                put(kids[0], 0, 0);
                h.roots.push(g);
            },
            false,
        );
    }
    /// CHECK=3: the cleared slot's old value is DROPPED by the program, so no trace at the
    /// end can miss it; the t0 copy still shows the overwrite whose log entry was lost.
    #[test]
    fn t0_copy_catches_a_dropped_word_without_a_log_entry() {
        for (sab, want) in [(0, false), (SAB_NOLOG, true), (SAB_EARLYEND, true)] {
            set_verify(false);
            cmark::configure(true, 3, sab);
            let mut h = CmHost::default();
            let (p, kids) = family();
            h.roots.push(p);
            assert!(cmark::request_start());
            collect_young(&mut h);
            assert!(cmark::phase() == cmark::Phase::Marking);
            let before = cmark::t0_violations();
            put(kids[0], 0, 0);
            cmark::run_to_end(0);
            assert!(cmark::phase() == cmark::Phase::Done);
            collect_full(&mut h);
            assert_eq!(
                cmark::t0_violations() != before,
                want,
                "sabotage word {sab}"
            );
        }
    }
    /// M2: a word shaped like a reference to a slot that holds no old cell.
    #[test]
    #[should_panic(expected = "fmark on a cell that is not old")]
    fn sabotage_novalidate_is_caught() {
        cycle(0, SAB_NOVALIDATE, &mut |_, _, _| {}, false);
    }
    /// The same fixture with validation on: the stale word is dropped.
    #[test]
    fn a_stale_word_is_not_followed() {
        cycle(0, 0, &mut |_, _, _| {}, false);
    }
}

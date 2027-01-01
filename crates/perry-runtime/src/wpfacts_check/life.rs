//! Check mode for lifetime claims (LIFE G1, `PERRY_VERIFY_FACTS=1`).
//!
//! The compiler's census claims that no pointer to a birth exists after its
//! death point: a `frame` local at the end of its scope or at a return, an
//! argument birth after a call whose callee drops it. Each death puts the
//! object's address into a claim table (this build only).
//!
//! THE RULE. A synchronous collection of a check build reads the native stack
//! last (`gc/cycle.rs`, `life_split`). When the trace of all other roots has
//! ended, a mark is a reference that the program or the runtime holds: module
//! variables, registered roots, pins, and every object they reach. A claimed
//! object that a full collection has marked there is a wrong claim
//! ([`roots_marked`]): one JSON line names the holder, exit 86. A claim
//! resting on a bet writes the same line with marker `PERRY_BET_FAILED` once
//! per site and the program continues. A young collection takes every old
//! object as alive, dead ones included, so a mark there is a suspicion, and a
//! full right after it decides.
//!
//! A claim leaves the table when a collection frees its object
//! ([`swept`]): nothing at all named it, the claim held. Nothing moves, so
//! a claim keeps its address until then and every later collection asks again.
//!
//! The exact check at death: the first death of each claim site and every
//! Nth after it force a collection (N from the compile,
//! `PERRY_VERIFY_FACTS_LIFE_EVERY`). An argument birth is registered before
//! the call (`perry_verify_facts_life_arg`); the call's normal return
//! declares it dead.
//!
//! What is not checked (missed, never wrong):
//! * An object that only a word of the native stack names, or an object that
//!   only such a word keeps alive. Compiled code has no root records, so the
//!   word may be a live local or a leftover of a finished call (the check's
//!   own caller holds one), and it proves nothing. A wrong claim whose only
//!   holder is a local of a running function is therefore not reported; it is
//!   counted (`stack_only`: claims a collection left in that state, `open`:
//!   claims still in the table at exit).
//! * An untagged word of a runtime handle buffer: an address only by its form.
//! * A holder that a weak table keeps for its live key (marked after the trace).
//! * Claims alive in a full that runs in steps beside the program: its marks
//!   may be older than the death. It frees and never reports.
//! * Deaths on a throw edge (no death call runs).
use std::cell::RefCell;
use std::collections::HashMap;

use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum State {
    /// An argument birth the call still holds; its token.
    Pending(u64),
    Dead,
    /// A sampled birth of the lifetime measurement (`life_measure`): its
    /// sample index.
    Probe(u32),
}

#[derive(Clone, Copy)]
pub(super) struct Claim {
    pub(super) site: u64,
    pub(super) len: usize,
    /// The object is old: only a full collection decides it.
    pub(super) old: bool,
    /// The running collection marked it before the stack scan.
    pub(super) held: bool,
    /// Counted in `STACK_ONLY`.
    pub(super) counted: bool,
    pub(super) state: State,
}

#[derive(Default)]
pub(super) struct Table {
    /// The lifetime measurement's state (`life_measure`).
    pub(super) measure: super::life_measure::Measure,
    /// User address -> claim.
    pub(super) claims: HashMap<usize, Claim>,
    /// A claimed object was marked before the stack scan of a collection that
    /// does not decide it, or is old: the next exact check runs a full.
    suspect: bool,
    /// The running collection asked every claim before its stack scan.
    asked: bool,
    /// The exact check's own full runs: it records the holders and reports.
    deciding: bool,
    /// What that full found, reported when it has ended.
    found: Vec<Finding>,
    /// Token -> user address of a pending argument birth.
    tokens: HashMap<u64, usize>,
    next_token: u64,
    /// Deaths per site, for the sampled exact check.
    per_site: HashMap<u64, u64>,
    /// Bet sites already reported.
    bets_reported: std::collections::HashSet<u64>,
}

/// A claimed object that a root or another object holds.
struct Finding {
    claim: Claim,
    addr: usize,
    holder: Holder,
}

/// The holder of a claimed object: the walk phase that marked it
/// (`worklist_drain`: the trace of another object), and the phase of the root
/// its chain starts at.
#[derive(Clone, Copy)]
struct Holder {
    phase: &'static str,
    root: &'static str,
}

/// Run totals, printed at exit (`PERRY_VERIFY_FACTS_LIFE_REPORT`): plain
/// statics, because the exit handler runs after thread-locals are gone.
mod totals {
    use std::sync::atomic::AtomicU64;
    pub(super) static DEATHS: AtomicU64 = AtomicU64::new(0);
    pub(super) static UNBORN: AtomicU64 = AtomicU64::new(0);
    pub(super) static NOT_TRACKED: AtomicU64 = AtomicU64::new(0);
    pub(super) static EXACT: AtomicU64 = AtomicU64::new(0);
    pub(super) static CHECKED: AtomicU64 = AtomicU64::new(0);
    pub(super) static STACK_ONLY: AtomicU64 = AtomicU64::new(0);
    pub(super) static DIED_IN_CALL: AtomicU64 = AtomicU64::new(0);
    pub(super) static BETS_FAILED: AtomicU64 = AtomicU64::new(0);
    /// Claims in the tables now.
    pub(super) static OPEN: AtomicU64 = AtomicU64::new(0);
}

fn bump(c: &std::sync::atomic::AtomicU64, n: u64) {
    c.fetch_add(n, std::sync::atomic::Ordering::Relaxed);
}

fn get(c: &std::sync::atomic::AtomicU64) -> u64 {
    c.load(std::sync::atomic::Ordering::Relaxed)
}

crate::perry_thread_local! {
    static TABLE: RefCell<Option<Table>> = const { RefCell::new(None) };
}

pub(super) fn with<R>(f: impl FnOnce(&mut Table) -> R) -> Option<R> {
    TABLE.with(|t| t.borrow_mut().as_mut().map(f))
}

/// The ONE predicate of "alive at a boundary" that a synchronous full decides,
/// shared by the lifetime probes (`life_measure.rs`) and the regions
/// (`life_regions.rs`): the full's mark (or a pin) on the object at user
/// address `addr`. Read between the full's mark propagation and its sweep.
pub(super) fn full_alive(addr: usize) -> bool {
    unsafe { crate::value::addr_class::try_read_gc_header(addr) }
        .is_some_and(|h| unsafe { crate::gc::mark_state::is_marked_or_pinned(h) })
}

/// Does a probe's young collection decide "alive at the boundary" by itself?
/// Only for a holder it knows to be alive (0..=3: frame, outer frame, shadow
/// stack, global). It treats every old object as alive, and what it marked may
/// hang on a dead, not yet collected old object (LIFE I3f); it records no
/// holder, so every reach is 6 (`other`) and the probe confirms it with a
/// synchronous full. The ONE predicate of both probes.
/// `PERRY_FACTS_SABOTAGE=lifeminor` (negative control) keeps every minor verdict.
pub(super) fn minor_decides(holder: u8) -> bool {
    static SABOTAGE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    holder <= 3
        || *SABOTAGE
            .get_or_init(|| std::env::var("PERRY_FACTS_SABOTAGE").as_deref() == Ok("lifeminor"))
}

/// Is the object at user address `addr` private key/attribute storage of a
/// shape (`GC_FLAG_SHAPE_SHARED`, gc/types.rs)? Engine metadata, never a JS
/// value: the shape table re-mints such a list after a full pruned its shape
/// and its carrier gate holds the list while no JS reference exists (LIFE I3d),
/// so it is never part of a region's inside set. A census birth of compiled
/// code (a lifetime sample) is a JS value and never such storage.
/// `PERRY_FACTS_SABOTAGE=lifemeta` (negative control) counts it as a JS value.
pub(super) fn engine_metadata(addr: usize) -> bool {
    static SABOTAGE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *SABOTAGE.get_or_init(|| std::env::var("PERRY_FACTS_SABOTAGE").as_deref() == Ok("lifemeta"))
    {
        return false;
    }
    unsafe { crate::value::addr_class::try_read_gc_header(addr) }
        .is_some_and(|h| h.gc_flags & crate::gc::GC_FLAG_SHAPE_SHARED != 0)
}

/// The first death of the run installs the table and the collector hooks:
/// only these check-build entries reach it, so a release program references
/// no installer.
pub(super) fn ensure() {
    if TABLE.with(|t| t.borrow().is_none()) {
        install();
    }
}

/// The user address of a boxed pointer to a cell of this thread's page heap.
fn cell_addr(bits: u64) -> Option<usize> {
    if bits & TAG_MASK != POINTER_TAG {
        return None;
    }
    let addr = (bits & POINTER_MASK) as usize;
    (addr > crate::gc::GC_HEADER_SIZE
        && crate::pheap::is_cell_start(addr - crate::gc::GC_HEADER_SIZE))
    .then_some(addr)
}

/// Is the cell at user address `addr` young after the running collection (at
/// rest: is it young now)?
pub(super) fn stays_young(addr: usize) -> bool {
    crate::pheap::stays_young((addr - crate::gc::GC_HEADER_SIZE) as *mut u8)
}

/// Installs the table and the collector hooks.
fn install() {
    TABLE.with(|t| *t.borrow_mut() = Some(Table::default()));
    crate::gc::diagnostic_hooks::install_life(roots_marked, swept);
    crate::gc::diagnostic_hooks::install_life_full(super::life_measure::full_marked);
    static AT_EXIT: std::sync::Once = std::sync::Once::new();
    AT_EXIT.call_once(|| unsafe {
        libc::atexit(totals_at_exit);
    });
}

/// The trace of every root but the native stack has ended, in one pause with
/// the root scan: a claimed object it marked is held.
fn roots_marked(young: bool) {
    super::life_regions::roots_marked(young);
    let _ = with(|t| {
        bump(&totals::CHECKED, 1);
        let mut probes: Vec<(usize, u32)> = Vec::new();
        let mut held: Vec<usize> = Vec::new();
        t.asked = true;
        for (&addr, claim) in &mut t.claims {
            claim.held = false;
            // An old object carries its mark through a young collection.
            if (young && claim.old) || !full_alive(addr) {
                continue;
            }
            match claim.state {
                State::Pending(_) => {}
                State::Probe(i) => probes.push((addr, i)),
                State::Dead => {
                    claim.held = true;
                    held.push(addr);
                }
            }
        }
        for (addr, i) in probes {
            super::life_measure::rooted(t, i, addr, young);
        }
        if !t.deciding || young {
            t.suspect |= !held.is_empty();
            return;
        }
        for addr in held {
            // No holder on record: a word that is an address only by its form.
            let Some(holder) = holder_of(addr) else {
                if let Some(claim) = t.claims.get_mut(&addr) {
                    claim.held = false;
                }
                continue;
            };
            if let Some(claim) = t.claims.remove(&addr) {
                t.found.push(Finding {
                    claim,
                    addr,
                    holder,
                });
            }
        }
    });
}

/// The recorded holder of the object at user address `addr` in the deciding
/// full: `None` when its chain starts at an untagged word of a handle buffer.
fn holder_of(addr: usize) -> Option<Holder> {
    use crate::gc::life_why;
    let first = life_why::get(addr - crate::gc::GC_HEADER_SIZE);
    let mut root = first;
    // Each object is marked once, by one that was marked before it.
    while let Some(why) = root
        && why.parent != 0
    {
        root = life_why::get(why.parent);
    }
    let root = root.map_or("unrecorded", |w| w.phase);
    if root == life_why::RAW_HELD_WORD {
        return None;
    }
    let phase = match first {
        Some(w) if w.parent != 0 => "worklist_drain",
        _ => root,
    };
    Some(Holder { phase, root })
}

/// The page pass of the running collection comes next: it frees every claimed
/// object without a mark.
fn swept(young: bool) {
    super::life_regions::swept(young);
    let _ = with(|t| {
        let mut died: Vec<(usize, u32)> = Vec::new();
        let mut aged: Vec<(usize, u32)> = Vec::new();
        let asked = std::mem::take(&mut t.asked);
        let mut stack_only = 0;
        let mut suspect = false;
        t.claims.retain(|&addr, claim| {
            if !full_alive(addr) {
                if let State::Probe(i) = claim.state {
                    died.push((addr, i));
                }
                return false;
            }
            // Every object a full keeps is old after it.
            let old = !young || !stays_young(addr);
            if old && let State::Probe(i) = claim.state {
                aged.push((addr, i));
            }
            if claim.state == State::Dead {
                // A young collection does not ask about an old object.
                if asked && !claim.held && !claim.counted && !(young && claim.old) {
                    claim.counted = true;
                    stack_only += 1;
                }
                // Aged under a young collection: no full has looked at it yet.
                suspect |= young && old && !claim.old;
            }
            claim.old = old;
            true
        });
        for (addr, i) in died {
            super::life_measure::died(t, i, addr);
        }
        for (addr, i) in aged {
            super::life_measure::aged(t, i, addr);
        }
        bump(&totals::STACK_ONLY, stack_only);
        if t.deciding && !young {
            t.suspect = false;
        }
        t.suspect |= suspect;
        totals::OPEN.store(t.claims.len() as u64, std::sync::atomic::Ordering::Relaxed);
    });
}

/// The exact check: a young collection, and where it leaves a suspicion a full
/// that decides it. Called where the program may collect.
fn check_now() {
    let count = crate::gc::diagnostic_hooks::life_collection_count;
    let before = count();
    crate::gc::gc_collect_minor();
    // Refused or deferred here: the claims wait for the next check.
    if count() == before || with(|t| t.suspect) != Some(true) {
        return;
    }
    let _ = with(|t| t.deciding = true);
    crate::gc::life_why::arm(true);
    crate::gc::life_collect_full();
    crate::gc::life_why::arm(false);
    let found = with(|t| {
        t.deciding = false;
        std::mem::take(&mut t.found)
    })
    .unwrap_or_default();
    for f in found {
        if report(f.claim, f.addr, f.holder, get(&totals::DEATHS)) {
            bump(&totals::BETS_FAILED, 1);
        }
    }
}

/// Writes the claim's violation line. A bet's line is written once per site
/// and the program continues (returns true); a proven claim exits 86.
fn report(claim: Claim, addr: usize, holder: Holder, deaths: u64) -> bool {
    let metadata = unsafe { std::slice::from_raw_parts(claim.site as *const u8, claim.len) };
    let bet = metadata.windows(12).any(|w| w == b"\"proof\":\"bet");
    if bet {
        // One line per claim site: its module, offset, birth and death kind
        // (a site unrolled or copied by the lowering is still one site).
        let id = site_identity(metadata);
        let first = with(|t| t.bets_reported.insert(id)).unwrap_or(true);
        if !first {
            return true;
        }
    }
    let mut line = String::from_utf8_lossy(metadata).into_owned();
    if bet {
        line = line.replacen("PERRY_FALSE_PROOF", "PERRY_BET_FAILED", 1);
    }
    line.push_str(&format!(",\"observed_receiver\":{{\"addr\":{addr}}}"));
    line.push_str(&format!(
        ",\"holder\":{{\"phase\":\"{}\",\"root\":\"{}\"}},\"collection\":\"full\"",
        holder.phase, holder.root
    ));
    line.push_str(&format!(",\"deaths_executed\":{deaths}}}\n"));
    write_stderr(line.as_bytes());
    if bet {
        return true;
    }
    #[cfg(test)]
    {
        tests::VIOLATIONS.with(|v| v.borrow_mut().push((addr, holder.phase, holder.root)));
        false
    }
    #[cfg(not(test))]
    unsafe {
        libc::_exit(86)
    }
}

fn site_identity(metadata: &[u8]) -> u64 {
    use std::hash::{Hash, Hasher};
    let text = String::from_utf8_lossy(metadata);
    let field = |name: &str| {
        text.find(name)
            .map(|i| {
                let rest = &text[i + name.len()..];
                rest[..rest.find([',', '}']).unwrap_or(rest.len())].to_string()
            })
            .unwrap_or_default()
    };
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (
        field("\"module\":"),
        field("\"byte_offset\":"),
        field("\"key\":"),
        field("\"at\":"),
    )
        .hash(&mut h);
    h.finish()
}

fn write_stderr(mut rest: &[u8]) {
    while !rest.is_empty() {
        let n = unsafe {
            libc::write(
                2,
                rest.as_ptr().cast(),
                rest.len().min(i32::MAX as usize) as _,
            )
        };
        if n > 0 {
            rest = &rest[n as usize..];
        } else if n < 0 && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted
        {
            continue;
        } else {
            break;
        }
    }
}

/// One death: claim the object, and on the sampled deaths check it exactly
/// now.
fn die(addr: Option<usize>, site: i64, len: i64, every: i64) {
    CHECKS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let force = with(|t| {
        bump(&totals::DEATHS, 1);
        let Some(addr) = addr else {
            bump(&totals::NOT_TRACKED, 1);
            return false;
        };
        let old = !stays_young(addr);
        t.claims.insert(
            addr,
            Claim {
                site: site as u64,
                len: len as usize,
                old,
                held: false,
                counted: false,
                state: State::Dead,
            },
        );
        let n = t.per_site.entry(site as u64).or_insert(0);
        let force = *n % (every.max(1) as u64) == 0;
        *n += 1;
        if force {
            bump(&totals::EXACT, 1);
            t.suspect |= old;
        }
        force
    })
    .unwrap_or(false);
    if force {
        check_now();
    }
}

/// A `frame` local's object dies (`kind` 0: an unset slot is a binding
/// that was never born on this path).
#[unsafe(no_mangle)]
pub extern "C" fn perry_verify_facts_life_dead(
    bits: i64,
    kind: i64,
    every: i64,
    site: i64,
    len: i64,
) {
    ensure();
    let bits = bits as u64;
    if bits & TAG_MASK != POINTER_TAG {
        if kind == 0 {
            bump(&totals::UNBORN, 1);
        }
        return;
    }
    die(cell_addr(bits), site, len, every);
}

/// An argument birth the next call drops: registered, the call holds it.
#[unsafe(no_mangle)]
pub extern "C" fn perry_verify_facts_life_arg(bits: i64) -> i64 {
    ensure();
    let Some(addr) = cell_addr(bits as u64) else {
        bump(&totals::NOT_TRACKED, 1);
        return 0;
    };
    with(|t| {
        t.next_token += 1;
        let token = t.next_token;
        t.claims.insert(
            addr,
            Claim {
                site: 0,
                len: 0,
                old: !stays_young(addr),
                held: false,
                counted: false,
                state: State::Pending(token),
            },
        );
        t.tokens.insert(token, addr);
        token as i64
    })
    .unwrap_or(0)
}

/// The call returned normally: its dropped argument dies.
#[unsafe(no_mangle)]
pub extern "C" fn perry_verify_facts_life_arg_dead(token: i64, every: i64, site: i64, len: i64) {
    if token == 0 {
        return;
    }
    ensure();
    let addr = with(|t| {
        let addr = t.tokens.remove(&(token as u64));
        match addr {
            Some(a)
                if t.claims
                    .get(&a)
                    .is_some_and(|c| c.state == State::Pending(token as u64)) =>
            {
                t.claims.remove(&a);
                Some(a)
            }
            _ => {
                bump(&totals::DIED_IN_CALL, 1);
                None
            }
        }
    })
    .flatten();
    if addr.is_some() {
        die(addr, site, len, every);
    }
}

extern "C" fn totals_at_exit() {
    let line = Some(format!(
        "{{\"marker\":\"PERRY_LIFE_TOTALS\",\"deaths_executed\":{},\"exact_at_death\":{},\"collections_checked\":{},\"unborn\":{},\"not_tracked\":{},\"stack_only\":{},\"open\":{},\"died_in_call\":{},\"bets_failed\":{},\"violations\":0}}\n",
        get(&totals::DEATHS),
        get(&totals::EXACT),
        get(&totals::CHECKED),
        get(&totals::UNBORN),
        get(&totals::NOT_TRACKED),
        get(&totals::STACK_ONLY),
        get(&totals::OPEN),
        get(&totals::DIED_IN_CALL),
        get(&totals::BETS_FAILED)
    ));
    if let Some(line) = line
        && std::env::var_os("PERRY_VERIFY_FACTS_LIFE_REPORT").is_some()
    {
        write_stderr(line.as_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_non_pointer_frame_death_is_unborn_and_claims_nothing() {
        install_table_only();
        let before = get(&totals::UNBORN);
        perry_verify_facts_life_dead(0x7FFC_0000_0000_0001u64 as i64, 0, 1, 0, 0);
        assert_eq!(get(&totals::UNBORN), before + 1);
        assert_eq!(with(|t| t.claims.len()), Some(0));
    }

    #[test]
    fn an_unregistered_token_claims_nothing() {
        install_table_only();
        let before = get(&totals::DIED_IN_CALL);
        perry_verify_facts_life_arg_dead(7, 1, 0, 0);
        assert_eq!(get(&totals::DIED_IN_CALL), before + 1);
        assert_eq!(with(|t| t.claims.len()), Some(0));
    }

    fn install_table_only() {
        TABLE.with(|t| *t.borrow_mut() = Some(Table::default()));
    }

    thread_local! {
        /// (address, holder phase, root phase) of each violation: the test
        /// build notes what a program exits 86 for.
        pub(super) static VIOLATIONS: RefCell<Vec<(usize, &'static str, &'static str)>> =
            const { RefCell::new(Vec::new()) };
    }

    const SITE: &[u8] = b"{\"marker\":\"PERRY_FALSE_PROOF\",\"proof\":\"proven\"";
    const BET: &[u8] = b"{\"marker\":\"PERRY_FALSE_PROOF\",\"proof\":\"bet:1\"";

    fn boxed(user: *mut u8) -> u64 {
        POINTER_TAG | user as u64
    }

    fn object() -> u64 {
        boxed(crate::object::js_object_alloc(0, 1) as *mut u8)
    }

    /// `bits` dies at a claim site that is checked at every death.
    fn dies(site: &'static [u8], bits: u64) -> Vec<(usize, &'static str, &'static str)> {
        ensure();
        VIOLATIONS.with(|v| v.borrow_mut().clear());
        perry_verify_facts_life_dead(bits as i64, 0, 1, site.as_ptr() as i64, site.len() as i64);
        VIOLATIONS.with(|v| v.borrow().clone())
    }

    fn claimed(bits: u64) -> bool {
        with(|t| t.claims.contains_key(&((bits & POINTER_MASK) as usize))) == Some(true)
    }

    fn global(bits: u64) -> &'static mut u64 {
        let slot = Box::leak(Box::new(bits));
        crate::gc::js_gc_register_global_root(slot as *const u64 as i64);
        slot
    }

    /// What the root walk calls a registered global root (`MutableRootSlotKind`).
    const GLOBAL_ROOT: &str = "mutable_root_slots/global_root";

    /// The stack is read by every collection, as in a program.
    fn as_a_program() {
        crate::gc::initialize_runtime_fixture();
        crate::pheap::scan::test_force_scan();
    }

    #[test]
    fn a_dead_object_in_a_global_root_is_a_violation() {
        as_a_program();
        let bits = object();
        let slot = global(bits);
        let seen = dies(SITE, bits);
        *slot = 0;
        assert_eq!(seen.len(), 1, "one wrong claim, one report");
        assert_eq!(seen[0].0, (bits & POINTER_MASK) as usize);
        assert_eq!(seen[0].1, GLOBAL_ROOT);
    }

    #[test]
    fn a_dead_object_in_a_held_object_is_a_violation() {
        as_a_program();
        let arr = crate::array::js_array_alloc(4);
        let slot = global(boxed(arr as *mut u8));
        let bits = object();
        crate::array::js_array_push_f64(arr, f64::from_bits(bits));
        let seen = dies(SITE, bits);
        *slot = 0;
        assert_eq!(seen.len(), 1);
        assert_eq!((seen[0].1, seen[0].2), ("worklist_drain", GLOBAL_ROOT));
    }

    #[test]
    fn an_old_dead_object_is_checked_too() {
        as_a_program();
        let bits = object();
        let slot = global(bits);
        crate::gc::life_collect_full();
        assert!(!stays_young((bits & POINTER_MASK) as usize));
        let seen = dies(SITE, bits);
        *slot = 0;
        assert_eq!(seen.len(), 1);
    }

    /// The object dies while a dead old object still names it: a young
    /// collection marks it, the full does not.
    #[test]
    fn a_dead_old_holder_is_no_violation() {
        as_a_program();
        crate::pheap::scan::test_blind_scan();
        let arr = crate::array::js_array_alloc(4);
        let slot = global(boxed(arr as *mut u8));
        crate::gc::life_collect_full();
        let bits = object();
        crate::array::js_array_push_f64(arr, f64::from_bits(bits));
        *slot = 0;
        assert_eq!(dies(SITE, bits), vec![]);
        assert!(!claimed(bits), "the full freed both");
    }

    #[test]
    fn a_dead_object_without_a_holder_is_freed_and_leaves_the_table() {
        as_a_program();
        crate::pheap::scan::test_blind_scan();
        let bits = object();
        assert_eq!(dies(SITE, bits), vec![]);
        assert!(!claimed(bits));
    }

    /// The named gap: a local of a running function is a stack word, and a
    /// stack word proves nothing. The claim stays open, in every collection.
    #[test]
    fn a_stack_word_is_no_violation_and_leaves_the_claim_open() {
        as_a_program();
        let local = std::hint::black_box([object()]);
        let before = get(&totals::STACK_ONLY);
        assert_eq!(dies(SITE, local[0]), vec![]);
        assert!(get(&totals::STACK_ONLY) > before, "counted, not silent");
        assert!(claimed(local[0]));
        crate::gc::life_collect_full();
        assert!(claimed(local[0]));
        // The holder becomes one that proves the claim wrong.
        let slot = global(local[0]);
        // It is old now, and a young collection asks about no old object: the next claim
        // that a root holds brings the full that decides every open one.
        let other = object();
        let held = global(other);
        let seen = dies(SITE, other);
        (*slot, *held) = (0, 0);
        assert_eq!(seen.len(), 2);
        assert!(seen.contains(&((local[0] & POINTER_MASK) as usize, GLOBAL_ROOT, GLOBAL_ROOT)));
        std::hint::black_box(&local);
    }

    #[test]
    fn a_bet_is_reported_once_and_the_program_goes_on() {
        as_a_program();
        let before = get(&totals::BETS_FAILED);
        let (a, b) = (object(), object());
        let (sa, sb) = (global(a), global(b));
        assert_eq!(dies(BET, a), vec![]);
        assert_eq!(dies(BET, b), vec![]);
        *sa = 0;
        *sb = 0;
        assert!(get(&totals::BETS_FAILED) >= before + 2);
        assert_eq!(with(|t| t.bets_reported.len()), Some(1));
    }

    #[test]
    fn a_dropped_argument_is_claimed_when_its_call_returns() {
        as_a_program();
        let bits = object();
        let slot = global(bits);
        ensure();
        let token = perry_verify_facts_life_arg(bits as i64);
        crate::gc::gc_collect_minor();
        VIOLATIONS.with(|v| v.borrow_mut().clear());
        perry_verify_facts_life_arg_dead(token, 1, SITE.as_ptr() as i64, SITE.len() as i64);
        *slot = 0;
        assert_eq!(VIOLATIONS.with(|v| v.borrow().len()), 1);
    }
}

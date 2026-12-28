//! A property name only a weak name table holds must survive the full cycle
//! that is marking when the program spells it again.
//!
//! The atom index and the intern cache hold names weakly, so a name nothing
//! else references is white at the snapshot. A lookup turns it into a strong
//! reference through a pure read, which neither the SATB log nor
//! allocate-black observes. While this agent's full cycle marks, the lookups
//! find their tables empty and take their out-of-line arm, which shades the
//! name it returns.

use super::super::*;
use super::support::*;
use crate::StringHeader;
use crate::object::key_bytes_hash;
use crate::string::{
    key_word_atom, key_word_atom_indexed, property_atom_from_bytes, short_key_atom,
    short_key_atom_indexed,
};

const NUMBER: u64 = 0x4045_0000_0000_0000; // 42.0

fn is_marked(user: usize) -> bool {
    unsafe { crate::gc::mark_state::is_marked(header_from_user_ptr(user as *const u8)) }
}

fn hash_of(name: &[u8]) -> u64 {
    key_bytes_hash(name.as_ptr(), name.len())
}

fn heap_string(name: &[u8]) -> *mut StringHeader {
    crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32)
}

/// This agent's atom index, as a compiled site's probe reaches it.
unsafe fn agent_index() -> *const u8 {
    crate::object::shapes::dir_atoms(crate::object::shapes::ordinary_dir_addr())
}

/// A five-byte-or-shorter name's inline word.
fn short_word(name: &[u8]) -> u64 {
    let mut word = [0u8; 8];
    word[..name.len()].copy_from_slice(name);
    u64::from_le_bytes(word)
}

unsafe fn short_indexed(name: &[u8]) -> *const StringHeader {
    let (len, word) = (name.len() as u32, short_word(name));
    short_key_atom_indexed(agent_index(), len, word, hash_of(name))
}

/// A full cycle parked while it marks: a rooted receiver already traced, and
/// an old chain behind it still white.
struct Window {
    state: Option<GcCycleState>,
    receiver: *mut crate::object::ObjectHeader,
    roots: [*mut u64; 2],
    _reset: ShadowAndGlobalRootResetGuard,
    _scan: ConservativeScanDisabledGuard,
    _triggers: GcTriggerThresholdTestGuard,
}

impl Window {
    /// `names` are white names the caller made before the snapshot.
    unsafe fn open(names: impl FnOnce() -> Vec<usize>) -> (Self, Vec<usize>) {
        let triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let scan = ConservativeScanDisabledGuard::new();
        reset_global_roots();
        let reset = ShadowAndGlobalRootResetGuard;
        let receiver = crate::object::js_object_alloc(0, 0);
        let mut next = NUMBER;
        let mut tail = 0usize;
        for i in 0..256 {
            let (link, fields) = alloc_old_test_object(1);
            fields.write(next);
            next = ptr_bits(link as usize);
            if i == 0 {
                tail = link as usize;
            }
        }
        let roots = [ptr_bits(receiver as usize), next].map(|bits| {
            let root = Box::into_raw(Box::new(bits));
            js_gc_register_global_root(root as i64);
            root
        });
        let names = names();
        let before: Vec<(Option<crate::pheap::Gen>, bool)> = names
            .iter()
            .map(|&name| (cell_generation(name), is_marked(name)))
            .collect();
        let mut state = GcCycleState::new_full(GcTriggerSnapshot {
            kind: GcTriggerKind::Manual,
            steps_before: Some(GcStepSnapshot::current()),
        });
        state.set_progress_kind(GcProgressKind::NormalIncremental);
        for _ in 0..100_000 {
            if satb_marking() && is_marked(receiver as usize) {
                break;
            }
            state.step(GcWorkBudget::bounded(1));
        }
        for _ in 0..8 {
            state.step(GcWorkBudget::bounded(1));
        }
        assert!(
            satb_marking() && is_marked(receiver as usize) && !is_marked(tail),
            "premise: the cycle still marks and the receiver is behind it"
        );
        // An old cell carries its mark between collections and a full's mark
        // starts by clearing it: old is read before the cycle, white inside it.
        for (&name, &(generation, _)) in names.iter().zip(&before) {
            assert!(
                generation == Some(crate::pheap::Gen::Old) && !is_marked(name),
                "premise: the name is old and white (generation {generation:?} before the cycle)"
            );
        }
        let window = Self {
            state: Some(state),
            receiver,
            roots,
            _reset: reset,
            _scan: scan,
            _triggers: triggers,
        };
        (window, names)
    }

    fn finish(&mut self) {
        let _ = self.state.take().expect("open cycle").run_to_completion();
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        self.state = None;
        for root in self.roots {
            drop(unsafe { Box::from_raw(root) });
        }
    }
}

fn on_fresh_agent(body: unsafe fn()) {
    std::thread::spawn(move || unsafe { body() })
        .join()
        .expect("the weak-name fixture thread must not panic");
}

fn assert_kept(atom: usize) {
    assert!(
        heap_objects().contains(&atom),
        "the sweep freed a name the program looked up while the cycle marked"
    );
}

unsafe fn atom(name: &[u8]) -> Vec<usize> {
    vec![property_atom_from_bytes(name) as usize]
}

#[test]
fn a_weak_name_added_to_a_keys_list_while_marking_survives() {
    on_fresh_agent(|| unsafe {
        let name = b"zz_weak_keys_list";
        let (mut window, names) = Window::open(|| atom(name));
        crate::object::js_object_set_field_by_name(window.receiver, heap_string(name), 42.0);
        let keys = crate::object::object_keys(window.receiver);
        assert_eq!(
            keys.get(0).as_string_ptr() as usize,
            names[0],
            "premise: the receiver's key list names the weak atom"
        );
        window.finish();
        assert_kept(names[0]);
    });
}

#[test]
fn a_weak_name_added_to_an_overflow_while_marking_survives() {
    on_fresh_agent(|| unsafe {
        let name = b"zz_weak_overflow";
        let (mut window, names) = Window::open(|| atom(name));
        crate::object::overflow::insert(window.receiver, heap_string(name), NUMBER, 0);
        let table = crate::object::overflow::table(window.receiver);
        assert!(
            (0..(*table).length).any(|i| {
                (*crate::object::overflow::key_at(table, i)) & POINTER_MASK == names[0] as u64
            }),
            "premise: the overflow names the weak atom"
        );
        window.finish();
        assert_kept(names[0]);
    });
}

/// The call-free index probes miss while marking; their complete forms answer
/// and keep the name. After the cycle the probes answer again.
#[test]
fn the_index_probes_leave_for_the_shading_path_while_marking() {
    on_fresh_agent(|| unsafe {
        let (short, long): (&[u8], &[u8]) = (b"zzwk", b"zz_weak_key_word");
        let (mut window, names) =
            Window::open(|| [atom(short), atom(long)].into_iter().flatten().collect());
        let key = heap_string(long);
        let hash = hash_of(long);
        let word = (hash ^ (hash >> 32)) as u32;
        (*key).refcount = word;
        assert!(short_indexed(short).is_null());
        assert!(key_word_atom_indexed(agent_index(), key, word).0.is_null());

        let found = short_key_atom(agent_index(), 4, short_word(short), hash_of(short));
        assert_eq!(found as usize, names[0]);
        let found = key_word_atom(agent_index(), key, word);
        assert_eq!((found.0 as usize, found.1), (names[1], hash_of(long)));
        assert!(names.iter().all(|&name| is_marked(name)));

        window.finish();
        names.iter().for_each(|&name| assert_kept(name));
        assert_eq!(short_indexed(short) as usize, names[0]);
        let found = key_word_atom_indexed(agent_index(), key, word);
        assert_eq!(found.0 as usize, names[1]);
    });
}

/// A plain string the intern cache alone names when the mark starts.
#[test]
fn an_intern_cache_entry_from_before_the_mark_is_not_handed_out() {
    on_fresh_agent(|| unsafe {
        let name = b"zz_weak_interned";
        let (mut window, names) = Window::open(|| {
            let size = std::mem::size_of::<StringHeader>() + name.len() + 1;
            let old = crate::arena::arena_alloc_gc_old(size, 8, GC_TYPE_STRING);
            crate::string::test_init_string_bytes(old as *mut StringHeader, name);
            let interned = crate::string::js_string_intern(old as *const _, hash_of(name));
            assert_eq!(interned as usize, old as usize);
            vec![interned as usize]
        });
        let found = crate::string::canonical_key(name) as usize;
        assert!(
            found != names[0] || is_marked(found),
            "the intern cache handed out a name this cycle will sweep"
        );
        window.finish();
    });
}

/// Names minted while the index is hidden land in it, across a growth.
#[test]
fn names_minted_while_marking_are_found_during_and_after_the_cycle() {
    on_fresh_agent(|| unsafe {
        let old = b"zz_weak_before";
        let (mut window, names) = Window::open(|| atom(old));
        let spell = |i: usize| format!("zz_mint_{i}");
        let minted: Vec<usize> = (0..2000)
            .map(|i| property_atom_from_bytes(spell(i).as_bytes()) as usize)
            .collect();
        let found = |i: usize| property_atom_from_bytes(spell(i).as_bytes()) as usize;
        assert!((0..2000).all(|i| found(i) == minted[i]));
        assert_eq!(property_atom_from_bytes(old) as usize, names[0]);
        assert!(
            short_indexed(b"a").is_null(),
            "growth keeps the index hidden"
        );
        window.finish();
        assert_kept(names[0]);
        assert!((0..2000).all(|i| found(i) == minted[i]));
        assert!(!short_indexed(b"a").is_null());
    });
}

#[test]
#[ignore = "needs the concurrent marker: a cycle closed early at thread exit"]
fn an_aborted_mark_gives_the_index_back() {
    on_fresh_agent(|| unsafe {
        let name = b"zzab";
        let (mut window, names) = Window::open(|| atom(name));
        assert!(short_indexed(name).is_null());
        window.state = None;
        assert!(!satb_marking());
        assert_eq!(short_indexed(name) as usize, names[0]);
    });
}

/// The index is the agent's: another thread's mark does not hide it.
#[test]
fn another_agents_mark_leaves_this_index_answering() {
    on_fresh_agent(|| unsafe {
        let (mut window, _) = Window::open(Vec::new);
        std::thread::spawn(|| {
            let name = b"zzot";
            let atom = property_atom_from_bytes(name);
            assert_eq!(short_indexed(name), atom);
        })
        .join()
        .expect("the other agent's index answers");
        window.finish();
    });
}

/// With no lookup, the weak name still dies: the tables root nothing.
#[test]
fn a_weak_name_nobody_looks_up_still_dies() {
    on_fresh_agent(|| unsafe {
        let name = b"zz_weak_dies";
        let (mut window, names) = Window::open(|| atom(name));
        window.finish();
        assert!(!heap_objects().contains(&names[0]));
        assert!(crate::string::atom_lookup(name, hash_of(name)).is_none());
    });
}

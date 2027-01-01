//! WRT step 2: a static literal seed whose canonical key list is a cell of
//! the realm image (`PerryStaticSeedV1`, `static_shapes::install_image_seed`).
//!
//! The image holds one key list cell, `{value, done}`, whose slots name the
//! runtime's own atoms' strings (the cell the compiler emits for a seed). The
//! tests install a seed on it and show: the record's keys ARE the cell, the
//! trie answers the cell to a by-names walk of the same keys, both survive a
//! synchronous full collection, and a seed the image cannot serve (no list,
//! or a list that does not hold the atoms' strings) is minted by names.
#![cfg(target_pointer_width = "64")]
use crate::array::ArrayHeader;
use crate::codegen_abi::{LayoutWord, PerryStaticLayoutRequestV1, PerryStaticSeedV1};
use crate::gc::*;
use crate::object::layout_desc::PerryLayoutKey;
use crate::object::shapes::LaneFacts;
use crate::object::shapes::LayoutFacts;
use crate::object::shapes::layout_registration::DeclaredRow;
use crate::object::static_shapes::fixtures::fixture_word;
use crate::object::{shapes, static_shapes};

#[repr(C, align(8))]
struct ListCell {
    gc: GcHeader,
    arr: ArrayHeader,
    slots: [u64; 2],
    /// Room past the cell's own slots, for the sabotage twin only (the header's
    /// size and the array's capacity do not cover it).
    spare: u64,
}

const LIST_CELL: u32 = (GC_HEADER_SIZE + std::mem::size_of::<ArrayHeader>() + 16) as u32;
const _: () = assert!(std::mem::size_of::<ArrayHeader>() == 24);

const fn list_cell() -> ListCell {
    ListCell {
        gc: GcHeader {
            obj_type: GC_TYPE_ARRAY,
            gc_flags: crate::value::addr_class::realm::IMAGE_CELL_FLAGS | GC_FLAG_SHAPE_SHARED,
            _reserved: GC_LAYOUT_SIDE_MASK | GC_LAYOUT_ALL_POINTERS,
            size: LIST_CELL,
        },
        arr: ArrayHeader {
            length: 2,
            capacity: 2,
            named: std::ptr::null_mut(),
            ek_prefix: 0,
            ek_kind: 0,
        },
        // Written by `image_list` (a Rust initializer cannot tag an address);
        // codegen emits the tagged words at link time.
        slots: [0, 0],
        spare: 0,
    }
}

#[used]
#[cfg_attr(target_vendor = "apple", unsafe(link_section = "__DATA,__perry_realm"))]
#[cfg_attr(target_os = "windows", unsafe(link_section = ".perryrealm$m"))]
#[cfg_attr(
    not(any(target_vendor = "apple", target_os = "windows")),
    unsafe(link_section = "perry_realm")
)]
static mut LIST: ListCell = list_cell();

/// The cell is one process-wide fixture; a test holds it while it reads
/// or rewrites its slots (the image_cells tests hold theirs the same way).
static LIST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn hold_list() -> std::sync::MutexGuard<'static, ()> {
    LIST_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// The runtime's `{value, done}` keys (ITERATOR_RESULT's atoms).
fn keys() -> &'static [PerryLayoutKey] {
    unsafe {
        let desc = crate::object::runtime_layouts::ITERATOR_RESULT::desc();
        std::slice::from_raw_parts((*desc).keys, 2)
    }
}

fn string_word(key: &PerryLayoutKey) -> u64 {
    unsafe { crate::JSValue::string_ptr((*key.atom).string.cast_mut()).bits() }
}

/// The image list, holding the keys' strings in `order`.
fn image_list(order: [usize; 2]) -> *mut ArrayHeader {
    let keys = keys();
    unsafe {
        let cell = std::ptr::addr_of_mut!(LIST);
        (*cell).slots = [string_word(&keys[order[0]]), string_word(&keys[order[1]])];
        std::ptr::addr_of_mut!((*cell).arr)
    }
}

struct Seed {
    request: PerryStaticLayoutRequestV1,
    packed: &'static [u8],
}

/// The `{value, done}` image list cell (its user address). Used by the
/// external-gc weak-host fixtures (`gc/external_weak_tests.rs`).
#[cfg(feature = "external-gc")]
pub(in crate::gc) fn value_done_list() -> u64 {
    let _list = hold_list();
    image_list([0, 1]) as u64
}

/// Install the `{value, done}` seed on the image list under fixture content
/// `content`, for an image object to carry: its layout word.
pub(in crate::gc) fn install_value_done_seed(content: u32) -> LayoutWord {
    let _list = hold_list();
    let list = image_list([0, 1]);
    let mut seed = Seed::new(content, b"value\0done\0");
    static_shapes::install_image_seed(&seed.row(Some(keys()), list));
    assert_eq!(seed.record_keys(), list as u64);
    seed.word()
}

impl Seed {
    fn new(content: u32, packed: &'static [u8]) -> Self {
        let word = fixture_word(content);
        Seed {
            request: PerryStaticLayoutRequestV1 {
                shape_id: word.wrapping_add(0x10000),
                layout_word: word,
            },
            packed,
        }
    }

    fn row(
        &mut self,
        keys: Option<&[PerryLayoutKey]>,
        list: *mut ArrayHeader,
    ) -> PerryStaticSeedV1 {
        PerryStaticSeedV1 {
            rep: 0,
            request: &mut self.request,
            packed: self.packed.as_ptr(),
            keys: keys.map_or(std::ptr::null(), |keys| keys.as_ptr().cast()),
            list: list.cast(),
            constfn: std::ptr::null(),
            packed_len: self.packed.len() as u32,
            key_count: 2,
            live: 2,
            constfn_count: 0,
            class_id: 0,
            reserved: 0,
        }
    }

    fn word(&self) -> LayoutWord {
        LayoutWord(self.request.layout_word)
    }

    fn record_keys(&self) -> u64 {
        shapes::shape_record_for_word(self.word())
            .expect("the seed published its record")
            .keys()
    }
}

fn trigger() -> GcTriggerSnapshot {
    GcTriggerSnapshot::capture(GcTriggerKind::Direct)
}

fn by_names(names: &[&[u8]]) -> u64 {
    unsafe { static_shapes::canonical_keys_for_names(names) }.arr() as u64
}

#[test]
fn an_image_seed_links_its_cell_as_the_canonical_list_and_publishes_without_a_heap_list() {
    let _list = hold_list();
    crate::test_support::bootstrap_test_thread();
    let list = image_list([0, 1]);
    let mut seed = Seed::new(0x301, b"value\0done\0");
    static_shapes::install_image_seed(&seed.row(Some(keys()), list));
    assert_eq!(
        unsafe { shapes::published_static_request(&seed.request, 2) },
        Some(seed.request.layout_word),
        "the seed is published under its request"
    );
    assert_eq!(
        seed.record_keys(),
        list as u64,
        "the record's keys ARE the image cell"
    );
    assert!(crate::value::addr_class::realm::is_image_object(
        list as usize
    ));
    // The invariant: a later walk of the same keys reaches the seeded list.
    assert_eq!(by_names(&[b"value", b"done"]), list as u64);
    // A repeated request answers from the row.
    static_shapes::install_image_seed(&seed.row(Some(keys()), list));
    assert_eq!(seed.record_keys(), list as u64);
}

#[test]
fn an_image_seed_survives_a_synchronous_full_collection_with_no_carrier() {
    let _list = hold_list();
    crate::test_support::bootstrap_test_thread();
    let list = image_list([0, 1]);
    let mut seed = Seed::new(0x302, b"value\0done\0");
    static_shapes::install_image_seed(&seed.row(Some(keys()), list));
    gc_collect_full_mark_sweep_with_trigger(trigger());
    gc_collect_full_mark_sweep_with_trigger(trigger());
    assert_eq!(
        seed.record_keys(),
        list as u64,
        "a static record and its image keys outlive every trace"
    );
    assert_eq!(by_names(&[b"value", b"done"]), list as u64);
}

#[test]
fn a_seed_without_an_image_list_is_minted_by_names() {
    let _list = hold_list();
    crate::test_support::bootstrap_test_thread();
    let mut seed = Seed::new(0x303, b"alpha\0beta\0");
    static_shapes::install_image_seed(&seed.row(None, std::ptr::null_mut()));
    let keys = seed.record_keys();
    assert_ne!(keys, 0);
    assert!(!crate::value::addr_class::realm::is_image_object(
        keys as usize
    ));
    assert_eq!(by_names(&[b"alpha", b"beta"]), keys);
}

/// R-CLASS-KEYS-IMAGE (R1): a module's class keys global may hold a seed's
/// cell from the link on, so a cell the runtime refuses to link (here it holds
/// `{done, value}`, not the list the keys name) is a broken image: startup
/// stops instead of minting the seed by names under a different list.
#[test]
#[should_panic(expected = "static seed's image key list")]
fn a_cell_that_does_not_hold_the_atoms_strings_stops_startup() {
    let _list = hold_list();
    crate::test_support::bootstrap_test_thread();
    let list = image_list([1, 0]);
    let mut seed = Seed::new(0x304, b"value\0done\0");
    // Restore the cell for the other tests before the expected panic.
    struct Restore;
    impl Drop for Restore {
        fn drop(&mut self) {
            image_list([0, 1]);
        }
    }
    let _restore = Restore;
    static_shapes::install_image_seed(&seed.row(Some(keys()), list));
}

/// R-CLASS-KEYS-IMAGE: an object born from the image cell (what a compiled
/// `new` of a literal does with the keys global) keeps the cell as its key
/// list through forced minor and full collections, and so does its record,
/// and a by-names walk of the same keys still answers the cell.
#[test]
fn an_object_born_from_the_cell_keeps_its_identity_through_collections() {
    crate::pheap::scan::test_force_scan();
    let _list = hold_list();
    crate::test_support::bootstrap_test_thread();
    // The handle scope is the object's only root. A full collection traces
    // it only through the handle root scanner; without it the object is
    // swept and its memory reads as a header of zeros.
    register_runtime_handle_root_scanner_for_tests();
    gc_register_mutable_root_scanner(crate::object::shapes::scan_shape_table_rekey_mut);
    let list = image_list([0, 1]);
    let mut seed = Seed::new(0x305, b"value\0done\0");
    static_shapes::install_image_seed(&seed.row(Some(keys()), list));
    let scope = RuntimeHandleScope::new();
    let obj = scope.root_raw_mut_ptr(crate::object::js_object_alloc_class_inline_keys_stamped(
        0,
        0,
        2,
        list,
        seed.word().0,
        0,
    ));
    for _ in 0..2 {
        gc_collect_minor();
        gc_collect_full_mark_sweep_with_trigger(trigger());
    }
    let keys =
        unsafe { crate::object::object_keys(obj.get_raw_mut_ptr::<crate::object::ObjectHeader>()) };
    assert_eq!(
        keys.arr() as u64,
        list as u64,
        "the object's list is the cell"
    );
    assert_eq!(
        seed.record_keys(),
        list as u64,
        "the record's list is the cell"
    );
    assert_eq!(by_names(&[b"value", b"done"]), list as u64);
}

/// R-CLASS-KEYS-IMAGE (R2): the seeds link their cells before any other
/// attribute-free list exists in the agent. What runs before
/// `js_shape_run_static_seed` on a fresh agent (gc init: the agent's state,
/// its atoms, the function families, whose `length`/`name` keys carry
/// non-default attributes) publishes no list whose keys all have default
/// attributes, so no literal's sequence can be taken before its seed. A
/// birth moved earlier (lazy realm work) that publishes one fails here.
#[test]
fn nothing_before_the_seeds_publishes_an_attribute_free_list() {
    let lists = std::thread::spawn(|| {
        crate::gc::js_gc_init();
        crate::object::canonical_keys::published_attribute_free_lists()
    })
    .join()
    .expect("a fresh agent starts");
    assert_eq!(
        lists,
        Vec::<Vec<String>>::new(),
        "attribute-free lists published before the static seeds"
    );
}

/// R-SEED-IMAGE P1: sized from the program table's counts before they run,
/// the seeds link and publish without growing a table: the trie's node
/// vector and edge map and the exact-facts map keep their capacity.
#[test]
fn reserved_seeds_link_without_growing_the_tables() {
    let _list = hold_list();
    crate::test_support::bootstrap_test_thread();
    // A fresh trie: the seed's list and its prefix are new nodes.
    crate::object::canonical_keys::reset_for_test();
    let list = image_list([0, 1]);
    let mut seed = Seed::new(0x306, b"value\0done\0");
    let rows = [seed.row(Some(keys()), list)];
    static_shapes::reserve_for_seeds(&rows, true);
    let (nodes0, node_cap0, edges0, edge_cap0) = crate::object::canonical_keys::sizes_for_test();
    let facts_cap0 = crate::state::state().shapes.facts_capacity_for_test();
    for row in &rows {
        static_shapes::install_image_seed(row);
    }
    let (nodes1, node_cap1, edges1, edge_cap1) = crate::object::canonical_keys::sizes_for_test();
    assert!(
        nodes1 > nodes0 && edges1 > edges0,
        "premise: the seed linked new nodes ({nodes0} -> {nodes1}, {edges0} -> {edges1})"
    );
    assert_eq!(node_cap1, node_cap0, "the node vector did not grow");
    assert_eq!(edge_cap1, edge_cap0, "the edge map did not grow");
    assert_eq!(
        crate::state::state().shapes.facts_capacity_for_test(),
        facts_cap0,
        "the exact-facts map did not grow"
    );
    assert_eq!(seed.record_keys(), list as u64);
}

/// R-SEED-IMAGE write audit: the bytes of the image list cell (header, array
/// header, slots). Every later write must copy out to the heap, so these never
/// change; the collector's remembered set covers a heap edge only if one is
/// ever stored, and none is.
fn cell_bytes() -> Vec<u8> {
    unsafe {
        let cell = std::ptr::addr_of!(LIST).cast::<u8>();
        std::slice::from_raw_parts(cell, std::mem::size_of::<ListCell>()).to_vec()
    }
}

fn assert_cell_untouched(before: &[u8], what: &str) {
    assert!(
        cell_bytes() == before,
        "the image list cell changed: {what}"
    );
}

/// The seeded `{value, done}` parent as the trie names it.
unsafe fn seeded_parent(list: *mut ArrayHeader) -> crate::object::canonical_keys::CanonicalKeys {
    let names: [&[u8]; 2] = [b"value", b"done"];
    let arr = crate::object::alloc::build_keys_source_array(std::ptr::null_mut(), 0, &names);
    crate::gc::layout_init_all_pointer_slots(arr as *mut u8);
    let parent = crate::object::canonical_keys::canonicalize(
        &crate::object::canonical_keys::SharedLayout::shape_cache_entry(),
        arr,
        2,
    );
    assert_eq!(parent.as_ptr(), list, "the seeded list is the trie's list");
    parent
}

/// Extend the seeded list with run-time keys (a heap string, a Symbol, an
/// attributed accessor-like entry), remove a key and redefine attributes: each
/// answer is a heap list, the image cell never changes, and the collections
/// in between leave the cell and the seeded record alone.
unsafe fn mutate_the_seeded_list(
    list: *mut ArrayHeader,
    parent: crate::object::canonical_keys::CanonicalKeys,
    before: &[u8],
) {
    use crate::object::canonical_keys::{self as ck, Appended};
    let proof = ck::SharedLayout::shape_cache_entry();
    let heap_key = crate::string::js_string_from_bytes(b"runtimeKey".as_ptr(), 10);
    let symbol = crate::JSValue::from_bits(crate::symbol::js_symbol_new_empty().to_bits());
    let mut children = Vec::new();
    children.push(ck::extend_key(&proof, parent, heap_key));
    assert_cell_untouched(before, "a heap string key was appended");
    children.push(ck::extend_slot(&proof, parent, Appended::Slot(symbol), 0));
    assert_cell_untouched(before, "a Symbol key was appended");
    children.push(ck::extend_key_with_entry(&proof, parent, heap_key, 1));
    assert_cell_untouched(
        before,
        "a key with a non-default attribute entry was appended",
    );
    gc_collect_minor();
    gc_collect_full_mark_sweep_with_trigger(trigger());
    gc_collect_minor();
    assert_cell_untouched(before, "a minor and a full collection ran");
    let view = parent.view();
    children.push(ck::rebuild_removing(&proof, view, 0));
    children.push(ck::rebuild_with_entries(&proof, view, 0, |_, _, entry| {
        entry | 1
    }));
    assert_cell_untouched(before, "a key was removed and attributes redefined");
    for child in &children {
        assert_ne!(
            child.as_ptr(),
            list,
            "a write answered the image cell itself"
        );
        assert!(
            !crate::value::addr_class::realm::is_image_object(child.as_ptr() as usize),
            "a run-time list lives on the heap"
        );
    }
    gc_collect_full_mark_sweep_with_trigger(trigger());
    gc_collect_minor();
    assert_cell_untouched(before, "a second minor and full collection ran");
    assert_eq!(
        seeded_parent(list).as_ptr(),
        list,
        "the seed's list is still the cell"
    );
}

#[test]
fn run_time_keys_extend_a_seeded_list_by_copy_and_never_write_the_image_cell() {
    let _list = hold_list();
    crate::test_support::bootstrap_test_thread();
    let list = image_list([0, 1]);
    let mut seed = Seed::new(0x305, b"value\0done\0");
    static_shapes::install_image_seed(&seed.row(Some(keys()), list));
    let before = cell_bytes();
    unsafe { mutate_the_seeded_list(list, seeded_parent(list), &before) };
    assert_eq!(seed.record_keys(), list as u64);
}

/// Sabotage twin: the same run, but the cell is given room past its keys (as
/// if codegen emitted spare capacity), so the trie's tip append writes the new
/// key INTO the image cell. The audit above must see it.
#[test]
#[should_panic(expected = "the image list cell changed")]
fn sabotage_a_seeded_list_with_spare_room_is_written_in_place_and_the_audit_goes_red() {
    let _list = hold_list();
    crate::test_support::bootstrap_test_thread();
    let list = image_list([0, 1]);
    let mut seed = Seed::new(0x306, b"value\0done\0");
    static_shapes::install_image_seed(&seed.row(Some(keys()), list));
    struct Restore(*mut ArrayHeader);
    impl Drop for Restore {
        fn drop(&mut self) {
            unsafe {
                (*self.0).length = 2;
                (*self.0).capacity = 2;
                (*std::ptr::addr_of_mut!(LIST)).spare = 0;
            }
        }
    }
    let _restore = Restore(list);
    let before = cell_bytes();
    let parent = unsafe { seeded_parent(list) };
    unsafe { (*list).capacity = 3 };
    let before = {
        let mut b = before;
        // The capacity word is the sabotage itself, not a write the audit hunts.
        let at = GC_HEADER_SIZE + std::mem::offset_of!(ArrayHeader, capacity);
        b[at..at + 4].copy_from_slice(&3u32.to_ne_bytes());
        b
    };
    unsafe { mutate_the_seeded_list(list, parent, &before) };
}

/// SEEDLINK S2: the seed image's node rows born into the agent's fresh trie,
/// then a seed published on its born node. Answers (birth took the rows and
/// refused a second birth, the seed's keys are its cell on node 2, a by-names
/// walk of the same keys reaches the cell and mints nothing).
fn born_seed_rows_walk(
    sabotage: Option<crate::object::canonical_keys::NodeRowSabotage>,
) -> (bool, bool, bool) {
    use crate::codegen_abi::{PerryTrieNodeImageV2, SEED_IMAGE_NO_NODE};
    use crate::object::canonical_keys as ck;
    let _list = hold_list();
    crate::test_support::bootstrap_test_thread();
    let list = image_list([0, 1]);
    let k = keys();
    let rows = unsafe {
        [
            PerryTrieNodeImageV2 {
                parent: SEED_IMAGE_NO_NODE,
                len: 1,
                edge_hash: (*k[0].atom).hash,
                cell: list as *const u8,
            },
            PerryTrieNodeImageV2 {
                parent: 0,
                len: 2,
                edge_hash: (*k[1].atom).hash,
                cell: list as *const u8,
            },
        ]
    };
    ck::reset_for_test();
    let birth = || unsafe {
        let _no_gc = GcSuppressScope::new();
        let born = ck::birth_seed_nodes(&rows);
        let again = ck::birth_seed_nodes(&rows);
        let seeded =
            ck::seed_image_node_keys(&ck::SharedLayout::shape_cache_entry(), 1, list, 2, true);
        (
            born && !again,
            seeded.node() == 2 && std::ptr::eq(seeded.view().arr(), list),
        )
    };
    let (born, published) = match sabotage {
        Some(which) => ck::with_node_row_sabotage(which, birth),
        None => birth(),
    };
    let minted = ck::trie_minted();
    let walked = by_names(&[b"value", b"done"]) == list as u64 && ck::trie_minted() == minted;
    (born, published, walked)
}

#[test]
fn born_seed_rows_are_the_nodes_a_walk_of_their_keys_reaches() {
    let (born, published, walked) = born_seed_rows_walk(None);
    assert!(born, "a fresh trie takes the rows once");
    assert!(published, "the seed's keys are its cell on its born node");
    assert!(
        walked,
        "a walk of the same keys reaches the born nodes and mints none"
    );
}

/// Twin: a birth that does not enter the rows' edges leaves the walk to mint
/// a second list for the same keys.
#[test]
fn sabotaged_birth_without_edges_lets_a_walk_mint_a_second_list() {
    let (_, _, walked) = born_seed_rows_walk(Some(
        crate::object::canonical_keys::NodeRowSabotage::BirthSkipsEdges,
    ));
    assert!(
        !walked,
        "the twin must go red: without edges the walk mints its own list"
    );
}

/// SEEDLINK S3: the `{value, done}` seed's record born from its image row
/// (node ordinal 1 = node 2, plain, imaged) after its trie rows. Answers:
/// the verifier's difference (`None`: the born record is the computed one,
/// indexed and in its family), and whether an intern of the same facts
/// returns the born word without minting.
///
/// With `rival`, another key (a runtime image atom outside the list) is this
/// agent's coloured atom of the row's bit at the row's slot, as a separately
/// compiled image's colouring names it (SEEDCOLOUR1): the bit is "seeded",
/// yet no key of the list holds it.
fn born_seed_record(
    sabotage: Option<shapes::SeedRecordSabotage>,
    rival: bool,
) -> (Option<&'static str>, bool) {
    use crate::codegen_abi::{
        PerrySeedImageEntryV2, PerryTrieNodeImageV2, SEED_IMAGE_NO_NODE, SEED_KEYS_PLAIN,
        SEED_RECORD_IMAGED,
    };
    use crate::object::canonical_keys as ck;
    use perry_abi::facts as f;
    let _list = hold_list();
    crate::test_support::bootstrap_test_thread();
    let list = image_list([0, 1]);
    let k = keys();
    let rows = unsafe {
        [
            PerryTrieNodeImageV2 {
                parent: SEED_IMAGE_NO_NODE,
                len: 1,
                edge_hash: (*k[0].atom).hash,
                cell: list as *const u8,
            },
            PerryTrieNodeImageV2 {
                parent: 0,
                len: 2,
                edge_hash: (*k[1].atom).hash,
                cell: list as *const u8,
            },
        ]
    };
    ck::reset_for_test();
    let mut seed = Seed::new(0x3a5, b"value\0done\0");
    let row = seed.row(Some(k), list);
    let word = seed.word();
    let entry = PerrySeedImageEntryV2 {
        node: 1,
        flags: SEED_KEYS_PLAIN | SEED_RECORD_IMAGED,
        facts: f::integrity_facts_key(
            f::facts_finish(f::facts_fold_scalars(perry_abi::facts::ScalarFacts {
                list: f::list_identity(2, 0),
                logical_key_count: 2,
                live_inline_slot_count: 2,
                ..Default::default()
            })),
            0,
        ),
        // A bit this agent did not seed: birth must drop it.
        colour_mask: [1 << 5, 0],
        colour_store_mask: [1 << 5, 0],
    };
    if rival {
        // SAFETY: the runtime's layout descriptor keys are immortal atoms.
        let other = unsafe {
            let desc = crate::object::runtime_layouts::DGRAM_RINFO::desc();
            &*(*(*desc).keys).atom
        };
        let bytes =
            unsafe { crate::object::layout_desc::atom_bytes(other) }.expect("a string atom");
        crate::object::layout_probe::seed_colours_from(&[(bytes, other.hash, 5, 1, other.string)]);
    }
    let birth = || unsafe {
        let _no_gc = GcSuppressScope::new();
        assert!(ck::birth_seed_nodes(&rows));
        let mut born = [0u64];
        assert_eq!(
            shapes::birth_seed_records(&[row], &[entry], &mut born, false, None),
            1
        );
        assert_eq!(born[0], 1);
        shapes::born_seed_record_differs(&row, &entry, word)
    };
    let differs = match sabotage {
        Some(which) => shapes::with_seed_record_sabotage(which, birth),
        None => birth(),
    };
    let keys = unsafe {
        let _no_gc = GcSuppressScope::new();
        ck::seed_image_node_keys(&ck::SharedLayout::shape_cache_entry(), 1, list, 2, true)
    };
    let interned = shapes::shape_descriptor_ensure(keys.view(), 2, 2).ok() == Some(word);
    (differs, interned)
}

#[test]
fn born_seed_records_are_the_computed_records() {
    let (differs, interned) = born_seed_record(None, false);
    assert_eq!(
        differs, None,
        "the born record is the computed one, indexed, in its family"
    );
    assert!(
        interned,
        "an intern of the seed's facts returns the born word"
    );
}

/// R-STATIC-BAND S4.5 (R-RECORD-IMAGE): the primary that adopted the band
/// copies a plain row's record: no node-key proof, no publication check and
/// no list derivation run, and the copy is the record the mint writes for
/// the seed's facts. The adopted band published the row's node on its list
/// (the fixture publishes it as the band would). Returns (born, derivations,
/// the copy against the mint).
fn copied_seed_record(
    sabotage: Option<shapes::SeedRecordSabotage>,
) -> (u32, u32, Option<&'static str>) {
    use crate::codegen_abi::{PerrySeedImageEntryV2, SEED_KEYS_PLAIN, SEED_RECORD_IMAGED};
    use crate::object::canonical_keys as ck;
    let _list = hold_list();
    crate::test_support::bootstrap_test_thread();
    let list = image_list([0, 1]);
    let k = keys();
    let rows = value_done_nodes(list, k);
    ck::reset_for_test();
    let mut seed = Seed::new(0x3a9, b"value\0done\0");
    let row = seed.row(Some(k), list);
    let word = seed.word();
    let entry = PerrySeedImageEntryV2 {
        node: 1,
        flags: SEED_KEYS_PLAIN | SEED_RECORD_IMAGED,
        facts: value_done_facts(),
        colour_mask: [0, 0],
        colour_store_mask: [0, 0],
    };
    let birth = || unsafe {
        let _no_gc = GcSuppressScope::new();
        assert!(ck::birth_seed_nodes(&rows));
        let published =
            ck::seed_image_node_keys(&ck::SharedLayout::shape_cache_entry(), 1, list, 2, true);
        assert_eq!(published.node(), 2);
        let mut born = [0u64];
        let before = shapes::shapes_store::written_calls();
        let copied = shapes::birth_seed_records(&[row], &[entry], &mut born, true, None);
        let derived = shapes::shapes_store::written_calls() - before;
        (
            copied,
            derived,
            shapes::seed_record_mint_differs(&row, word),
        )
    };
    crate::object::layout_probe::with_driver_colouring_for_test(Some(false), || match sabotage {
        Some(which) => shapes::with_seed_record_sabotage(which, birth),
        None => birth(),
    })
}

#[test]
fn an_adopted_bands_rows_are_copied_as_the_computed_records() {
    let (copied, derived, differs) = copied_seed_record(None);
    assert_eq!(copied, 1, "the row is copied");
    assert_eq!(derived, 0, "a copied row derives nothing from its list");
    assert_eq!(differs, None, "the copy is the record the mint writes");
}

/// Twin: a copy that stamps one inline slot more than its row differs from
/// the mint (what verify mode reports for a wrong copy).
#[test]
fn sabotaged_copy_with_a_wrong_live_count_differs_from_the_computed_record() {
    let (copied, _, differs) =
        copied_seed_record(Some(shapes::SeedRecordSabotage::CopiedWrongLive));
    assert_eq!(copied, 1);
    assert_eq!(differs, Some("record fields"), "the twin must go red");
}

/// SEEDCOLOUR1: a row bit whose agent atom is another key (the bit as a
/// worker image's colouring names it) is no colour of the record: birth
/// keeps a bit by the key the list holds, as the mint does, not by the bit.
#[test]
fn a_row_bit_held_by_another_key_is_dropped_at_birth() {
    let (differs, interned) = born_seed_record(None, true);
    assert_eq!(
        differs, None,
        "the born record's masks are the minted ones although the bit is coloured"
    );
    assert!(interned);
}

/// Twin: the same row kept whole carries the rival's bit.
#[test]
fn sabotaged_birth_keeping_a_bit_another_key_holds_differs_from_the_computed_record() {
    let (differs, _) = born_seed_record(Some(shapes::SeedRecordSabotage::UnmaskedColours), true);
    assert_eq!(differs, Some("record fields"), "the twin must go red");
}

/// R-STATIC-BAND S4.5 (R-ROW-COLOUR-FINAL): under the driver's colouring a
/// row's colour masks are final: birth takes them as they are and looks at
/// no key. The fixture row claims bit 5, which no key of its list holds in
/// this agent (a row the driver never emits): the born record keeps it, so
/// it differs from the computed record. On main birth re-checked every row
/// and dropped the bit.
#[test]
fn under_the_drivers_colouring_birth_takes_the_row_masks_as_they_are() {
    let (differs, _) =
        crate::object::layout_probe::with_driver_colouring_for_test(Some(false), || {
            born_seed_record(None, false)
        });
    assert_eq!(
        differs,
        Some("record fields"),
        "the row's masks are the born record's, unchecked"
    );
}

/// Twin: in verify mode the same row (a mask bit no key holds: a wrong row)
/// stops birth.
#[test]
#[should_panic(expected = "a row's colour masks differ from the agent's colouring")]
fn sabotaged_row_with_a_wrong_colour_mask_is_caught_by_the_verifier() {
    crate::object::layout_probe::with_driver_colouring_for_test(Some(true), || {
        born_seed_record(None, false)
    });
}

/// R-ROW-COLOUR-FINAL (driver colouring predicate): this agent adopts a
/// colouring in which the fixture row's bit 5 is the colour of `done` at its
/// slot 1 (the row is right), as `seed_colours` adopts the driver's image in
/// verify mode. Birth takes the row as it is and the verifier compares it.
fn adopt_done_at_bit_5() {
    let done = unsafe { &*keys()[1].atom };
    let bytes = unsafe { crate::object::layout_desc::atom_bytes(done) }.expect("a string atom");
    crate::object::layout_probe::seed_colours_from(&[(bytes, done.hash, 5, 1, done.string)]);
    crate::object::layout_probe::adopted_driver_colouring(true);
}

/// An agent that adopted the driver's colouring in verify mode births the
/// row under the predicate (unforced) and its record is the computed one.
#[test]
fn an_agent_holding_the_drivers_colouring_births_verified_rows() {
    adopt_done_at_bit_5();
    assert_eq!(crate::object::layout_probe::driver_colouring(), Some(true));
    let (differs, _) = born_seed_record(None, false);
    assert_eq!(
        differs, None,
        "the row's bit 5 is the agent's colour of done"
    );
}

/// Case 3: the predicate is per agent. A worker agent that did not adopt the
/// table (another agent did) is not under the driver's colouring, so its
/// birth checks every row bit against its own keys.
#[test]
fn an_agent_that_did_not_adopt_the_table_is_not_under_the_drivers_colouring() {
    std::thread::spawn(adopt_done_at_bit_5).join().unwrap();
    assert_eq!(crate::object::layout_probe::driver_colouring(), None);
    let (differs, _) = born_seed_record(None, false);
    assert_eq!(differs, None, "the unheld bit 5 is dropped at birth");
}

/// Case 1: an external-gc host reset clears the agent's colour copy, and
/// with it the driver's colouring: rows born after it keep only the bits
/// their keys hold (none now), the minted masks. A cleared table with the
/// row's bit kept is the "born != minted" abort.
#[cfg(feature = "external-gc")]
#[test]
fn an_external_gc_agent_that_resets_colours_births_rows_without_a_mismatch() {
    adopt_done_at_bit_5();
    crate::string::reset_native_program_atom_directory();
    assert_eq!(crate::object::layout_probe::driver_colouring(), None);
    let (differs, _) = born_seed_record(None, false);
    assert_eq!(
        differs, None,
        "the born masks are the minted ones after the reset"
    );
}

/// Twin: the same agent kept on the driver's colouring (verify mode) after
/// the reset keeps the row's bit over a cleared table: the verifier stops.
#[cfg(feature = "external-gc")]
#[test]
#[should_panic(expected = "a row's colour masks differ from the agent's colouring")]
fn sabotaged_predicate_kept_after_an_external_gc_reset_is_caught_by_the_verifier() {
    adopt_done_at_bit_5();
    crate::string::reset_native_program_atom_directory();
    crate::object::layout_probe::with_driver_colouring_for_test(Some(true), || {
        born_seed_record(None, false)
    });
}

/// SEEDCOLOUR1 (GC liveness of `COLOUR_ATOMS`): a colour entry is compared
/// by address for the agent's whole life, so only an image string may be
/// one. A heap program atom (a data atom promoted "until it dies") still has
/// its colour flags written but gets no entry, so a list holding it keeps no
/// bit; a runtime image atom gets its entry and its bit.
#[test]
fn a_heap_program_atom_gets_no_colour_entry_and_an_image_atom_does() {
    let _list = hold_list();
    let _no_gc = GcSuppressScope::new();
    unsafe {
        let bytes: &[u8] = b"seedColourOneHeapProgramKey";
        let heap = crate::string::property_atom_from_bytes(bytes);
        assert!(!crate::string::is_image_string(heap));
        // The data-atom promotion (intern.rs, `flags |= PROGRAM_ATOM`).
        (*(heap as *mut crate::StringHeader)).flags |= crate::string::IMAGE_ATOM_FLAGS;
        let hash = crate::string::property_atom_hash(heap);
        crate::object::layout_probe::seed_colours_from(&[(bytes, hash, 101, 0, heap)]);
        assert_eq!(
            crate::string::atom_colour(heap),
            Some((101, 0)),
            "the refused heap atom still carries its colour flags"
        );
        let image = {
            let desc = crate::object::runtime_layouts::DGRAM_RINFO::desc();
            &*(*(*desc).keys).atom
        };
        assert!(crate::string::is_image_string(image.string));
        let ibytes = crate::object::layout_desc::atom_bytes(image).expect("a string atom");
        crate::object::layout_probe::seed_colours_from(&[(ibytes, image.hash, 5, 1, image.string)]);
        let cell = std::ptr::addr_of_mut!(LIST);
        (*cell).slots = [
            crate::JSValue::string_ptr(heap.cast_mut()).bits(),
            crate::JSValue::string_ptr(image.string.cast_mut()).bits(),
        ];
        let held =
            crate::object::layout_probe::agent_row_colours(std::ptr::addr_of!((*cell).arr), 2);
        assert_eq!(
            held,
            [1 << 5, 0],
            "heap atom: no bit 101; image atom: bit 5 at slot 1"
        );
    }
}

/// A ConstFn body for the S2 fixture (never called).
extern "C" fn constfn_fixture_body(
    _c: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    0.0
}

/// R-STATIC-BAND S2: the `{value, done}` seed with a ConstFn body at slot 1
/// (rep lane 1 SPECIAL). Answers the verifier's difference (`None`: the born record
/// is the record `final_layout_constfn` publishes, same body list, indexed,
/// in its family) and whether the static ConstFn intern of the same facts
/// answers the born word without minting.
fn born_constfn_seed_record(
    sabotage: Option<shapes::SeedRecordSabotage>,
) -> (Option<&'static str>, bool) {
    use crate::codegen_abi::{
        ConstFnStaticEntry, PerrySeedImageEntryV2, PerryTrieNodeImageV2, SEED_IMAGE_NO_NODE,
        SEED_KEYS_PLAIN, SEED_RECORD_IMAGED,
    };
    use crate::object::canonical_keys as ck;
    let _list = hold_list();
    crate::test_support::bootstrap_test_thread();
    let list = image_list([0, 1]);
    let k = keys();
    let rows = unsafe {
        [
            PerryTrieNodeImageV2 {
                parent: SEED_IMAGE_NO_NODE,
                len: 1,
                edge_hash: (*k[0].atom).hash,
                cell: list as *const u8,
            },
            PerryTrieNodeImageV2 {
                parent: 0,
                len: 2,
                edge_hash: (*k[1].atom).hash,
                cell: list as *const u8,
            },
        ]
    };
    ck::reset_for_test();
    let bodies = [ConstFnStaticEntry {
        slot: 1,
        info: crate::fn_info!(constfn_fixture_body, 0;
            with_flags(crate::codegen_abi::FN_PERMANENT_IMAGE)),
    }];
    let mut seed = Seed::new(0x3a6, b"value\0done\0");
    let mut row = seed.row(Some(k), list);
    row.rep = 0b11 << 2;
    row.constfn = bodies.as_ptr();
    row.constfn_count = 1;
    let word = seed.word();
    let entry = PerrySeedImageEntryV2 {
        node: 1,
        flags: SEED_KEYS_PLAIN | SEED_RECORD_IMAGED,
        facts: perry_abi::facts::facts_finish(perry_abi::facts::facts_fold_constfn(
            perry_abi::facts::facts_fold_scalars(perry_abi::facts::ScalarFacts {
                list: perry_abi::facts::list_identity(2, 0),
                logical_key_count: 2,
                live_inline_slot_count: 2,
                kind_code: perry_abi::ShapeObjectKind::Ordinary.code(),
                proto_id: perry_abi::facts::PROTO_ID_DEFAULT,
                rep: row.rep,
                ..Default::default()
            }),
            [(1, 0)].into_iter(),
        )),
        colour_mask: [0; 2],
        colour_store_mask: [0; 2],
    };
    let infos = [shapes::ConstFnSlotInfo {
        slot: 1,
        info: bodies[0].info as usize as u64,
    }];
    let birth = || unsafe {
        let _no_gc = GcSuppressScope::new();
        assert!(ck::birth_seed_nodes(&rows));
        let mut born = [0u64];
        assert_eq!(
            shapes::birth_seed_records(&[row], &[entry], &mut born, false, None),
            1
        );
        assert_eq!(born[0], 1);
        let key = if sabotage == Some(shapes::SeedRecordSabotage::WrongFactsKey) {
            entry.facts ^ 1
        } else {
            entry.facts
        };
        shapes::born_constfn_record_differs(&row, word, &infos, key)
    };
    let differs = match sabotage {
        Some(which) => shapes::with_seed_record_sabotage(which, birth),
        None => birth(),
    };
    let interned = unsafe {
        let _no_gc = GcSuppressScope::new();
        let keys =
            ck::seed_image_node_keys(&ck::SharedLayout::shape_cache_entry(), 1, list, 2, true);
        let got = shapes::intern_static_layout(
            keys.view(),
            LayoutFacts {
                logical_key_count: 2,
                live_inline_slot_count: 2,
                semantic_generation: 0,
                object_kind: shapes::ShapeObjectKind::Ordinary,
                hole_count: 0,
                proto_id: shapes::PROTO_ID_DEFAULT,
            },
            LaneFacts {
                summary: 0,
                rep: row.rep,
                infos: &infos,
                brands: &[],
            },
            crate::codegen_abi::PublishedShape {
                identity: crate::codegen_abi::ShapeId(seed.request.shape_id),
                word,
            },
            0,
        );
        // A repeated static request publishes nothing new and answers the
        // word only when it agrees with the record already there.
        got.ok() == Some(word)
    };
    (differs, interned)
}

#[test]
fn born_constfn_seed_records_are_the_computed_records() {
    let (differs, interned) = born_constfn_seed_record(None);
    assert_eq!(
        differs, None,
        "the born ConstFn record is the computed one, indexed, in its family"
    );
    assert!(
        interned,
        "the static ConstFn publication answers the born word"
    );
}

#[test]
fn a_constfn_image_with_the_wrong_link_time_key_differs() {
    let (differs, _) = born_constfn_seed_record(Some(shapes::SeedRecordSabotage::WrongFactsKey));
    assert_eq!(differs, Some("ConstFn link-time facts key"));
}

/// Twin: a ConstFn record born outside the exact-facts index is not found
/// under its facts.
#[test]
fn sabotaged_constfn_record_birth_without_the_facts_index_differs() {
    let (differs, _) = born_constfn_seed_record(Some(shapes::SeedRecordSabotage::SkipFactsIndex));
    assert_eq!(
        differs,
        Some("exact-facts index"),
        "the twin must go red: the record is not under its facts key"
    );
}

/// Twin: a record born outside the exact-facts index lets an intern of the
/// same facts mint a second word.
#[test]
fn sabotaged_record_birth_without_the_facts_index_lets_an_intern_mint_a_second_word() {
    let (differs, interned) =
        born_seed_record(Some(shapes::SeedRecordSabotage::SkipFactsIndex), false);
    assert_eq!(differs, Some("exact-facts index"));
    assert!(
        !interned,
        "the twin must go red: the intern mints its own word"
    );
}

/// Twin: a row bit the agent did not seed, kept, is a colour the record's
/// receivers do not hold.
#[test]
fn sabotaged_record_birth_keeping_unseeded_colours_differs_from_the_computed_record() {
    let (differs, _) = born_seed_record(Some(shapes::SeedRecordSabotage::UnmaskedColours), false);
    assert_eq!(
        differs,
        Some("record fields"),
        "the twin must go red: the masks differ"
    );
}

/// Twin: a record indexed under another facts key is not found by its own.
#[test]
fn sabotaged_record_birth_under_a_wrong_facts_key_is_caught_by_the_verifier() {
    let (differs, interned) =
        born_seed_record(Some(shapes::SeedRecordSabotage::WrongFactsKey), false);
    assert_eq!(differs, Some("exact-facts index"), "the twin must go red");
    assert!(!interned);
}

/// R-STATIC-BAND S1: a band laid out from seed image rows exactly as the
/// driver lays it out (`perry_codegen::stubs::emit_static_band`): the root,
/// then ordinal `i` as node `i + 1` with its bucket link as birth chains it,
/// and the open-addressed edge index at most half full.
fn band_for(
    rows: &[crate::codegen_abi::PerryTrieNodeImageV2],
    published: &[Option<bool>],
) -> &'static crate::codegen_abi::PerryStaticBandV1 {
    use crate::codegen_abi::{
        PerryBandEdgeV1, PerryBandNodeV1, PerryStaticBandV1, SEED_IMAGE_NO_NODE,
    };
    use perry_abi::facts::{NO_NODE, edge_slot_hash};
    use perry_abi::{PerryBandFactsV1, PerryBandIdListV1, PerryBandNodeShapesV1};
    let mut nodes = vec![PerryBandNodeV1 {
        addr: std::ptr::null(),
        edge_hash: 0,
        parent: NO_NODE,
        next: NO_NODE,
        len: 0,
        backing_slots: 0,
        run: 0,
        published: 0,
        all_ptr: 1,
        image_plain: 0,
        _pad: 0,
    }];
    let mut heads: Vec<((u32, u64), u32)> = Vec::new();
    let (mut count, mut words) = (0u32, 0u64);
    for (i, row) in rows.iter().enumerate() {
        let id = i as u32 + 1;
        let parent = if row.parent == SEED_IMAGE_NO_NODE {
            0
        } else {
            row.parent + 1
        };
        let key = (parent, row.edge_hash);
        let next = match heads.iter_mut().find(|h| h.0 == key) {
            Some(h) => std::mem::replace(&mut h.1, id),
            None => {
                heads.push((key, id));
                NO_NODE
            }
        };
        let (on, plain) = published[i].map_or((0, 0), |plain| {
            count += 1;
            words += u64::from(row.len);
            (1, u8::from(plain))
        });
        nodes.push(PerryBandNodeV1 {
            addr: row.cell,
            edge_hash: row.edge_hash,
            parent,
            next,
            len: row.len,
            backing_slots: 0,
            run: 0,
            published: on,
            all_ptr: 1,
            image_plain: plain,
            _pad: 0,
        });
    }
    let cap = perry_abi::band_table_cap(heads.len());
    let mut edges = vec![PerryBandEdgeV1::EMPTY; cap];
    for &(key, head) in &heads {
        let mut at = edge_slot_hash(key.0, key.1) as usize & (cap - 1);
        while edges[at].head != NO_NODE {
            at = (at + 1) & (cap - 1);
        }
        edges[at] = PerryBandEdgeV1 {
            edge_hash: key.1,
            parent: key.0,
            head,
        };
    }
    // Node-shape rows as the driver writes them before any record is born
    // (no record here): the root owns its backing, every other node vacant.
    let shapes: Vec<PerryBandNodeShapesV1> = (0..nodes.len())
        .map(|id| PerryBandNodeShapesV1 {
            backing_owner: if id == 0 {
                perry_abi::facts::ROOT_NODE
            } else {
                NO_NODE
            },
            _pad: 0,
            family: PerryBandIdListV1::EMPTY,
            index: std::ptr::null(),
        })
        .collect();
    Box::leak(Box::new(PerryStaticBandV1 {
        fingerprint: perry_abi::static_band_fingerprint(),
        node_count: nodes.len() as u32,
        edge_cap: cap as u32,
        edge_len: heads.len() as u32,
        published: count,
        published_words: words,
        nodes: Box::leak(nodes.into_boxed_slice()).as_mut_ptr(),
        edges: Box::leak(edges.into_boxed_slice()).as_mut_ptr(),
        node_shapes: Box::leak(shapes.into_boxed_slice()).as_mut_ptr(),
        facts_cap: 16,
        facts_len: 0,
        facts: Box::leak(
            vec![
                PerryBandFactsV1 {
                    key: 0,
                    ids: PerryBandIdListV1::EMPTY
                };
                16
            ]
            .into_boxed_slice(),
        )
        .as_mut_ptr(),
        desc_nodes: 0,
        desc_row_count: 0,
        desc_rows: std::ptr::null(),
        complete: 0,
        builtins: 0,
        family_nodes: [0, 0],
        row_first: 0,
        row_count: 0,
        rows: std::ptr::null(),
        row_seeds: std::ptr::null(),
        desc_records: std::ptr::null(),
    }))
}

/// The `{value, done}` rows of [`born_seed_rows_walk`], and the list.
fn value_done_rows() -> (
    *mut ArrayHeader,
    [crate::codegen_abi::PerryTrieNodeImageV2; 2],
) {
    use crate::codegen_abi::{PerryTrieNodeImageV2, SEED_IMAGE_NO_NODE};
    let list = image_list([0, 1]);
    let k = keys();
    let rows = unsafe {
        [
            PerryTrieNodeImageV2 {
                parent: SEED_IMAGE_NO_NODE,
                len: 1,
                edge_hash: (*k[0].atom).hash,
                cell: list as *const u8,
            },
            PerryTrieNodeImageV2 {
                parent: 0,
                len: 2,
                edge_hash: (*k[1].atom).hash,
                cell: list as *const u8,
            },
        ]
    };
    (list, rows)
}

/// Adopt the `{value, done}` band into this thread's fresh trie.
fn adopt_value_done() -> (
    *mut ArrayHeader,
    [crate::codegen_abi::PerryTrieNodeImageV2; 2],
) {
    use crate::object::canonical_keys as ck;
    crate::test_support::bootstrap_test_thread();
    let (list, rows) = value_done_rows();
    ck::reset_for_test();
    let band = band_for(&rows, &[None, Some(true)]);
    let adopted = unsafe {
        let _no_gc = GcSuppressScope::new();
        ck::band::adopt_static_band(band, rows.len())
    };
    assert!(adopted, "a fresh trie adopts the band");
    (list, rows)
}

/// Does a walk of `{value, done}` reach `list` without minting?
fn walks_to(list: *mut ArrayHeader) -> bool {
    let minted = crate::object::canonical_keys::trie_minted();
    by_names(&[b"value", b"done"]) == list as u64
        && crate::object::canonical_keys::trie_minted() == minted
}

/// R-STATIC-BAND S1 (test 4): the adopted band IS the trie (image storage,
/// the band's published node found by a walk); minting past the band's
/// capacity appends the new nodes in a heap chunk behind the band array
/// (no band row copied) and rehashes the edge index into the heap, and the
/// band's nodes are still found.
#[test]
fn an_adopted_band_is_the_trie_in_place_and_grows_behind_it() {
    use crate::object::canonical_keys as ck;
    let _list = hold_list();
    let (list, _) = adopt_value_done();
    assert_eq!(ck::band::band_storage_is_image(), (true, true));
    assert_eq!(ck::band::band_node_heap_rows(), 0);
    assert_eq!(ck::band::band_nodes(), 2);
    assert!(
        walks_to(list),
        "a walk reaches the band's published node and mints none"
    );
    let minted = ck::trie_minted();
    for i in 0..64 {
        let name = format!("band_growth_{i}");
        by_names(&[name.as_bytes()]);
    }
    let grown = (ck::trie_minted() - minted) as usize;
    assert!(grown >= 64);
    assert_eq!(
        ck::band::band_storage_is_image(),
        (true, false),
        "the node column keeps the band array as its first chunk; the edge index rehashes to the heap"
    );
    assert_eq!(
        ck::band::band_node_heap_rows(),
        grown,
        "every node minted past the band is a heap-chunk row"
    );
    assert!(
        walks_to(list),
        "after the growth the band's nodes are still found"
    );
    for i in 0..64 {
        let name = format!("band_growth_{i}");
        let minted = ck::trie_minted();
        by_names(&[name.as_bytes()]);
        assert_eq!(
            ck::trie_minted(),
            minted,
            "a heap-chunk node is found again"
        );
    }
}

/// R-STATIC-BAND S1 (test 2, gc review C1): a second agent births its own
/// trie from the read-only image rows, never from the primary's adopted
/// band: heap storage, no band node, and no node of it holds anything but an
/// image cell (no primary-heap address).
#[test]
fn a_second_agent_births_from_the_read_only_rows_and_holds_no_primary_address() {
    use crate::object::canonical_keys as ck;
    let _list = hold_list();
    let (list, rows) = adopt_value_done();
    let band_nodes = ck::band::node_addrs();
    let rows_bits: Vec<(u32, u32, u64, usize)> = rows
        .iter()
        .map(|r| (r.parent, r.len, r.edge_hash, r.cell as usize))
        .collect();
    let (storage, owned, addrs) = std::thread::spawn(move || {
        crate::test_support::bootstrap_test_thread();
        ck::reset_for_test();
        let rows: Vec<crate::codegen_abi::PerryTrieNodeImageV2> = rows_bits
            .iter()
            .map(
                |&(parent, len, edge_hash, cell)| crate::codegen_abi::PerryTrieNodeImageV2 {
                    parent,
                    len,
                    edge_hash,
                    cell: cell as *const u8,
                },
            )
            .collect();
        let born = unsafe {
            let _no_gc = GcSuppressScope::new();
            ck::birth_seed_nodes(&rows)
        };
        assert!(born);
        (
            ck::band::band_storage_is_image(),
            ck::band::band_nodes(),
            ck::band::node_addrs(),
        )
    })
    .join()
    .expect("the worker births");
    assert_eq!(
        storage,
        (false, false),
        "the worker's tables are its own heap tables"
    );
    assert_eq!(owned, 0, "the worker owns no band node");
    assert_eq!(addrs.len(), band_nodes.len());
    for addr in addrs.iter().skip(1) {
        assert!(
            crate::gc::image_cells::is_image_cell(*addr),
            "a worker node holds {addr:#x}, not an image cell"
        );
    }
    assert!(walks_to(list), "the primary's band is untouched");
}

/// R-STATIC-BAND S1 (test 6, gc review C5): a prune that keeps image lists
/// alive keeps every band node (an image list is never dead).
#[test]
fn a_prune_keeps_every_band_node() {
    let _list = hold_list();
    let (list, _) = adopt_value_done();
    crate::object::canonical_keys::prune_dead_canonical_keys(&|addr| {
        !crate::gc::image_cells::is_image_cell(addr)
    });
    assert_eq!(crate::object::canonical_keys::band::band_nodes(), 2);
    assert!(walks_to(list), "the band's nodes survive the prune");
}

/// Twin: a prune that calls image lists dead retires a band node (a debug
/// build stops at the C5 assert; a release build loses the node and the walk
/// mints a second list).
#[test]
#[cfg_attr(debug_assertions, should_panic(expected = "retired"))]
fn sabotaged_prune_killing_image_lists_retires_a_band_node() {
    let _list = hold_list();
    let (list, _) = adopt_value_done();
    crate::object::canonical_keys::prune_dead_canonical_keys(&|_| true);
    assert!(
        !walks_to(list),
        "the twin must go red: the band node is gone and the walk mints"
    );
}

/// GC review (S1-rest, item 2): a snapshot restore rewrites every node row,
/// so it refuses an adopted band instead of writing run-time rows into band
/// rows (C4/C5). Production restores run on a fresh replay thread's trie.
#[test]
#[should_panic(expected = "snapshot restore on an adopted band")]
fn a_snapshot_restore_refuses_an_adopted_band() {
    let _list = hold_list();
    adopt_value_done();
    crate::object::canonical_keys::band::snapshot_reset_for_test();
}

/// The `{value, done}` image list's two trie nodes (ordinals 0, 1).
fn value_done_nodes(
    list: *mut ArrayHeader,
    k: &[PerryLayoutKey],
) -> [crate::codegen_abi::PerryTrieNodeImageV2; 2] {
    use crate::codegen_abi::{PerryTrieNodeImageV2, SEED_IMAGE_NO_NODE};
    unsafe {
        [
            PerryTrieNodeImageV2 {
                parent: SEED_IMAGE_NO_NODE,
                len: 1,
                edge_hash: (*k[0].atom).hash,
                cell: list as *const u8,
            },
            PerryTrieNodeImageV2 {
                parent: 0,
                len: 2,
                edge_hash: (*k[1].atom).hash,
                cell: list as *const u8,
            },
        ]
    }
}

/// The exact-facts key of a two-key, two-slot plain record on band node 2
/// (the driver's fold, `perry_abi::facts`).
fn value_done_facts() -> u64 {
    use perry_abi::facts as f;
    f::integrity_facts_key(
        f::facts_finish(f::facts_fold_scalars(perry_abi::facts::ScalarFacts {
            list: f::list_identity(2, 0),
            logical_key_count: 2,
            live_inline_slot_count: 2,
            ..Default::default()
        })),
        0,
    )
}

/// R-STATIC-BAND S4.4 (R-RECORD-IMAGE): a band descriptor row whose record
/// facts the driver derived, born on the `{value, done}` image list by
/// `birth_declared_row`: (born, records `ShapeSlab::written` derived during
/// the birth, the verifier's verdict against the computed record).
fn born_desc_row(sabotage: bool, flags: u32) -> (bool, u32, Option<String>) {
    born_desc_row_from(sabotage, flags, None)
}

/// [`born_desc_row`], the record copied from `image` when given (R-ROW-IMAGE).
fn born_desc_row_from(
    sabotage: bool,
    flags: u32,
    image: Option<perry_abi::shape_record::PerryShapeRecordV1>,
) -> (bool, u32, Option<String>) {
    use crate::codegen_abi::{PerryBandDescRowV1, ShapeId};
    use crate::object::canonical_keys as ck;
    let _list = hold_list();
    crate::test_support::bootstrap_test_thread();
    let list = image_list([0, 1]);
    let rows = value_done_nodes(list, keys());
    ck::reset_for_test();
    let word = LayoutWord(fixture_word(0x3a7));
    let id = ShapeId(word.0.wrapping_add(0x10000));
    let facts = value_done_facts();
    let row = PerryBandDescRowV1 {
        desc: std::ptr::null(),
        node: 2,
        first_new: 0,
        end_new: 0,
        flags,
        enum_bits: perry_abi::facts::ENUM_ANY,
        _pad: 0,
        facts,
        // A bit no key of the list holds in this agent: birth drops it.
        colour_mask: [1 << 5, 0],
        colour_store_mask: [1 << 5, 0],
        proto_cell: std::ptr::null_mut(),
    };
    unsafe {
        let _no_gc = GcSuppressScope::new();
        assert!(ck::birth_seed_nodes(&rows));
        let keys =
            ck::seed_image_node_keys(&ck::SharedLayout::shape_cache_entry(), 1, list, 2, true);
        let before = shapes::shapes_store::written_calls();
        shapes::DESC_ROW_SABOTAGE.with(|s| s.set(sabotage));
        let born = shapes::birth_declared_row(
            id,
            word,
            0,
            keys.view(),
            DeclaredRow {
                key_count: 2,
                slot_count: 2,
                proto_id: shapes::PROTO_ID_DEFAULT,
                rep: 0,
            },
            &row,
            image.as_ref(),
        );
        shapes::DESC_ROW_SABOTAGE.with(|s| s.set(false));
        let derived = shapes::shapes_store::written_calls() - before;
        let differs = born
            .then(|| shapes::born_declared_row_differs(word, facts))
            .flatten();
        (born, derived, differs)
    }
}

const DESC_ROW_PLAIN: u32 =
    crate::codegen_abi::DESC_ROW_RECORD | crate::codegen_abi::DESC_ROW_NO_FUNCTION_METHOD;

/// R-STATIC-BAND S4.4: a descriptor row's record is copied from the row: no
/// list derivation runs (`written` derives nothing), and it equals the record
/// `install_declared_layout` computes, indexed under its facts key and in its
/// list's family.
#[test]
fn a_desc_row_record_is_copied_not_derived() {
    let (born, derived, differs) = born_desc_row(false, DESC_ROW_PLAIN);
    assert!(born, "the row's record is born");
    assert_eq!(derived, 0, "a copied row derives nothing from its list");
    assert_eq!(differs, None, "the copied record is the computed one");
}

/// Twin: a birth that loses the row's enumeration bits differs.
#[test]
fn sabotaged_desc_row_birth_dropping_enum_bits_differs_from_the_computed_record() {
    let (born, _, differs) = born_desc_row(true, DESC_ROW_PLAIN);
    assert!(born);
    assert!(differs.is_some(), "the twin must go red");
}

/// R-ROW-IMAGE (desc rows): the driver's record of the `{value, done}` row
/// (`desc_seed_row` over the row's facts), with `enum_bits` as the row's.
fn desc_image_row(enum_bits: u32) -> perry_abi::shape_record::PerryShapeRecordV1 {
    perry_abi::shape_record::desc_seed_row(perry_abi::shape_record::DescRowInputs {
        count: 2,
        slot_count: 2,
        rep: 0,
        node: 2,
        proto_id: shapes::PROTO_ID_DEFAULT,
        summary: 0,
        no_function_method: true,
        element_descriptors: false,
        enum_bits,
        mapped: false,
        optional_trail: false,
        colour_mask: [1 << 5, 0],
        colour_store_mask: [1 << 5, 0],
    })
}

/// R-ROW-IMAGE (desc rows): a descriptor row's record copied from the
/// driver's image record is the computed one, indexed and in its family,
/// with no list derivation.
#[test]
fn a_desc_image_row_is_the_computed_record() {
    let (born, derived, differs) = born_desc_row_from(
        false,
        DESC_ROW_PLAIN,
        Some(desc_image_row(perry_abi::facts::ENUM_ANY)),
    );
    assert!(born, "the row's record is born");
    assert_eq!(derived, 0, "a copied row derives nothing from its list");
    assert_eq!(differs, None, "the copied record is the computed one");
}

/// Twin: an image record that lost the enumeration bits differs.
#[test]
fn a_desc_image_row_without_its_enum_bits_differs_from_the_computed_record() {
    let (born, _, differs) = born_desc_row_from(false, DESC_ROW_PLAIN, Some(desc_image_row(0)));
    assert!(born);
    assert!(differs.is_some(), "the twin must go red");
}

/// R-PROTO-STATIC: a row naming a class prototype whose cell is not this
/// agent's identity word of the descriptor's prototype is refused, with
/// nothing published (the caller computes it).
#[test]
fn a_desc_row_whose_prototype_is_not_the_descriptors_is_refused() {
    let (born, derived, _) = born_desc_row(
        false,
        DESC_ROW_PLAIN | crate::codegen_abi::DESC_ROW_CLASS_PROTO,
    );
    assert!(!born, "the row is refused");
    assert_eq!(derived, 0);
}

/// R-STATIC-BAND S4.4: an UNBANDED imaged row (past its node's band
/// capacity) is skipped by `birth_seed_records` and born by
/// `birth_unbanded_row`: the computed record, indexed by birth itself, with
/// no list derivation.
fn born_unbanded_row(
    sabotage: Option<shapes::SeedRecordSabotage>,
) -> (u32, bool, u32, Option<&'static str>) {
    use crate::codegen_abi::{
        PerrySeedImageEntryV2, SEED_KEYS_PLAIN, SEED_RECORD_IMAGED, SEED_RECORD_UNBANDED,
    };
    use crate::object::canonical_keys as ck;
    let _list = hold_list();
    crate::test_support::bootstrap_test_thread();
    let list = image_list([0, 1]);
    let k = keys();
    let rows = value_done_nodes(list, k);
    ck::reset_for_test();
    let mut seed = Seed::new(0x3a8, b"value\0done\0");
    let row = seed.row(Some(k), list);
    let word = seed.word();
    let entry = PerrySeedImageEntryV2 {
        node: 1,
        flags: SEED_KEYS_PLAIN | SEED_RECORD_IMAGED | SEED_RECORD_UNBANDED,
        facts: value_done_facts(),
        colour_mask: [1 << 5, 0],
        colour_store_mask: [1 << 5, 0],
    };
    let birth = || unsafe {
        let _no_gc = GcSuppressScope::new();
        assert!(ck::birth_seed_nodes(&rows));
        let mut born = [0u64];
        let banded = shapes::birth_seed_records(&[row], &[entry], &mut born, false, None);
        let before = shapes::shapes_store::written_calls();
        let unbanded = shapes::birth_unbanded_row(&row, &entry, false);
        let derived = shapes::shapes_store::written_calls() - before;
        (
            banded + born[0] as u32,
            unbanded,
            derived,
            shapes::born_seed_record_differs(&row, &entry, word),
        )
    };
    match sabotage {
        Some(which) => shapes::with_seed_record_sabotage(which, birth),
        None => birth(),
    }
}

#[test]
fn an_unbanded_row_is_born_after_the_band_rows_as_the_computed_record() {
    let (banded, unbanded, derived, differs) = born_unbanded_row(None);
    assert_eq!(banded, 0, "birth_seed_records leaves an unbanded row");
    assert!(unbanded, "birth_unbanded_row bears it");
    assert_eq!(derived, 0, "a copied row derives nothing from its list");
    assert_eq!(
        differs, None,
        "the born record is the computed one, indexed, in its family"
    );
}

/// Twin: an unbanded birth that skips the facts index differs.
#[test]
fn sabotaged_unbanded_birth_without_the_facts_index_differs() {
    let (_, unbanded, _, differs) =
        born_unbanded_row(Some(shapes::SeedRecordSabotage::SkipFactsIndex));
    assert!(unbanded);
    assert_eq!(differs, Some("exact-facts index"), "the twin must go red");
}

/// A ConstFn seed's image storage as the driver lays it out: the bodies, then
/// the writable extension. Never freed, as the program image.
#[repr(C)]
struct ConstFnStorage {
    entries: [crate::codegen_abi::ConstFnStaticEntry; 1],
    header: perry_abi::shape_record::PerryShapeExtrasV1<usize>,
}

fn constfn_storage() -> &'static mut ConstFnStorage {
    use perry_abi::shape_record::{ConstFnSlotInfo, PerryShapeExtrasV1};
    let info = crate::fn_info!(constfn_fixture_body, 0;
        with_flags(crate::codegen_abi::FN_PERMANENT_IMAGE));
    Box::leak(Box::new(ConstFnStorage {
        entries: [crate::codegen_abi::ConstFnStaticEntry { slot: 1, info }],
        header: PerryShapeExtrasV1 {
            constfn_infos: Box::<[ConstFnSlotInfo]>::from([ConstFnSlotInfo {
                slot: 1,
                info: info as usize as u64,
            }])
            .into(),
            brands: Box::<[u64]>::default().into(),
            tail_to_any: Box::<[std::sync::atomic::AtomicU32]>::default().into(),
            to_nopointer: 0.into(),
            to_any: 0.into(),
            rollback_parent: 0.into(),
            created_birth_shape: 0.into(),
            field_define_target: 0,
            integrity_targets: [0; 3],
            integrity_flags: 0,
            steps: 0,
        },
    }))
}

/// The primary's adoption of two ConstFn seeds on `storage`, then `after`
/// with the two seed rows and their words.
fn adopted_constfn_seeds(
    storage: [*mut ConstFnStorage; 2],
    after: impl FnOnce(&[PerryStaticSeedV1; 2], [LayoutWord; 2]),
) {
    use crate::codegen_abi::{PerrySeedImageEntryV2, SEED_KEYS_PLAIN, SEED_RECORD_IMAGED};
    use crate::object::canonical_keys as ck;
    let _list = hold_list();
    crate::test_support::bootstrap_test_thread();
    let list = image_list([0, 1]);
    let k = keys();
    let nodes = value_done_nodes(list, k);
    ck::reset_for_test();
    let mut seeds = [
        Seed::new(0x3b1, b"value\0done\0"),
        Seed::new(0x3b2, b"value\0done\0"),
    ];
    let words = [seeds[0].word(), seeds[1].word()];
    let mut storage = storage.into_iter();
    let rows = seeds.each_mut().map(|seed| {
        let mut row = seed.row(Some(k), list);
        row.rep = 0b11 << 2;
        row.constfn = storage.next().unwrap().cast();
        row.constfn_count = 1;
        row
    });
    // The band indexes an adopted row; birth reads no facts key here.
    let entries = [(); 2].map(|()| PerrySeedImageEntryV2 {
        node: 1,
        flags: SEED_KEYS_PLAIN | SEED_RECORD_IMAGED,
        facts: 0,
        colour_mask: [0; 2],
        colour_store_mask: [0; 2],
    });
    crate::object::layout_probe::with_driver_colouring_for_test(Some(false), || unsafe {
        let _no_gc = GcSuppressScope::new();
        assert!(ck::birth_seed_nodes(&nodes));
        ck::seed_image_node_keys(&ck::SharedLayout::shape_cache_entry(), 1, list, 2, true);
        let mut born = [0u64];
        assert_eq!(
            shapes::birth_seed_records(&rows, &entries, &mut born, true, None),
            2
        );
        after(&rows, words);
    });
}

/// `perry_image_restart_v1` and the next run's seeds: both first-run records
/// are still present, so the seeds answer from them. Each keeps its own image
/// header and learned bit, and no header gets a second record.
#[test]
fn a_restart_reseeds_on_the_kept_image_records() {
    let storage = [constfn_storage(), constfn_storage()].map(|s| &raw mut *s);
    adopted_constfn_seeds(storage, |rows, words| {
        let to_any = || {
            storage
                .map(|s| unsafe { &(*s).header.to_any }.load(std::sync::atomic::Ordering::Relaxed))
        };
        let owners = shapes::verify_extras_owners();
        assert!(owners.1 >= 2, "both records are image-owned: {owners:?}");
        // The second record learns through its header; the first does not.
        assert!(
            shapes::shape_record_for_word(words[1])
                .unwrap()
                .deprecate_special_to_any(1)
        );
        assert_eq!(to_any(), [0, 2]);
        crate::image_restart::perry_image_restart_v1();
        for row in rows {
            static_shapes::install_image_seed(row);
        }
        assert_eq!(shapes::verify_extras_owners(), owners);
        assert_eq!(to_any(), [0, 2], "the restart and the seeds keep the bits");
        // The live records still read and write these headers: the second
        // knows its bit, the first learns it now.
        let learns = words.map(|word| {
            shapes::shape_record_for_word(word)
                .unwrap()
                .deprecate_special_to_any(1)
        });
        assert_eq!((learns, to_any()), ([true, false], [2, 2]));
    });
}

/// Twin: two seeds whose rows name one header (a copied record that keeps the
/// tagged word) are refused at adoption.
#[test]
#[should_panic(expected = "two live shape records hold one extension")]
fn sabotaged_adoption_of_one_header_by_two_records_is_refused() {
    let one = &raw mut *constfn_storage();
    adopted_constfn_seeds([one; 2], |_, _| {
        shapes::verify_extras_owners();
    });
}

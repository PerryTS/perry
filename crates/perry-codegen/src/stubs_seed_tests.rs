use super::*;
use crate::stubs::SeedImage;

static NO_LONG_KEYS: std::collections::BTreeSet<(String, u64)> = std::collections::BTreeSet::new();

#[test]
fn key_record_names_spell_their_keys() {
    assert_eq!(
        key_record_spelling("perry_key_0_6c656e677468"),
        Some((false, b"length".to_vec()))
    );
    assert_eq!(
        key_record_spelling("_perry_key_1_eda080"),
        Some((true, vec![0xed, 0xa0, 0x80]))
    );
    for other in [
        "perry_key_0_",
        "perry_key_0_6",
        "perry_key_2_61",
        "perry_key_0_zz",
        "perry_atom_61",
        "perry_image_literal_0_61",
    ] {
        assert_eq!(key_record_spelling(other), None, "{other}");
    }
}

#[test]
fn atom_image_names_the_records_strings_and_counts_one_byte_keys() {
    let keys: std::collections::BTreeSet<(bool, Vec<u8>)> = [
        (false, b"a".to_vec()),
        (false, b"length".to_vec()),
        (false, b"name".to_vec()),
    ]
    .into_iter()
    .collect();
    let ll = atom_image_ll(
        &keys,
        &NO_LONG_KEYS,
        false,
        None,
        Some("x86_64-unknown-linux-gnu"),
    );
    assert!(ll.contains("@perry_image_literal_0_6c656e677468 = external global i8"));
    assert!(!ll.contains("perry_image_literal_0_61 "));
    assert!(ll.contains(&format!(
        "{{ i64 {}, ptr getelementptr (i8, ptr @perry_image_literal_0_6e616d65, i64 8) }}",
        crate::strings::fnv1a(b"name") as i64
    )));
    assert!(ll.contains(
        "@perry_program_atom_image = constant { i32, i32, i32, i32, i32, i32, i32, i32, ptr, ptr, ptr, ptr, [2 x { i64, ptr }] } { i32 2, i32 3, i32 0, i32 0, i32 0, i32 0, i32 0, i32 0, ptr null, ptr null, ptr null, ptr null,"
    ));
    assert!(!ll.contains("perry_atom_slots"));
    let verify = atom_image_ll(
        &keys,
        &NO_LONG_KEYS,
        true,
        None,
        Some("x86_64-unknown-linux-gnu"),
    );
    assert!(verify.contains(
        "{ i32 2, i32 3, i32 1, i32 0, i32 0, i32 0, i32 0, i32 0, ptr null, ptr null, ptr null,"
    ));
}

/// A text of more than 64 bytes is an entry like any other, by the image
/// string and the hash its record's name gives; an atom record of the same
/// text is no second row.
#[test]
fn a_long_key_is_an_entry_and_no_runtime_row() {
    let text = [b'x'; 98];
    let hash = crate::strings::fnv1a(&text);
    let image = crate::codegen::image_record_symbol_of(&text, false);
    let long = [(image.clone(), hash)].into_iter().collect();
    let runtime = RuntimeAtoms {
        bound: 1,
        entry_bytes: 16,
        entry_align: 8,
        named: [text.to_vec(), vec![b'y'; 98]].into_iter().collect(),
        complete: true,
        colours: None,
    };
    let ll = atom_image_ll(
        &Default::default(),
        &long,
        false,
        Some(runtime),
        Some("x86_64-unknown-linux-gnu"),
    );
    assert!(ll.contains(&format!(
        "{{ i64 {}, ptr getelementptr (i8, ptr @{image}, i64 8) }}",
        hash as i64
    )));
    assert!(
        ll.contains("{ i32 1, i32 1, i32 0,"),
        "one entry, one record"
    );
    assert!(
        ll.contains("@perry_atom_runtime_rows = internal constant [1 x ptr] [ptr @perry_atom_7979")
    );
}

/// SEEDLINK S1: the slot array is zero-initialised storage (no file
/// bytes: no section, no row) in a capacity that takes the bound without
/// growing; `slot_of` names, for the one-character strings then the
/// entries, the slot the runtime's placement gives each. SEEDEXT1: the
/// rows have the runtime archive's entry layout, recorded in the image.
#[test]
fn atom_slots_are_zero_storage_and_slot_of_follows_the_runtime_rule() {
    let keys: std::collections::BTreeSet<(bool, Vec<u8>)> =
        [(false, b"length".to_vec()), (false, b"name".to_vec())]
            .into_iter()
            .collect();
    let runtime = |bound| {
        Some(RuntimeAtoms {
            bound,
            entry_bytes: 16,
            entry_align: 8,
            named: Default::default(),
            complete: false,
            colours: None,
        })
    };
    let ll = atom_image_ll(
        &keys,
        &NO_LONG_KEYS,
        false,
        runtime(1000),
        Some("x86_64-unknown-linux-gnu"),
    );
    let capacity = perry_abi::atom_slot_capacity(128 + 2 + 1000);
    assert_eq!(capacity, 4096);
    assert!(ll.contains(&format!(
        "@perry_atom_slots = internal global [{} x i8] zeroinitializer, align 16\n",
        capacity * 16
    )));
    assert!(ll.contains(&format!(
        "i32 2, i32 2, i32 0, i32 {capacity}, i32 16, i32 8, i32 0, i32 0, ptr @perry_atom_slots, ptr @perry_atom_slot_of, ptr null,"
    )));
    // An entry of another layout (external-gc's carries its root tag):
    // the same slots, rows of its size.
    let wide = atom_image_ll(
        &keys,
        &NO_LONG_KEYS,
        false,
        Some(RuntimeAtoms {
            bound: 1000,
            entry_bytes: 24,
            entry_align: 8,
            named: Default::default(),
            complete: false,
            colours: None,
        }),
        Some("x86_64-unknown-linux-gnu"),
    );
    assert!(wide.contains(&format!(
        "@perry_atom_slots = internal global [{} x i8] zeroinitializer, align 16\n",
        capacity * 24
    )));
    assert!(wide.contains(&format!(
        "i32 {capacity}, i32 24, i32 8, i32 0, i32 0, ptr @perry_atom_slots"
    )));
    let hashes = (0u8..128).map(|b| crate::strings::fnv1a(&[b])).chain([
        crate::strings::fnv1a(b"length"),
        crate::strings::fnv1a(b"name"),
    ]);
    let slot_of: Vec<String> = perry_abi::atom_slot_indices(hashes, capacity)
        .iter()
        .map(|i| format!("i32 {i}"))
        .collect();
    assert!(ll.contains(&format!(
        "@perry_atom_slot_of = internal constant [130 x i32] [{}], align 4",
        slot_of.join(", ")
    )));
    // Every row has its own slot.
    let mut seen = std::collections::HashSet::new();
    for s in &slot_of {
        assert!(seen.insert(s.clone()));
    }
    let macho = atom_image_ll(
        &keys,
        &NO_LONG_KEYS,
        false,
        runtime(0),
        Some("arm64-apple-macosx15.0"),
    );
    assert!(!macho.contains("section"));
    assert!(
        macho.contains("[8192 x i8] zeroinitializer"),
        "130 atoms: 2 x 130 rounds up to 512 rows"
    );
}

/// R-ATOM-PLACED: every named atom spelling that is not an entry's nor one
/// byte is a row naming its record, placed after the entries by the runtime's rule; the image says how
/// many and whether they are complete. Without a runtime archive there
/// are no rows.
#[test]
fn runtime_atoms_are_rows_naming_their_records_after_the_entries() {
    let keys: std::collections::BTreeSet<(bool, Vec<u8>)> =
        [(false, b"length".to_vec()), (false, b"name".to_vec())]
            .into_iter()
            .collect();
    let named: std::collections::BTreeSet<Vec<u8>> = [
        b"length".to_vec(),
        b"q".to_vec(),
        b"highWaterMark".to_vec(),
        b"cwd".to_vec(),
    ]
    .into_iter()
    .collect();
    let ll = atom_image_ll(
        &keys,
        &NO_LONG_KEYS,
        false,
        Some(RuntimeAtoms {
            bound: 4,
            entry_bytes: 16,
            entry_align: 8,
            named,
            complete: true,
            colours: None,
        }),
        Some("x86_64-unknown-linux-gnu"),
    );
    assert!(
        ll.contains("@perry_atom_637764 = external global i8"),
        "{ll}"
    );
    assert!(ll.contains("@perry_atom_6869676857617465724d61726b = external global i8"));
    assert!(
        !ll.contains("@perry_atom_6c656e677468 "),
        "an entry's spelling is no row"
    );
    assert!(
        !ll.contains("@perry_atom_71 "),
        "a one-byte spelling is no row"
    );
    assert!(ll.contains(
        "@perry_atom_runtime_rows = internal constant [2 x ptr] [ptr @perry_atom_637764, ptr @perry_atom_6869676857617465724d61726b], align 8"
    ));
    let capacity = perry_abi::atom_slot_capacity(128 + 2 + 4);
    assert!(ll.contains(&format!(
        "i32 2, i32 2, i32 0, i32 {capacity}, i32 16, i32 8, i32 2, i32 1, ptr @perry_atom_slots, ptr @perry_atom_slot_of, ptr @perry_atom_runtime_rows,"
    )));
    let hashes = (0u8..128).map(|b| crate::strings::fnv1a(&[b])).chain(
        [b"length".as_slice(), b"name", b"cwd", b"highWaterMark"].map(crate::strings::fnv1a),
    );
    let slot_of: Vec<String> = perry_abi::atom_slot_indices(hashes, capacity)
        .iter()
        .map(|i| format!("i32 {i}"))
        .collect();
    assert!(ll.contains(&format!(
        "@perry_atom_slot_of = internal constant [132 x i32] [{}], align 4",
        slot_of.join(", ")
    )));
    let none = atom_image_ll(
        &keys,
        &NO_LONG_KEYS,
        false,
        None,
        Some("x86_64-unknown-linux-gnu"),
    );
    assert!(!none.contains("perry_atom_runtime_rows"));
}

/// R-COLOUR-CONST: the colour image names each coloured key's image
/// string by the symbol its atom image entry (or the runtime's
/// one-character string) names, holds a flagless key's slot plus one and
/// indexes only flagless bits by hash, as the agent's seed does. A colour
/// that does not fit a mask colours nothing; without rows the image has
/// no colouring (the agent computes it).
#[test]
fn colour_image_names_the_entries_strings_and_indexes_flagless_bits() {
    let keys: std::collections::BTreeSet<(bool, Vec<u8>)> =
        [(false, b"length".to_vec()), (false, b"name".to_vec())]
            .into_iter()
            .collect();
    let row = |bytes: &[u8], bit, slot, flagless| ColourRow {
        bit,
        slot,
        bytes: bytes.to_vec(),
        flagless,
    };
    let rows = vec![
        row(b"name", 3, 1, true),
        row(b"length", 0, 0, false),
        row(b"x", 5, 2, true),
        row(b"big", 127, 0, true),
    ];
    let image = |colours| {
        atom_image_ll(
            &keys,
            &NO_LONG_KEYS,
            false,
            Some(RuntimeAtoms {
                bound: 0,
                entry_bytes: 16,
                entry_align: 8,
                named: Default::default(),
                complete: true,
                colours,
            }),
            Some("x86_64-unknown-linux-gnu"),
        )
    };
    let ll = image(Some(rows));
    assert_eq!(
        ll.matches("@perry_image_literal_0_6e616d65 = external global i8")
            .count(),
        1,
        "one declaration per image symbol"
    );
    assert!(ll.contains("@perry_image_literal_0_78 = external global i8"));
    let mut atoms = vec!["ptr null".to_string(); 127];
    atoms[0] = "ptr getelementptr (i8, ptr @perry_image_literal_0_6c656e677468, i64 8)".into();
    atoms[3] = "ptr getelementptr (i8, ptr @perry_image_literal_0_6e616d65, i64 8)".into();
    atoms[5] = "ptr getelementptr (i8, ptr @perry_image_literal_0_78, i64 8)".into();
    let mut slots = vec!["i32 0".to_string(); 127];
    slots[3] = "i32 2".into();
    slots[5] = "i32 3".into();
    let index = perry_abi::colour_index([
        (crate::strings::fnv1a(b"name"), 3),
        (crate::strings::fnv1a(b"x"), 5),
    ]);
    let index: Vec<String> = index.iter().map(|b| format!("i8 {b}")).collect();
    assert!(ll.contains(&format!(
        "@perry_colour_image = internal constant {{ [127 x ptr], [127 x i32], [256 x i8] }} {{ [127 x ptr] [{}], [127 x i32] [{}], [256 x i8] [{}] }}, align 8",
        atoms.join(", "),
        slots.join(", "),
        index.join(", ")
    )), "{ll}");
    assert!(ll.contains("ptr @perry_atom_slot_of, ptr null, ptr @perry_colour_image,"));
    let none = image(None);
    assert!(!none.contains("perry_colour_image"));
    assert!(none.contains("ptr @perry_atom_slot_of, ptr null, ptr null,"));
}

#[test]
fn wasm_seed_is_relocated_image_data_without_a_constructor() {
    let shape = crate::BirthShape {
        keys: b"wrt2cSharedKey\0other\0".to_vec(),
        key_count: 2,
        live: 2,
        proto: crate::BirthProto::Literal,
        typed: None,
        rep: 0,
        constfn: vec![],
        private: vec![],
        brands: vec![],
        attrs: vec![],
    };
    let ll = static_shape_seed_ll_impl(&[(0x1000_0042, shape)], true, Some("wasm32-wasip2"));
    assert!(
        ll.contains("@perry_atom_77727432635368617265644b6579 = weak_odr"),
        "{ll}"
    );
    assert!(ll.contains("section \"perry_atoms\""), "{ll}");
    assert!(ll.contains("section \"perry_strings\""), "{ll}");
    assert!(ll.contains("section \"perry_realm\""), "{ll}");
    assert!(
        ll.contains("i32 ptrtoint (ptr getelementptr (i8, ptr @perry_image_literal_0_"),
        "{ll}"
    );
    assert!(
        ll.contains("i32 2147418112"),
        "string tag is the constant upper half: {ll}"
    );
    assert!(
        ll.contains("ptr @perry_static_seed_atoms_0, ptr getelementptr"),
        "{ll}"
    );
    assert!(
        ll.contains("comdat($perry_atom_77727432635368617265644b6579)"),
        "{ll}"
    );
    assert!(
        ll.contains(".no_dead_strip perry_atom_77727432635368617265644b6579"),
        "{ll}"
    );
    assert!(!ll.contains("llvm.global_ctors"), "{ll}");
    assert!(!ll.contains("seed_plain_by_names"), "{ll}");
    // Keep all ILP32 relocation/section assertions active without WASI.
    // Native emission requires the optional WebAssembly backend.
    if cfg!(feature = "target-wasi") {
        compile_ll_to_object(&ll, Some("wasm32-wasip2"))
            .expect("ILP32 image seed relocations compile");
    }
}

/// GNU ld < 2.36 (the glibc 2.31 release floor ships binutils 2.35) fails
/// a link whose `perry_realm` output has both SHF_LINK_ORDER and plain
/// inputs, so on ELF a seed's key list is tied to the table that names
/// it, and the table is defined before the list's section directive.
#[test]
fn elf_seed_key_lists_are_tied_to_the_seed_table() {
    let shape = crate::BirthShape {
        keys: b"u\0v\0".to_vec(),
        key_count: 2,
        live: 2,
        proto: crate::BirthProto::Literal,
        typed: None,
        rep: 0,
        constfn: Vec::new(),
        private: Vec::new(),
        brands: Vec::new(),
        attrs: Vec::new(),
    };
    for triple in ["x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu"] {
        let ll = static_shape_seed_ll_impl(&[(0x1000_0042, shape.clone())], true, Some(triple));
        let list = ll
            .lines()
            .find(|line| line.starts_with("@perry_seed_list_75007600 = "))
            .unwrap_or_else(|| panic!("{triple}: no seed list\n{ll}"));
        assert!(
            list.ends_with(
                "section \"perry_realm\", align 8, !associated !{ptr @perry_static_seeds}"
            ),
            "{triple}: {list}"
        );
        let table = ll.find("@perry_static_seeds = constant").unwrap();
        assert!(
            table < ll.find("@perry_seed_list_75007600 = ").unwrap(),
            "{triple}: {ll}"
        );
        // The table the cells are linked to survives --gc-sections with them.
        let used = ll
            .lines()
            .find(|line| line.starts_with("@llvm.used = "))
            .unwrap_or_default();
        assert!(used.contains("ptr @perry_static_seeds"), "{triple}: {ll}");
    }
    let apple =
        static_shape_seed_ll_impl(&[(0x1000_0042, shape)], true, Some("aarch64-apple-darwin"));
    assert!(!apple.contains("!associated"), "{apple}");
    assert!(!apple.contains("ptr @perry_static_seeds]"), "{apple}");
}

/// R-CLASS-KEYS-IMAGE: one list cell per key sequence, under the name a
/// module's class keys global links to. Two seeds with the same keys (and
/// different reps) name the one cell; other keys get their own.
#[test]
fn seeds_with_the_same_keys_share_one_linkable_list_cell() {
    let seed = |keys: &[u8], count: u32, rep: u64| crate::BirthShape {
        keys: keys.to_vec(),
        key_count: count,
        live: count,
        proto: crate::BirthProto::Literal,
        typed: None,
        rep,
        constfn: Vec::new(),
        private: Vec::new(),
        brands: Vec::new(),
        attrs: Vec::new(),
    };
    let a = seed(b"u\0v\0", 2, 0);
    let b = seed(b"u\0v\0", 2, 0b0101);
    let c = seed(b"u\0", 1, 0);
    assert_eq!(seed_list_symbol(&a), seed_list_symbol(&b));
    assert_eq!(
        seed_list_symbol(&a).as_deref(),
        Some("perry_seed_list_75007600")
    );
    assert_eq!(
        seed_list_symbol(&c).as_deref(),
        Some("perry_seed_list_7500")
    );
    // A key the pool cannot image, or a count that disagrees, has no cell.
    assert_eq!(seed_list_symbol(&seed(b"u\0\0", 2, 0)), None);
    assert_eq!(seed_list_symbol(&seed(b"\xff\0", 1, 0)), None);
    let long = seed(&[b'k'; 60], 1, 0);
    assert!(
        seed_list_symbol(&long)
            .unwrap()
            .starts_with("perry_seed_list_s60_"),
        "a long sequence is named by its digest"
    );
    let ll = static_shape_seed_ll_impl(
        &[(0x1000_0042, a), (0x1000_0043, b), (0x1000_0044, c)],
        true,
        Some("x86_64-unknown-linux-gnu"),
    );
    let defs = |name: &str| {
        ll.lines()
            .filter(|line| line.starts_with(&format!("@{name} = global ")))
            .count()
    };
    assert_eq!(defs("perry_seed_list_75007600"), 1, "{ll}");
    assert_eq!(defs("perry_seed_list_7500"), 1, "{ll}");
    assert_eq!(
        ll.matches("ptr getelementptr (i8, ptr @perry_seed_list_75007600, i64 8)")
            .count(),
        2,
        "both seeds of the sequence name its one cell: {ll}"
    );
    // Every agent links the one cell: it has no room past its keys, so
    // the trie can never append into it in place (`append_at_tip`).
    for line in ll
        .lines()
        .filter(|line| line.starts_with("@perry_seed_list_") && !line.contains("_node = "))
    {
        let init = line
            .split_once("{ i8 ")
            .map(|x| x.1)
            .unwrap_or_else(|| panic!("{line}"));
        let fields: Vec<&str> = init.split(", ").take(6).collect();
        assert_eq!(fields[4], fields[5], "length == capacity: {line}");
    }
}

/// R-STATIC-BAND S4.1 (R-BAND-COMPLETE): the band header is complete
/// unless the pre-pass reported a startup descriptor the walk installs
/// without a row.
#[test]
fn a_walked_descriptor_clears_the_band_complete_flag() {
    let shape = crate::BirthShape {
        keys: b"u\0v\0".to_vec(),
        key_count: 2,
        live: 2,
        proto: crate::BirthProto::Literal,
        typed: None,
        rep: 0,
        constfn: Vec::new(),
        private: Vec::new(),
        brands: Vec::new(),
        attrs: Vec::new(),
    };
    let seeds = vec![(0x1000_0042, shape)];
    let plan = crate::ProgramLayoutOrdinals::assign(
        crate::layout_ordinals::native_inputs(),
        seeds
            .iter()
            .map(|(id, shape)| crate::layout_ordinals::identity_input(shape, *id)),
    )
    .expect("seed plan");
    let header = |rows: &[crate::layout_ordinals::DescBandRow]| {
        let ll = static_shape_seed_ll_with_plan(
            &seeds,
            &plan,
            true,
            Some("x86_64-unknown-linux-gnu"),
            SeedImage {
                permanent_image: true,
                layouts: None,
                desc_rows: rows,
                seed_image: Some(false),
                row_colours: None,
            },
        );
        ll.lines()
            .find(|line| line.starts_with("@perry_program_static_band = "))
            .unwrap_or_else(|| panic!("no band header: {ll}"))
            .to_string()
    };
    // The complete flag, then the built-in records' buckets (R-STATIC-BAND
    // S4.6) and the function family nodes (R-KEYED-BUILTINS).
    let builtins = perry_abi::builtin_records::BUILTIN_RECORD_COUNT;
    let complete = header(&[]);
    assert!(
        complete.contains(&format!("i32 1, i32 {builtins}, [2 x i32] [")),
        "{complete}"
    );
    let walked = header(&[crate::layout_ordinals::DescBandRow {
        symbol: "perry_layout_m_proto_image".to_owned(),
        keys: Vec::new(),
        walked: true,
        slot_count: 0,
        rep: 0,
        class_proto: 0,
    }]);
    assert!(
        walked.contains(&format!("i32 0, i32 {builtins}, [2 x i32] [")),
        "{walked}"
    );
    assert!(
        walked.contains(&format!(
            "i32 0, ptr null, i32 0, i32 {builtins}, [2 x i32]"
        )),
        "no row: {walked}"
    );
}

/// R-SEED-IMAGE P3: the seed image holds each key-sequence prefix once,
/// in the order linking the rows one by one creates them, one entry per
/// row naming its list's node, and the plain flag only for plain keys.
#[test]
fn the_seed_image_links_each_prefix_once_in_first_use_order() {
    let seed = |keys: &[u8], count: u32| crate::BirthShape {
        keys: keys.to_vec(),
        key_count: count,
        live: count,
        proto: crate::BirthProto::Literal,
        typed: None,
        rep: 0,
        constfn: Vec::new(),
        private: Vec::new(),
        brands: Vec::new(),
        attrs: Vec::new(),
    };
    let seeds = [
        (0x1000_0042, seed(b"u\0v\0", 2)),
        (0x1000_0043, seed(b"u\0v\0w\0", 3)),
        (0x1000_0044, seed(b"u\0x\0", 2)),
        (0x1000_0045, seed(b"_p\0", 1)),
        (0x1000_0046, seed(b"u\0", 1)),
    ];
    let plan = crate::ProgramLayoutOrdinals::assign(
        crate::layout_ordinals::native_inputs(),
        seeds
            .iter()
            .map(|(id, shape)| crate::layout_ordinals::identity_input(shape, *id)),
    )
    .expect("seed plan");
    let ll = static_shape_seed_ll_with_plan(
        &seeds,
        &plan,
        true,
        Some("x86_64-unknown-linux-gnu"),
        SeedImage {
            permanent_image: true,
            layouts: None,
            desc_rows: &[],
            seed_image: Some(false),
            row_colours: None,
        },
    );
    let line = |prefix: &str| {
        ll.lines()
            .find(|line| line.starts_with(prefix))
            .unwrap_or_else(|| panic!("{prefix}: {ll}"))
            .to_string()
    };
    let image = line("@perry_program_seed_image = ");
    assert!(
        image.contains("{ i32 5, i32 5, i32 0, i32 0, ptr"),
        "{image}"
    );
    let entries = line("@perry_seed_image_entries = ");
    let got: Vec<(i32, u32)> = entries
        .split("{ i32, i32, i64, [2 x i64], [2 x i64] } { i32 ")
        .skip(1)
        .map(|rest| {
            let mut f = rest.split(", ");
            let node = f.next().unwrap().parse().unwrap();
            let flags = f
                .next()
                .unwrap()
                .trim_start_matches("i32 ")
                .parse()
                .unwrap();
            (node, flags)
        })
        .collect();
    // SEEDLINK S3: every plain literal's record is imaged.
    let (p, r) = (perry_abi::SEED_KEYS_PLAIN, perry_abi::SEED_RECORD_IMAGED);
    assert_eq!(
        got,
        [(1, p | r), (2, p | r), (3, p | r), (4, 0), (0, p | r)],
        "{entries}"
    );
    // The row's facts key is the shared fold of its born node (ordinal
    // 1 is node 2), two keys, two live slots.
    let want = perry_abi::facts::facts_finish(perry_abi::facts::facts_fold_scalars(
        perry_abi::facts::ScalarFacts {
            list: perry_abi::facts::LIST_NODE_DOMAIN | 2,
            logical_key_count: 2,
            live_inline_slot_count: 2,
            ..Default::default()
        },
    ));
    assert!(
        entries.contains(&format!("i32 1, i32 3, i64 {}, ", want as i64)),
        "{entries}"
    );
    let nodes = line("@perry_seed_image_nodes = ");
    let rows: Vec<(i32, u32, i64)> = nodes
        .split("{ i32, i32, i64, ptr } { i32 ")
        .skip(1)
        .map(|rest| {
            let mut f = rest.split(", ");
            let parent = f.next().unwrap().parse().unwrap();
            let len = f
                .next()
                .unwrap()
                .trim_start_matches("i32 ")
                .parse()
                .unwrap();
            let hash = f
                .next()
                .unwrap()
                .trim_start_matches("i64 ")
                .parse()
                .unwrap();
            (parent, len, hash)
        })
        .collect();
    let parents: Vec<i32> = rows.iter().map(|r| r.0).collect();
    assert_eq!(parents, [-1, 0, 1, 0, -1], "{nodes}");
    // SEEDLINK S2: a node's length is its depth, its edge hash its key's
    // atom hash.
    let lens: Vec<u32> = rows.iter().map(|r| r.1).collect();
    assert_eq!(lens, [1, 2, 3, 2, 1], "{nodes}");
    assert_eq!(rows[0].2, crate::strings::fnv1a(b"u") as i64, "{nodes}");
    // A prefix node names the cell of the first list through it.
    assert!(
        nodes.contains("i64 8) }, { i32, i32, i64, ptr } { i32 0,"),
        "{nodes}"
    );
    assert!(!static_shape_seed_ll(&seeds).contains("perry_program_seed_image"));
}

#[test]
fn the_seed_unit_seeds_every_literal_and_registers_itself() {
    let shape = crate::BirthShape {
        keys: b"u\0v\0".to_vec(),
        key_count: 2,
        live: 3,
        proto: crate::BirthProto::Literal,
        typed: None,
        rep: 0,
        constfn: Vec::new(),
        private: Vec::new(),
        brands: Vec::new(),
        attrs: Vec::new(),
    };
    let ll = static_shape_seed_ll_impl(
        &[(0x1000_0042, shape)],
        true,
        Some("x86_64-unknown-linux-gnu"),
    );
    assert!(ll.contains("c\"\\75\\00\\76\\00\""), "{ll}");
    // The row: rep, request, names, atoms, list, no bodies, 4 packed
    // bytes, 2 keys, live 3.
    assert!(ll.contains("{ i64 0, ptr @perry_layout_request_268435522, ptr @perry_static_seed_keys_0, ptr @perry_static_seed_atoms_0, ptr getelementptr (i8, ptr @perry_seed_list_75007600, i64 8), ptr null, i32 4, i32 2, i32 3, i32 0, i32 0, i32 0 }"), "{ll}");
    // The keys as atoms and the list as an image cell of their strings.
    assert!(ll.contains("@perry_atom_75 = weak_odr"), "{ll}");
    assert!(
        ll.contains("@perry_image_literal_0_76 = weak_odr constant"),
        "{ll}"
    );
    assert!(ll.contains("@perry_seed_list_75007600 = global { i8, i8, i16, i32, i32, i32, ptr, i32, i32, { i64, i64 } } { i8 1, i8 13, i16 40960, i32 48, i32 2, i32 2, ptr null, i32 0, i32 0, { i64, i64 } { i64 add (i64 ptrtoint (ptr getelementptr (i8, ptr @perry_image_literal_0_75, i64 8) to i64), i64 9223090561878065152), i64 add (i64 ptrtoint (ptr getelementptr (i8, ptr @perry_image_literal_0_76, i64 8) to i64), i64 9223090561878065152) } }, section \"perry_realm\""), "{ll}");
    assert!(
        ll.contains("@perry_static_seeds = constant { i32, i32, i32, i32, i64, ptr, ptr, ptr, i32, i32, [1 x"),
        "{ll}"
    );
    // A literal born with F64 lanes is seeded with its birth rep.
    let f64_lanes = crate::BirthShape {
        keys: b"u\0v\0".to_vec(),
        key_count: 2,
        live: 2,
        proto: crate::BirthProto::Literal,
        typed: None,
        rep: 0b0101,
        constfn: Vec::new(),
        private: Vec::new(),
        brands: Vec::new(),
        attrs: Vec::new(),
    };
    let ll = static_shape_seed_ll(&[(0x1000_0043, f64_lanes)]);
    assert!(
        ll.contains("{ i64 5, ptr @perry_layout_request_268435523, ptr @perry_static_seed_keys_0,"),
        "{ll}"
    );
    let bytes = generate_static_shape_seed_object(
        &[(
            0x1000_0042,
            crate::BirthShape {
                keys: b"u\0".to_vec(),
                key_count: 1,
                live: 1,
                proto: crate::BirthProto::Literal,
                typed: None,
                rep: 0,
                constfn: Vec::new(),
                private: Vec::new(),
                brands: Vec::new(),
                attrs: Vec::new(),
            },
        )],
        None,
    )
    .expect("the seed unit compiles");
    assert!(bytes.len() > 64);
}

#[test]
fn constfn_seed_ir_names_body_info_and_registers_for_every_agent() {
    let shape = crate::BirthShape {
        keys: b"method\0".to_vec(),
        key_count: 1,
        live: 1,
        proto: crate::BirthProto::Literal,
        typed: None,
        rep: 0b11,
        constfn: vec![crate::ConstFnBirth {
            slot: 0,
            symbol: "perry_closure_m__method$info".to_string(),
        }],
        private: Vec::new(),
        brands: Vec::new(),
        attrs: Vec::new(),
    };
    let seeds = [(0x1000_0044, shape)];
    let plan = crate::ProgramLayoutOrdinals::assign(
        crate::layout_ordinals::native_inputs(),
        seeds
            .iter()
            .map(|(id, shape)| crate::layout_ordinals::identity_input(shape, *id)),
    )
    .unwrap();
    let ll = static_shape_seed_ll_with_plan(
        &seeds,
        &plan,
        true,
        None,
        SeedImage {
            permanent_image: true,
            layouts: None,
            desc_rows: &[],
            seed_image: Some(true),
            row_colours: None,
        },
    );
    assert!(
        ll.contains("@perry_static_seed_constfn_0 = private global"),
        "{ll}"
    );
    assert!(
        ll.contains(
            "[1 x { i32, ptr }] [{ i32, ptr } { i32 0, ptr @perry_closure_m__method$info }]"
        ),
        "{ll}"
    );
    assert!(ll.contains("@perry_closure_m__method$info = external constant { ptr, i16, i16, i32, i32, i32, ptr, i64, ptr, i32, i16, i16, i64, i16 }"), "{ll}");
    assert!(ll.contains("{ i64 3, ptr @perry_layout_request_268435524, ptr @perry_static_seed_keys_0, ptr @perry_static_seed_atoms_0, ptr getelementptr (i8, ptr @perry_seed_list_6d6574686f6400, i64 8), ptr @perry_static_seed_constfn_0, i32 7, i32 1, i32 1, i32 1, i32 0, i32 0 }"), "{ll}");
    let rows = ll
        .lines()
        .find(|line| line.starts_with("@perry_static_band_rows = "))
        .unwrap();
    assert!(
        rows.contains("getelementptr (i8, ptr @perry_static_seed_constfn_0, i64 18)"),
        "{rows}"
    );
    let object = compile_ll_to_object(&ll, None).expect("body-aware seed LLVM compiles");
    assert!(object.len() > 64);
}

#[test]
#[should_panic(expected = "ConstFn seed rep/body mismatch")]
fn constfn_seed_rejects_mismatched_rep_before_llvm_emission() {
    let shape = crate::BirthShape {
        keys: b"method\0".to_vec(),
        key_count: 1,
        live: 1,
        proto: crate::BirthProto::Literal,
        typed: None,
        rep: 0,
        constfn: vec![crate::ConstFnBirth {
            slot: 0,
            symbol: "perry_closure_m__method$info".to_string(),
        }],
        private: Vec::new(),
        brands: Vec::new(),
        attrs: Vec::new(),
    };
    let _ = static_shape_seed_ll(&[(0x1000_0044, shape)]);
}

#[test]
fn empty_stubs_produce_object() {
    let bytes = generate_stub_object(&[], &[], &[], None).unwrap();
    // Object files are not empty and start with a recognizable magic.
    assert!(
        bytes.len() > 16,
        "stub object too small: {} bytes",
        bytes.len()
    );
}

#[test]
fn data_func_and_identity_stubs() {
    let data = vec!["__missing_data".to_string()];
    let funcs = vec!["js_missing_helper".to_string()];
    let id = vec!["js_await_any_promise".to_string()];
    let bytes = generate_stub_object(&data, &funcs, &id, None).unwrap();
    assert!(bytes.len() > 64);
}

#[test]
fn closure_wrapper_stubs() {
    // The uuid `__perry_wrap_perry_fn_<src>__default` link error (#903) needs these stubs:
    // the wrapper signature must match the closure-call
    // ABI (i64 closure + up to 5 doubles), and the body returns
    // NaN-boxed undefined.
    let wrappers =
        vec!["__perry_wrap_perry_fn_node_modules_uuid_dist_sha1_js__default".to_string()];
    let bytes = generate_stub_object_full(&[], &[], &[], &wrappers, None).unwrap();
    assert!(bytes.len() > 64);
}

/// Mach-O and COFF keep `global_ctors` (`__mod_init_func` / `.CRT$XCU`).
#[test]
fn non_elf_startup_registration_keeps_global_ctors() {
    for triple in ["aarch64-apple-darwin", "x86_64-pc-windows-msvc"] {
        let ll = startup_registration_ll("perry_register_x", Some(triple));
        assert!(ll.contains("@llvm.global_ctors"), "{triple}: {ll}");
        assert!(!ll.contains(".init_array"), "{triple}: {ll}");
    }
    let ll = startup_registration_ll("perry_register_x", Some("aarch64-unknown-linux-gnu"));
    assert!(ll.contains("section \".init_array\""), "{ll}");
    assert!(!ll.contains("@llvm.global_ctors"), "{ll}");
}

/// R-STATIC-BAND S4.4 (R-RECORD-IMAGE): a plain literal past its node's
/// band capacity and an index-key literal are imaged records the band
/// holds no word of (UNBANDED; INDEX_KEYS for the index list); a list
/// with an internal or a digit-led non-index name keeps the computed
/// path.
/// R-CLASS-ROW: a class content's row is a record on its class's
/// identity (class id in the seed row, the class word's address in the
/// static proto pages as the record's `proto_cell`) only where the plan
/// gives the class its rows; otherwise it is list-only: no request, no
/// record, class id 0.
#[test]
fn a_class_content_is_a_record_row_only_where_the_plan_says() {
    let content = |keys: &[u8], key_count| crate::BirthShape {
        keys: keys.to_vec(),
        key_count,
        live: 2,
        proto: crate::BirthProto::Class(7),
        typed: None,
        rep: 0,
        constfn: Vec::new(),
        private: Vec::new(),
        brands: Vec::new(),
        attrs: Vec::new(),
    };
    let emit = |seeds: &[(u32, crate::BirthShape)], class_rows: Vec<u32>| {
        let mut plan = crate::ProgramLayoutOrdinals::assign(
            crate::layout_ordinals::native_inputs(),
            seeds
                .iter()
                .map(|(id, shape)| crate::layout_ordinals::identity_input(shape, *id)),
        )
        .expect("standalone seed plan");
        plan.class_rows = class_rows;
        static_shape_seed_ll_with_plan(
            seeds,
            &plan,
            true,
            Some("x86_64-unknown-linux-gnu"),
            SeedImage {
                permanent_image: true,
                layouts: None,
                desc_rows: &[],
                seed_image: Some(false),
                row_colours: None,
            },
        )
    };
    let keyed = (0x1000_0042, content(b"u\0v\0", 2));
    let with = emit(&[keyed.clone(), (0x1000_0043, content(b"", 0))], vec![7]);
    assert!(
        with.contains("ptr @perry_layout_request_268435522, ptr @perry_static_seed_keys_0"),
        "{with}"
    );
    assert!(
        with.contains("i32 4, i32 2, i32 2, i32 0, i32 7, i32 0 }"),
        "keyed: {with}"
    );
    assert!(
        with.contains("i32 0, i32 0, i32 2, i32 0, i32 7, i32 0 }"),
        "keyless: {with}"
    );
    let rows = with
        .lines()
        .find(|line| line.starts_with("@perry_static_band_rows = "))
        .unwrap_or_else(|| panic!("the class rows are image rows: {with}"));
    assert_eq!(
        rows.matches("@perry_program_proto_pages_data").count(),
        2,
        "{rows}"
    );
    assert!(
        with.contains("@perry_program_proto_pages_data = internal global"),
        "{with}"
    );
    let without = emit(&[keyed], Vec::new());
    assert!(
        without.contains("ptr null, ptr @perry_static_seed_keys_0"),
        "list-only: {without}"
    );
    assert!(
        without.contains("i32 4, i32 2, i32 2, i32 0, i32 0, i32 0 }"),
        "{without}"
    );
    assert!(
        !without.contains("perry_program_proto_pages_data"),
        "{without}"
    );
}

#[test]
fn rows_past_the_band_and_index_key_rows_are_imaged_unbanded() {
    let seed = |keys: &[u8], count: u32, live: u32| crate::BirthShape {
        keys: keys.to_vec(),
        key_count: count,
        live,
        proto: crate::BirthProto::Literal,
        typed: None,
        rep: 0,
        constfn: Vec::new(),
        private: Vec::new(),
        brands: Vec::new(),
        attrs: Vec::new(),
    };
    let mut method = seed(b"u\0v\0", 2, 2);
    method.rep = 3;
    method.constfn.push(crate::ConstFnBirth {
        slot: 0,
        symbol: "m$info".into(),
    });
    let seeds = [
        (0x1000_0041, method),
        (0x1000_0042, seed(b"u\0v\0", 2, 2)),
        (0x1000_0043, seed(b"u\0v\0", 2, 3)),
        (0x1000_0044, seed(b"u\0v\0", 2, 4)),
        (0x1000_0045, seed(b"u\0v\0", 2, 5)),
        (0x1000_0046, seed(b"57441\0x\0", 2, 2)),
        (0x1000_0047, seed(b"1\0_q\0", 2, 2)),
        (0x1000_0048, seed(b"01\0x\0", 2, 2)),
    ];
    let plan = crate::ProgramLayoutOrdinals::assign(
        crate::layout_ordinals::native_inputs(),
        seeds
            .iter()
            .map(|(id, shape)| crate::layout_ordinals::identity_input(shape, *id)),
    )
    .expect("seed plan");
    let ll = static_shape_seed_ll_with_plan(
        &seeds,
        &plan,
        true,
        Some("x86_64-unknown-linux-gnu"),
        SeedImage {
            permanent_image: true,
            layouts: None,
            desc_rows: &[],
            seed_image: Some(false),
            row_colours: None,
        },
    );
    let entries = ll
        .lines()
        .find(|line| line.starts_with("@perry_seed_image_entries = "))
        .unwrap_or_else(|| panic!("{ll}"));
    let flags: Vec<u32> = entries
        .split("{ i32, i32, i64, [2 x i64], [2 x i64] } { i32 ")
        .skip(1)
        .map(|rest| {
            rest.split(", ")
                .nth(1)
                .unwrap()
                .trim_start_matches("i32 ")
                .parse()
                .unwrap()
        })
        .collect();
    use perry_abi::{
        SEED_KEYS_PLAIN as P, SEED_RECORD_IMAGED as R, SEED_RECORD_INDEX_KEYS as I,
        SEED_RECORD_UNBANDED as U,
    };
    assert_eq!(
        flags,
        [P | R | U, P | R, P | R, P | R, P | R | U, R | U | I, 0, 0],
        "{entries}"
    );
}

/// R-STATIC-BAND S4.5 (R-ROW-COLOUR-FINAL): a row's colour masks hold
/// the bit of a coloured key only when the driver's census keeps the
/// key's colour in the linked image (a runtime-named spelling without a
/// colour record loses it there); without the driver's decision the row
/// carries the program's colouring (birth then keeps what the agent
/// holds).
#[test]
fn row_colour_masks_hold_only_the_colours_the_link_keeps() {
    let shape = crate::BirthShape {
        keys: b"kind\0parent\0".to_vec(),
        key_count: 2,
        live: 2,
        proto: crate::BirthProto::Literal,
        typed: None,
        rep: 0,
        constfn: Vec::new(),
        private: Vec::new(),
        brands: Vec::new(),
        attrs: Vec::new(),
    };
    let seeds = [(0x1000_0042, shape)];
    let plan = crate::ProgramLayoutOrdinals::assign(
        crate::layout_ordinals::native_inputs(),
        seeds
            .iter()
            .map(|(id, shape)| crate::layout_ordinals::identity_input(shape, *id)),
    )
    .expect("seed plan");
    let mut layouts = crate::ProgramLayouts::default();
    layouts.colored.insert("kind".into(), (3, 0));
    layouts.colored.insert("parent".into(), (5, 1));
    layouts.mask_words = 1;
    let masks = |row_colours: RowColours| {
        let ll = static_shape_seed_ll_with_plan(
            &seeds,
            &plan,
            true,
            Some("x86_64-unknown-linux-gnu"),
            SeedImage {
                permanent_image: true,
                layouts: Some(&layouts),
                desc_rows: &[],
                seed_image: Some(false),
                row_colours,
            },
        );
        let entries = ll
            .lines()
            .find(|line| line.starts_with("@perry_seed_image_entries = "))
            .unwrap_or_else(|| panic!("{ll}"))
            .to_string();
        let mask: Vec<u64> = entries
            .split("[2 x i64] [i64 ")
            .skip(1)
            .map(|rest| rest.split(',').next().unwrap().parse().unwrap())
            .collect();
        (mask, entries)
    };
    let (computed, entries) = masks(None);
    assert_eq!(computed, [1 << 3 | 1 << 5, 1 << 3 | 1 << 5], "{entries}");
    let kept: std::collections::BTreeSet<Vec<u8>> = [b"kind".to_vec()].into();
    let (finished, entries) = masks(Some(&kept));
    assert_eq!(
        finished,
        [1 << 3, 1 << 3],
        "parent's colour is not linked: {entries}"
    );
    crate::layout_desc::set_colours(&crate::ProgramLayouts::default());
}

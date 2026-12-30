//! Each store: the same answers keep an entry, one other answer drops it.
use super::*;
use crate::layout_ordinals as plan;
use std::collections::BTreeSet;

fn opts() -> crate::CompileOptions {
    crate::CompileOptions::default()
}

fn told(f: impl FnOnce()) -> Vec<(Query, u64)> {
    let log = ReadLog::default();
    let scope = enter(Some(log.clone()));
    f();
    drop(scope);
    log.reads()
}

/// The entry of a module without sites.
fn changed_read<'a>(reads: &'a [(Query, u64)], opts: &crate::CompileOptions) -> Option<&'a Query> {
    super::changed_read(reads, opts, &Places::default())
}

fn plan_with(rows: &[u32]) -> Arc<crate::ProgramLayoutOrdinals> {
    let shape = |live| crate::BirthShape {
        keys: b"k".to_vec(),
        key_count: 1,
        live,
        proto: crate::BirthProto::Literal,
        typed: None,
        rep: 0,
        constfn: Vec::new(),
        attrs: Default::default(),
        brands: Default::default(),
        private: Default::default(),
    };
    let inputs = rows.iter().map(|&id| plan::identity_input(&shape(id), id));
    Arc::new(crate::ProgramLayoutOrdinals::assign(plan::native_inputs(), inputs).unwrap())
}

#[test]
fn the_layout_plan_is_read_by_answer() {
    let mut o = opts();
    o.program_layout_ordinals = plan_with(&[2_000_000_010, 2_000_000_020]);
    let reads = told(|| {
        plan::begin_module("m", o.program_layout_ordinals.clone(), false);
        plan::static_word(2_000_000_010);
        plan::class_decl_imaged(7);
        assert!(plan::image_plan_active());
    });
    assert_eq!(reads.len(), 3, "{reads:?}");
    assert_eq!(changed_read(&reads, &o), None);

    // Another plan value with the same answers.
    let mut same = (*o.program_layout_ordinals).clone();
    same.class_decls = vec![9];
    o.program_layout_ordinals = Arc::new(same.clone());
    assert_eq!(changed_read(&reads, &o), None);

    same.class_decls = vec![7, 9];
    o.program_layout_ordinals = Arc::new(same.clone());
    assert_eq!(changed_read(&reads, &o), Some(&Query::ClassDeclImaged(7)));

    same.class_decls.clear();
    let at = same
        .entries
        .iter()
        .position(|e| e.requested_shape_id == 2_000_000_010)
        .unwrap();
    same.entries[at].ordinal += 1;
    o.program_layout_ordinals = Arc::new(same);
    assert_eq!(
        changed_read(&reads, &o),
        Some(&Query::IdentityWord(2_000_000_010))
    );
}

#[test]
fn the_prototype_census_is_read_by_answer() {
    use crate::proto_constants::{is_prototype_name, shadow_tests, with_test_census};
    let o = opts();
    let census = perry_hir::ProtoCensus::default;
    let reads = with_test_census(census(), || {
        told(|| {
            is_prototype_name("m");
            shadow_tests();
        })
    });
    assert_eq!(reads.len(), 2);
    assert_eq!(
        with_test_census(census(), || changed_read(&reads, &o).cloned()),
        None
    );
    let mut other = census();
    other.dynamic_write = true;
    let expected =
        with_test_census(other.clone(), shadow_tests) != with_test_census(census(), shadow_tests);
    assert!(expected, "the fixture changes the answer");
    assert_eq!(
        with_test_census(other, || changed_read(&reads, &o).cloned()),
        Some(Query::ShadowTests)
    );
}

#[test]
fn the_shadow_writes_are_read_by_answer() {
    use crate::proto_constants::{
        ClassShadowWrites, ProgramShadowWrites, chain_blocker, set_program_shadow_writes,
    };
    // Class ids no other test uses: the store is one per process.
    let facts = |named: &[&str], other: &[&str]| {
        let class = |names: &[&str]| ClassShadowWrites {
            proto_names: names.iter().map(|n| n.to_string()).collect::<BTreeSet<_>>(),
            ..Default::default()
        };
        ProgramShadowWrites {
            classes: [(9_000_001, class(named)), (9_000_002, class(other))].into(),
            ..Default::default()
        }
    };
    let o = opts();
    set_program_shadow_writes(Some(facts(&[], &[])));
    let reads = told(|| assert_eq!(chain_blocker(None, &[9_000_001], "m"), None));
    let same = changed_read(&reads, &o).cloned();
    set_program_shadow_writes(Some(facts(&["n"], &["m"])));
    let unrelated = changed_read(&reads, &o).cloned();
    set_program_shadow_writes(Some(facts(&["m"], &[])));
    let changed = changed_read(&reads, &o).cloned();
    set_program_shadow_writes(None);
    assert_eq!(reads.len(), 1);
    assert_eq!((same, unrelated), (None, None));
    assert_eq!(changed, Some(reads[0].0.clone()));
}

fn family(class_id: u32, parent: u32, slots: u32) -> crate::layout_families::FamilyLayout {
    crate::layout_families::FamilyLayout {
        class_id,
        parent_class_id: parent,
        keys: Vec::new(),
        slot_count: slots,
        own_count: 0,
        init_count: 0,
        discriminant: 0,
        variants: Vec::new(),
        born_with_keys: false,
    }
}

#[test]
fn the_class_layouts_are_read_by_answer() {
    let with = |rows: &[(u32, u32, u32)], colour: u32| {
        let mut layouts = crate::ProgramLayouts::default();
        for &(id, parent, slots) in rows {
            layouts.families.insert(id, family(id, parent, slots));
        }
        layouts.colored.insert("k".into(), (colour, 0));
        layouts.colored.insert("other".into(), (colour + 7, 0));
        let mut o = opts();
        o.program_layouts = Arc::new(layouts);
        o
    };
    let base = with(&[(1, 0, 2), (2, 1, 3), (3, 0, 4)], 1);
    let reads = told(|| {
        assert_eq!(base.program_layouts.families.get(&1).unwrap().slot_count, 2);
        assert!(!base.program_layouts.families.contains_key(&8));
        assert_eq!(base.program_layouts.descending_from(1).len(), 2);
        assert_eq!(base.program_layouts.colored("k"), Some((1, 0)));
    });
    assert_eq!(reads.len(), 4, "{reads:?}");
    assert_eq!(changed_read(&reads, &base), None);
    // Rows the module did not ask for.
    let other = with(&[(1, 0, 2), (2, 1, 3), (3, 0, 9), (4, 0, 1)], 1);
    assert_eq!(changed_read(&reads, &other), None);
    for (changed, query) in [
        (
            with(&[(1, 0, 5), (2, 1, 3)], 1),
            Query::Row(0, RowKey::Id(1)),
        ),
        (
            with(&[(1, 0, 2), (2, 1, 3), (8, 0, 1)], 1),
            Query::Holds(0, RowKey::Id(8)),
        ),
        (
            with(&[(1, 0, 2), (2, 1, 3), (4, 2, 1)], 1),
            Query::Descending(1),
        ),
        (
            with(&[(1, 0, 2), (2, 1, 3)], 2),
            Query::Row(4, RowKey::Name("k".into())),
        ),
    ] {
        assert_eq!(changed_read(&reads, &changed), Some(&query));
    }
}

#[test]
fn a_scan_of_a_table_is_an_answer_too() {
    let mut o = opts();
    let mut layouts = crate::ProgramLayouts::default();
    layouts.families.insert(1, family(1, 0, 2));
    o.program_layouts = Arc::new(layouts.clone());
    let reads = told(|| assert_eq!(o.program_layouts.families.values().count(), 1));
    assert_eq!(changed_read(&reads, &o), None);
    layouts.families.insert(2, family(2, 0, 2));
    o.program_layouts = Arc::new(layouts);
    assert_eq!(changed_read(&reads, &o), Some(&Query::AllRows(0)));
}

#[test]
fn a_locals_literal_family_is_read_by_answer() {
    let with = |rows: &[(u32, &[&str])], literal: &[u32]| {
        let mut layouts = crate::ProgramLayouts::default();
        for &(id, keys) in rows {
            let mut row = family(id, 0, keys.len() as u32);
            row.own_count = keys.len() as u32;
            row.keys = (0..)
                .zip(keys)
                .map(|(slot, key)| {
                    let key = crate::layout_families::FamilyKey::Name(key.to_string());
                    (key, slot)
                })
                .collect();
            layouts.families.insert(id, row);
        }
        layouts.literal_families = literal.iter().copied().collect();
        let mut o = opts();
        o.program_layouts = Arc::new(layouts);
        o
    };
    let names = |keys: &[&str]| keys.iter().map(|k| k.to_string()).collect::<BTreeSet<_>>();
    let none = BTreeSet::new();
    let base = with(&[(1, &["a", "b"]), (2, &["c"])], &[1]);
    let ask = |keys: &[&str], classes: &BTreeSet<u32>| {
        base.program_layouts
            .literal_family_of(&names(keys), classes)
    };
    let reads = told(|| {
        assert_eq!(ask(&["a", "b", "late"], &none), Some(1));
        // The one family is a class's, not a literal's.
        assert_eq!(ask(&["c"], &none), None);
        assert_eq!(ask(&["c"], &BTreeSet::from([1])), Some(1));
        assert_eq!(ask(&["z"], &none), None);
    });
    assert_eq!(reads.len(), 4, "{reads:?}");
    assert_eq!(changed_read(&reads, &base), None);
    // Other families, and another layout of the family that answers.
    let other = with(&[(1, &["b", "a"]), (2, &["c"]), (3, &["d", "a"])], &[1, 3]);
    assert_eq!(changed_read(&reads, &other), None);
    let question = |keys: &[&str]| Query::LiteralFamily {
        keys: names(keys),
        classes: none.clone(),
    };
    for (changed, query) in [
        // A second family explains the keys as well.
        (
            with(&[(1, &["a", "b"]), (2, &["c"]), (3, &["a", "b"])], &[1]),
            question(&["a", "b", "late"]),
        ),
        // The class's family is now a literal's.
        (
            with(&[(1, &["a", "b"]), (2, &["c"])], &[1, 2]),
            question(&["c"]),
        ),
        // A key that no family had.
        (
            with(&[(1, &["a", "b"]), (2, &["c"]), (3, &["z"])], &[1, 3]),
            question(&["z"]),
        ),
    ] {
        assert_eq!(changed_read(&reads, &changed), Some(&query));
    }
}

#[test]
fn the_program_flags_are_read_where_a_site_asks() {
    let (clock, stdio) = (Query::Value(7), Query::Value(8));
    // What the module asked about the two flags (a module compiled alone
    // makes its own layout plan, which the options do not hold).
    let reads_of = |source: &str, o: &crate::CompileOptions| {
        let ast = perry_parser::parse_typescript(source, "m.ts").unwrap();
        let hir = perry_hir::lower_module(&ast, "m", "m.ts").unwrap();
        let mut reads = told(|| {
            crate::compile_module(&hir, o.clone()).unwrap();
        });
        assert!(!reads.is_empty());
        reads.retain(|(q, _)| *q == clock || *q == stdio);
        reads
    };
    let with = |clock: bool, unlinked: bool| crate::CompileOptions {
        emit_ir_only: true,
        performance_now_is_clock: clock.into(),
        process_stdio_unlinked: unlinked.into(),
        ..Default::default()
    };
    let base = with(true, true);
    let plain = reads_of("export const f = (a: any) => a.g(1);", &base);
    assert_eq!(plain, []);
    let now = reads_of("export const f = () => performance.now();", &base);
    assert_eq!(changed_read(&now, &with(true, false)), None);
    assert_eq!(changed_read(&now, &with(false, true)), Some(&clock));
    let write = reads_of("export const f = () => process.stdout.write('a');", &base);
    assert_eq!(changed_read(&write, &with(false, true)), None);
    assert_eq!(changed_read(&write, &with(true, false)), Some(&stdio));
}

/// Options whose program facts are the base fixture's after `change`.
fn with_facts(change: impl FnOnce(&mut crate::ElisionFacts)) -> crate::CompileOptions {
    let recv = |class_ids: &[u32]| crate::FactsRecv {
        class_ids: class_ids.to_vec(),
        ..Default::default()
    };
    let mut facts = crate::ElisionFacts {
        locals: [(1, recv(&[7])), (2, recv(&[8]))].into(),
        int32_inputs: [1].into(),
        call_kinds: [((10, 0), 3)].into(),
        zero_absorbs: [((10, 1, 2), 3)].into(),
        quiet_reads: [(10, "k".to_string())].into(),
        method_sites: [((perry_hir::folded_call::Site::Recv(10), "m".to_string()), 1)].into(),
        accessors: [(
            (10, "a".to_string(), crate::AccessorKind::Get),
            (7, "get_a".to_string(), false),
        )]
        .into(),
        typed_metadata_unwritten: true.into(),
        classes: [(7, class_with(&[("x", 0, true), ("y", 1, false)]))].into(),
        ..Default::default()
    };
    change(&mut facts);
    let mut o = opts();
    o.program_facts.elision = Arc::new(facts);
    o
}

fn class_with(fields: &[(&str, u32, bool)]) -> crate::FactsClass {
    crate::FactsClass {
        fields: fields
            .iter()
            .map(|&(key, slot, rest)| crate::FactsField {
                key: key.into(),
                slot,
                readonly: false,
                kind_mask: 0,
                ta_stable: false,
                ta_kind: None,
                declared: false,
                reserved: false,
                adds_past_hole: false,
                cedes_slot: false,
                fns: Vec::new(),
                classes: Vec::new(),
                nullable: false,
                rep: crate::FactsRep::Boxed,
                rest,
            })
            .collect(),
        ..Default::default()
    }
}

/// Every kind of question to the program facts: a fact nobody asked for keeps
/// the entry, another answer to that one question drops it.
#[test]
fn the_program_facts_are_read_by_answer() {
    type Change = fn(&mut crate::ElisionFacts);
    type Ask = fn(&crate::ElisionFacts);
    // (the question, a change beside it, a change of its answer)
    let cases: &[(Ask, Change, Change)] = &[
        (
            |f| assert!(f.locals.get(&1).is_some()),
            |f| {
                f.locals.rows_mut().remove(&2);
            },
            |f| f.locals.get_mut(&1).unwrap().nullable = true,
        ),
        (
            |f| assert!(!f.locals.contains_key(&3)),
            |f| f.locals.get_mut(&1).unwrap().nullable = true,
            |f| {
                f.locals.insert(3, Default::default());
            },
        ),
        (
            |f| assert_eq!(f.locals.iter().count(), 2),
            |f| f.typed_metadata_unwritten = false.into(),
            |f| f.locals.get_mut(&2).unwrap().checked = true,
        ),
        (
            |f| assert!(!f.locals.is_empty()),
            |f| {
                f.locals.rows_mut().remove(&2);
            },
            |f| f.locals.clear(),
        ),
        (
            |f| assert!(f.int32_inputs.contains(&1)),
            |f| {
                f.int32_inputs.insert(2);
            },
            |f| f.int32_inputs.clear(),
        ),
        (
            |f| assert!(f.typed_metadata_unwritten.get()),
            |f| f.fnproto_bind_unwritten = true.into(),
            |f| f.typed_metadata_unwritten = false.into(),
        ),
        (
            |f| assert_eq!(f.call_kinds.get(&(10, 0)), Some(&3)),
            |f| {
                f.call_kinds.insert((10, 1), 1);
            },
            |f| {
                f.call_kinds.insert((10, 0), 1);
            },
        ),
        (
            |f| assert_eq!(f.zero_absorbs.get(&(10, 1, 2)), Some(&3)),
            |f| {
                f.zero_absorbs.insert((10, 1, 1), 1);
            },
            |f| {
                f.zero_absorbs.insert((10, 1, 2), 1);
            },
        ),
        (
            |f| assert!(f.quiet_reads.contains(&(10, "k".to_string()))),
            |f| {
                f.quiet_reads.insert((10, "l".into()));
            },
            |f| f.quiet_reads.clear(),
        ),
        (
            |f| {
                let site = perry_hir::folded_call::Site::Recv(10);
                assert_eq!(f.method_sites.get(&(site, "m".to_string())), Some(&1));
            },
            |f| {
                let site = perry_hir::folded_call::Site::Local(10);
                f.method_sites.insert((site, "m".into()), 2);
            },
            |f| *f.method_sites.rows_mut().values_mut().next().unwrap() = 2,
        ),
        (
            |f| {
                let get = (10, "a".to_string(), crate::AccessorKind::Get);
                assert!(f.accessors.get(&get).is_some());
            },
            |f| {
                let set = (10, "a".to_string(), crate::AccessorKind::Set);
                f.accessors.insert(set, (7, "set_a".into(), false));
            },
            |f| f.accessors.rows_mut().values_mut().next().unwrap().2 = true,
        ),
        (
            |f| assert_eq!(f.rest_lanes("x"), [(7, 0)]),
            |f| {
                drop(
                    f.classes
                        .insert(8, class_with(&[("x", 3, false), ("y", 4, true)])),
                )
            },
            |f| {
                f.classes.insert(8, class_with(&[("x", 3, true)]));
            },
        ),
    ];
    let base = with_facts(|_| {});
    for (at, (ask, beside, changed)) in cases.iter().enumerate() {
        let reads = told(|| ask(&base.program_facts.elision));
        assert_eq!(reads.len(), 1, "case {at}: {reads:?}");
        assert_eq!(changed_read(&reads, &base), None, "case {at}");
        assert_eq!(changed_read(&reads, &with_facts(beside)), None, "case {at}");
        assert_eq!(
            changed_read(&reads, &with_facts(changed)),
            Some(&reads[0].0),
            "case {at}"
        );
    }
}

/// What a module derives itself is no answer of the store.
#[test]
fn a_modules_own_keys_are_not_questions() {
    let base = with_facts(|_| {});
    let mut own = (*base.program_facts.elision).clone();
    own.int32_inputs.add_own([5]);
    let reads = told(|| {
        assert!(own.int32_inputs.contains(&5));
        assert!(!own.int32_inputs.is_empty());
        assert_eq!(own.int32_inputs.iter().count(), 2);
    });
    assert_eq!(reads.len(), 1, "{reads:?}");
    assert_eq!(changed_read(&reads, &base), None);
}

#[test]
fn a_bodys_classification_is_read_by_answer() {
    let with = |bodies: Option<&[(u32, bool)]>| {
        let mut o = opts();
        o.program_facts.verification_module = Some("m.ts".into());
        o.program_facts.verification_bodies = bodies.map(|bodies| {
            let rows = bodies.iter().map(|&(id, live)| ((id, String::new()), live));
            Arc::new(rows.collect())
        });
        o
    };
    // The question as `verify_facts` asks it, in a build that removes bodies.
    let reads = [(Query::InactiveBody(4, String::new()), answer_hash(&true))];
    assert_eq!(changed_read(&reads, &with(Some(&[(4, false)]))), None);
    assert_eq!(
        changed_read(&reads, &with(Some(&[(4, false), (5, false)]))),
        None
    );
    for other in [with(Some(&[(4, true)])), with(Some(&[])), with(None)] {
        assert_eq!(changed_read(&reads, &other), Some(&reads[0].0));
    }
}

fn alias_of(name: &str) -> perry_hir::types::Type {
    perry_hir::types::Type::Named(name.to_string())
}

fn with_aliases(aliases: &[(&str, perry_hir::types::Type)]) -> crate::CompileOptions {
    let aliases = aliases.iter().map(|(n, t)| (n.to_string(), t.clone()));
    crate::CompileOptions {
        type_aliases: Arc::new(aliases.collect()),
        ..opts()
    }
}

type Aliases = Vec<(&'static str, perry_hir::types::Type)>;

#[test]
fn a_type_alias_is_read_by_name() {
    use perry_hir::types::Type;
    let row = |name: &str| Query::Row(9, RowKey::Name(name.to_string()));
    let base = [
        ("A", alias_of("B")),
        ("B", alias_of("C")),
        ("C", Type::Number),
    ];
    let o = with_aliases(&base);
    let reads = told(|| {
        // The chain step by step, and a name that is no alias.
        let mut name = "A".to_string();
        while let Some(Type::Named(next)) = o.type_aliases.get(&name) {
            name = next.clone();
        }
        assert_eq!(o.type_aliases.get("Node"), None);
    });
    assert_eq!(
        reads.iter().map(|(q, _)| q.clone()).collect::<Vec<_>>(),
        ["A", "B", "C", "Node"].map(row)
    );
    assert_eq!(changed_read(&reads, &o), None);

    let changed = |edit: &dyn Fn(&mut Aliases)| {
        let mut aliases = base.to_vec();
        edit(&mut aliases);
        changed_read(&reads, &with_aliases(&aliases)).cloned()
    };
    // An alias nobody asked for.
    assert_eq!(changed(&|a| a.push(("Other", Type::String))), None);
    // Each step of the chain.
    assert_eq!(changed(&|a| a[0].1 = alias_of("C")), Some(row("A")));
    assert_eq!(changed(&|a| a[1].1 = Type::String), Some(row("B")));
    assert_eq!(changed(&|a| a[2].1 = Type::String), Some(row("C")));
    // One that is gone, and one that was not there.
    assert_eq!(changed(&|a| drop(a.remove(2))), Some(row("C")));
    assert_eq!(
        changed(&|a| a.push(("Node", Type::Number))),
        Some(row("Node"))
    );
}

#[test]
fn an_imported_enum_member_is_read_by_name() {
    use perry_hir::EnumValue::{self, Computed, Number};
    let text = |s: &str| EnumValue::String(s.to_string());
    let name = |e: &str, m: &str| (e.to_string(), m.to_string());
    let row = |e: &str, m: &str| Query::Row(10, RowKey::Names(name(e, m)));
    let with = |members: &[(&str, EnumValue)]| {
        let mut o = opts();
        let members: Vec<_> = members
            .iter()
            .map(|(m, v)| (m.to_string(), v.clone()))
            .collect();
        o.imported_enums.add("Kind", &members);
        o
    };
    let own = perry_hir::Enum {
        id: 1,
        name: "Own".to_string(),
        members: vec![perry_hir::EnumMember {
            name: "A".to_string(),
            value: Number(7.0),
        }],
        is_exported: false,
    };
    let base = with(&[("A", Number(0.0)), ("B", text("b"))]);
    let reads = told(|| {
        let table = crate::EnumTable::new(&[own], base.imported_enums.clone());
        assert!(matches!(table.get(&name("Own", "A")), Some(Number(n)) if *n == 7.0));
        assert!(table.get(&name("Kind", "A")).is_some());
        assert!(table.get(&name("Kind", "C")).is_none());
    });
    // The module's own enum is no question.
    assert_eq!(
        reads.iter().map(|(q, _)| q.clone()).collect::<Vec<_>>(),
        [row("Kind", "A"), row("Kind", "C")]
    );
    assert_eq!(changed_read(&reads, &base), None);
    let changed = |members: &[(&str, EnumValue)]| changed_read(&reads, &with(members)).cloned();
    // Another member is added, moved, changed or gone.
    assert_eq!(changed(&[("D", Number(9.0)), ("A", Number(0.0))]), None);
    for other in [Number(1.0), Number(-0.0), text(""), Computed] {
        assert_eq!(changed(&[("A", other)]), Some(row("Kind", "A")));
    }
    assert_eq!(changed(&[]), Some(row("Kind", "A")));
    assert_eq!(
        changed(&[("A", Number(0.0)), ("C", Number(2.0))]),
        Some(row("Kind", "C"))
    );
    // The first enum of a name keeps its members.
    let mut twice = base.clone();
    let again = [("A".to_string(), Number(5.0))];
    twice.imported_enums.add("Kind", &again);
    assert_eq!(changed_read(&reads, &twice), None);
}

/// The hash of an alias covers the types in it, in any order of its map.
#[test]
fn a_type_alias_is_hashed_by_content() {
    use perry_hir::types::{ObjectType, PropertyInfo, Type};
    let object = |fields: &[(&str, Type)]| {
        let info = |ty: &Type| PropertyInfo {
            ty: ty.clone(),
            optional: false,
            readonly: false,
        };
        Type::Object(ObjectType {
            name: None,
            properties: fields
                .iter()
                .map(|(n, t)| (n.to_string(), info(t)))
                .collect(),
            property_order: None,
            index_signature: None,
        })
    };
    let ask = |ty: Type| {
        let o = with_aliases(&[("T", ty)]);
        told(|| assert!(o.type_aliases.get("T").is_some()))
    };
    let (a, b) = (("a", Type::Number), ("b", alias_of("PerryI32")));
    let both = ask(object(&[a.clone(), b.clone()]));
    assert_eq!(both, ask(object(&[b.clone(), a.clone()])));
    assert_ne!(both, ask(object(std::slice::from_ref(&a))));
    assert_ne!(both, ask(object(&[a, ("b", alias_of("PerryI16"))])));
}

#[test]
fn the_log_is_the_jobs_and_survives_serialization() {
    let reads = told(|| {
        let log = current();
        std::thread::scope(|scope| {
            scope.spawn(move || {
                let _scope = enter(log);
                note(|| Query::ShadowTests, || 3);
            });
        });
        note(|| Query::PlanMode, || 4);
        note(
            || Query::PlanMode,
            || panic!("a noted question is not hashed again"),
        );
    });
    assert_eq!(reads, [(Query::PlanMode, 4), (Query::ShadowTests, 3)]);
    assert!(current().is_none());
    let row = (Query::Row(4, RowKey::Name("a\n\"b".into())), u64::MAX);
    let text = serde_json::to_string(&row).unwrap();
    assert_eq!(serde_json::from_str::<(Query, u64)>(&text).unwrap(), row);
}

/// The places of a module that reads an element at each of these positions.
fn reads_at(positions: &[u32]) -> (u64, Places) {
    let mut module = perry_hir::Module::new("m.ts");
    module.init.extend(positions.iter().map(|&at| {
        perry_hir::Stmt::Expr(perry_hir::Expr::IndexGet {
            object: Box::new(perry_hir::Expr::LocalGet(0)),
            index: Box::new(perry_hir::Expr::Integer(0)),
            byte_offset: at,
            byte_end: at + 4,
            element_offset: at,
        })
    }));
    perry_hir::stable_hash::identify_module(&module)
}

fn told_at(places: &Places, f: impl FnOnce()) -> Vec<(Query, u64)> {
    let log = ReadLog::new(Arc::new(places.clone()));
    let scope = enter(Some(log.clone()));
    f();
    drop(scope);
    log.reads()
}

/// Every kind of question about a site names it by its place: moved code with
/// equal answers has equal questions, and another answer is another entry.
#[test]
fn a_question_about_a_site_follows_the_site() {
    type Fill = fn(&mut crate::ElisionFacts, u32, u8);
    type Ask = fn(&crate::ElisionFacts, u32);
    let kinds: &[(Fill, Ask)] = &[
        (
            |f, at, v| {
                f.ta_elements.insert(at, v);
            },
            |f, at| {
                f.ta_elements.get(&at);
            },
        ),
        (
            |f, at, v| {
                if v == 1 {
                    f.quiet_ta_store_keys.insert(at);
                }
            },
            |f, at| {
                f.quiet_ta_store_keys.contains(&at);
            },
        ),
        (
            |f, at, v| {
                f.call_kinds.insert((at, at + 4), v.into());
            },
            |f, at| {
                f.call_kinds.get(&(at, at + 4));
            },
        ),
        (
            |f, at, v| {
                let site = Site::Recv(at);
                f.method_sites.insert((site, "m".into()), v.into());
            },
            |f, at| {
                f.method_sites.get(&(Site::Recv(at), "m".to_string()));
            },
        ),
        (
            |f, at, v| {
                f.ta_elements.insert(at, v);
            },
            |f, _| {
                f.ta_elements.iter().count();
            },
        ),
    ];
    let (key, then) = reads_at(&[200, 300, 400]);
    let (moved_key, now) = reads_at(&[100, 200, 300]);
    assert_eq!(key, moved_key);
    for (at, (fill, ask)) in kinds.iter().enumerate() {
        let with =
            |rows: &[(u32, u8)]| with_facts(|f| rows.iter().for_each(|&(at, v)| fill(f, at, v)));
        let base = with(&[(200, 1), (300, 2)]);
        let facts = &base.program_facts.elision;
        let reads = told_at(&then, || {
            [200, 300, 400].iter().for_each(|&at| ask(facts, at))
        });
        assert_eq!(super::changed_read(&reads, &base, &then), None, "case {at}");
        // The code moved and the facts with it.
        let moved = with(&[(100, 1), (200, 2)]);
        assert_eq!(super::changed_read(&reads, &moved, &now), None, "case {at}");
        let facts = &moved.program_facts.elision;
        let again = told_at(&now, || {
            [100, 200, 300].iter().for_each(|&at| ask(facts, at))
        });
        assert_eq!(again, reads, "case {at}");
        // The same nodes, with other answers for them.
        assert!(
            super::changed_read(&reads, &base, &now).is_some(),
            "case {at}"
        );
    }
}

/// A position at which the module has no node has no place to follow: the
/// question holds only while no node of the module moved.
#[test]
fn a_question_about_no_site_holds_while_no_code_moved() {
    let base = with_facts(|f| {
        f.ta_elements.insert(700, 1);
    });
    let facts = &base.program_facts.elision;
    let reads = told_at(&reads_at(&[200]).1, || {
        assert!(facts.ta_elements.get(&700).is_some());
        note_position(700);
    });
    let changed = |at| super::changed_read(&reads, &base, &reads_at(&[at]).1);
    assert_eq!(changed(200), None);
    assert!(changed(300).is_some());
    assert!(changed(700).is_some());
}

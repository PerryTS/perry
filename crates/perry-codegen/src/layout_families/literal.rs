//! Closed literal families keep their source-ordered base slots. A bounded
//! late suffix is optional; it never changes the literal's prototype.
use super::*;

pub(super) fn own_keys(class: &Class) -> Result<OwnKeys, String> {
    // is_literal_shape checked the exact strict positional constructor.
    // Its argument values have already been evaluated before allocation.
    let keys = class
        .literal_layout_keys()
        .ok_or("literal key outside a closed atom layout")?
        .into_iter()
        .map(|key| (FamilyKey::Name(key.to_string()), true))
        .collect();
    // The strict positional constructor only stores its arguments.
    Ok(OwnKeys {
        keys,
        super_inert: true,
        leaks: false,
    })
}

/// The facts' layout of one literal class (R-LATE-SLOTS, DEL-KEY): its
/// birth keys, the late keys after them in slot order, and whether a named
/// delete removes one of its layout keys.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FactsLate {
    pub birth: Vec<String>,
    pub late: Vec<String>,
    pub deleted: bool,
}

/// LAYOUT2 (one layout authority): a literal family the facts describe
/// takes the facts' late keys verbatim, in their order, in place of the
/// census's (`add_late_keys` sees only creation groups; the facts follow
/// every named store, through any binding). Only where the family's own
/// keys are the facts' birth keys. Returns the families the facts keep
/// whatever their late keys (a delete meets a family object).
pub(super) fn facts_late(
    literals: &mut [RawFamily],
    owns: &[usize],
    facts: &BTreeMap<u32, FactsLate>,
) -> BTreeSet<u32> {
    let mut kept = BTreeSet::new();
    for (family, &own) in literals.iter_mut().zip(owns) {
        let Some(f) = facts.get(&family.class_id) else {
            continue;
        };
        let names: Vec<&str> = family.keys[..own]
            .iter()
            .filter_map(FamilyKey::name)
            .collect();
        if names.len() != own || names != f.birth.iter().map(String::as_str).collect::<Vec<_>>() {
            continue;
        }
        family.keys.truncate(own);
        family
            .keys
            .extend(f.late.iter().map(|k| FamilyKey::Name(k.clone())));
        if f.deleted || !f.late.is_empty() {
            kept.insert(family.class_id);
        }
    }
    kept
}

pub(super) fn retain_late(
    raw: &mut Vec<RawFamily>,
    owns: &mut Vec<usize>,
    literals: &BTreeSet<u32>,
    kept: &BTreeSet<u32>,
) {
    let mut at = 0;
    raw.retain(|family| {
        let keep = !literals.contains(&family.class_id)
            || family.keys.len() > owns[at]
            || kept.contains(&family.class_id);
        if keep {
            at += 1;
        } else {
            owns.remove(at);
        }
        keep
    });
}

pub(super) fn finish(layouts: &mut ProgramLayouts, literals: &BTreeSet<u32>) {
    for (id, family) in layouts.families.iter_mut() {
        if !literals.contains(id) {
            continue;
        }
        layouts.literal_families.insert(*id);
        // Literal base stores already name source-order slots. Keep the
        // prefix and place late holes after it, independent of key colours.
        for (slot, (_, at)) in family.keys.iter_mut().enumerate() {
            *at = slot as u32;
        }
        family.slot_count = family.keys.len() as u32;
        debug_assert!(family.variants.is_empty());
    }
    if layouts.literal_families.is_empty() {
        return;
    }
    layouts.coloured_family_keys = 0;
    layouts.coloured_placed = 0;
    for family in layouts.families.values() {
        for (key, at) in &family.keys {
            if let Some((_, colour)) = key.name().and_then(|key| layouts.colored.get(key)) {
                layouts.coloured_family_keys += 1;
                layouts.coloured_placed += u32::from(colour == at);
            }
        }
    }
    use std::hash::{Hash, Hasher};
    let mut digest = std::collections::hash_map::DefaultHasher::new();
    for family in layouts.families.values() {
        family.hash(&mut digest);
    }
    layouts.colored.hash(&mut digest);
    layouts.literal_families.hash(&mut digest);
    layouts.digest = digest.finish();
}

/// `ProgramLayouts::literal_keys`, part of the digest.
pub(super) fn record_keys(layouts: &mut ProgramLayouts, keys: BTreeMap<u32, Vec<String>>) {
    if keys.is_empty() {
        return;
    }
    use std::hash::{Hash, Hasher};
    let mut digest = std::collections::hash_map::DefaultHasher::new();
    layouts.digest.hash(&mut digest);
    keys.hash(&mut digest);
    layouts.digest = digest.finish();
    layouts.literal_keys = keys.into();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (HirModule, ProgramLayouts, u32) {
        let source = r#"
            function make(value) {
                const record = { first: value, second: value, next: null };
                return record;
            }
            function extend(value) {
                const record = make(value);
                record.later = value;
                return record;
            }
            function walk(node) {
                let total = 0;
                while (node) {
                    total += node.first + node.second;
                    node = node.next;
                }
                return total;
            }
            const item = extend(3);
            item.extra = 4;
            walk(item);
        "#;
        let ast = perry_parser::parse_typescript(source, "literal-families.ts").unwrap();
        let hir = perry_hir::lower_module(&ast, "literal-families", "literal-families.ts").unwrap();
        let id = hir
            .classes
            .iter()
            .find(|c| c.is_literal_shape() && c.fields.iter().any(|f| f.name == "first"))
            .expect("closed base literal must be live")
            .id;
        let layouts = compute([("literal-families.ts", &hir)], true, &BTreeMap::new());
        (hir, layouts, id)
    }

    #[test]
    fn literal_late_family_keeps_base_slots_and_holes() {
        let (_, layouts, id) = fixture();
        assert!(
            layouts.literal_families.contains(&id),
            "late literal must be admitted"
        );
        let family = &layouts.families[&id];
        assert_eq!(family.own_count, 3);
        assert_eq!(family.init_count, 3);
        assert!(
            family.keys.iter().any(|(k, _)| k == "later"),
            "factory late store must be included"
        );
        assert!(
            family.keys.iter().any(|(k, _)| k == "extra"),
            "caller late store must be included"
        );
        assert!(family.slot_count > family.own_count);
        for (slot, key) in ["first", "second", "next"].iter().enumerate() {
            assert!(
                family
                    .keys
                    .iter()
                    .any(|(k, at)| k == *key && *at == slot as u32)
            );
        }
        assert!(
            family.variants.is_empty(),
            "factory positions are not constructor positions"
        );
    }

    #[test]
    fn reassigned_receiver_gets_a_candidate_not_a_lifetime_proof() {
        let (hir, layouts, id) = fixture();
        let walk = hir.functions.iter().find(|f| f.name == "walk").unwrap();
        let node = walk.params[0].id;
        let candidates = receiver_groups(&hir, &layouts);
        assert_eq!(
            candidates.candidate(&layouts, node),
            Some(id),
            "loop receiver must have a candidate"
        );
        let mut reassigned = false;
        visit_stmts(&walk.body, &mut |_| {}, &mut |expr| {
            if matches!(expr, Expr::LocalSet(local, _) if *local == node) {
                reassigned = true;
            }
        });
        assert!(reassigned, "the fixture must exercise reassignment");
        let opts = crate::CompileOptions {
            emit_ir_only: true,
            program_layouts: std::sync::Arc::new(layouts),
            ..Default::default()
        };
        let ir = String::from_utf8(crate::compile_module(&hir, opts).unwrap()).unwrap();
        let walk_ir = ir
            .split("\ndefine ")
            .find(|body| {
                body.lines()
                    .next()
                    .is_some_and(|line| line.contains("walk("))
            })
            .expect("walk function must be emitted");
        let walk_ir = walk_ir.split("\n}").next().unwrap();
        assert_eq!(
            walk_ir
                .lines()
                .filter(|line| line.contains("class_family.word") && line.ends_with(':'))
                .count(),
            3,
            "each of the loop's three reads needs its current-shape guard"
        );
        assert_eq!(
            walk_ir
                .lines()
                .filter(|line| line.contains("class_family.present") && line.ends_with(':'))
                .count(),
            3,
            "each read needs its own current-slot presence test"
        );
        let word_address = format!(
            "getelementptr i8, ptr @perry_layout_class_{id}, i64 {}",
            crate::runtime_abi::LAYOUT_DESC_WORD_OFFSET
        );
        let word_pointers: Vec<_> = walk_ir
            .lines()
            .filter(|line| line.contains(&word_address))
            .map(|line| line.split_once(" = ").unwrap().0.trim())
            .collect();
        assert_eq!(
            word_pointers.len(),
            3,
            "each current-shape guard must address the immutable DPA word"
        );
        for pointer in word_pointers {
            assert_eq!(
                walk_ir
                    .lines()
                    .filter(|line| line.ends_with(&format!(" = load i32, ptr {pointer}")))
                    .count(),
                1,
                "each current-shape guard must load its immutable word"
            );
        }
        assert!(
            ir.contains(&format!("@perry_layout_class_{id}")),
            "literal descriptor must be live"
        );
        assert!(
            ir.lines().any(|line| {
                line.contains("@perry_alloc_literal_layout(")
                    && (line.contains("call ptr") || line.contains("invoke ptr"))
            }),
            "literal birth must use the section/agent publication entry"
        );
        let descriptor = ir
            .lines()
            .find(|line| line.starts_with(&format!("@perry_layout_class_{id} = global")))
            .expect("literal family descriptor must be defined");
        // The section name is the target's (the module's own triple: the
        // host's by default).
        let triple = ir
            .lines()
            .find_map(|line| line.strip_prefix("target triple = \""))
            .and_then(|rest| rest.strip_suffix('"'))
            .expect("module must name its target triple");
        let literal_section = crate::layout_desc::section(
            triple,
            "perry_literal_layouts",
            "__DATA,__perry_litlay",
            ".perrylit$m",
        );
        assert!(
            descriptor.contains(&format!(r#"section "{literal_section}""#)),
            "unused literal family must be outside startup's descriptor section"
        );
        let fields: Vec<_> = descriptor
            .split_once("} { ")
            .expect("descriptor initializer must be present")
            .1
            .split(", ")
            .collect();
        let word = fields[5]
            .strip_prefix("i32 ")
            .unwrap()
            .parse::<i32>()
            .unwrap() as u32;
        let row = word
            .wrapping_sub(crate::runtime_abi::LAYOUT_TAG)
            .wrapping_add(crate::runtime_abi::LAYOUT_ROW_BIAS)
            & crate::runtime_abi::LAYOUT_ROW_MASK;
        assert!(
            (crate::runtime_abi::NATIVE_LAYOUT_ROWS..crate::runtime_abi::LAYOUT_ROW_LIMIT)
                .contains(&row),
            "literal family must carry an ordinary static DPA word"
        );
        assert!(
            descriptor.contains("i64 0, ptr inttoptr (i64 0 to ptr)"),
            "literal family must retain Object.prototype"
        );
        // The descriptor carries its static GC scan plan: the pointer-bearing
        // slots of the family's field representation (`layout_gc_plan`).
        let slots = fields[4]
            .strip_prefix("i32 ")
            .unwrap()
            .parse::<u32>()
            .unwrap();
        let rep = fields[6]
            .strip_prefix("i64 ")
            .unwrap()
            .parse::<i64>()
            .unwrap() as u64;
        let plan = crate::runtime_abi::layout_gc_plan(slots, rep);
        assert_ne!(
            plan & crate::runtime_abi::LAYOUT_GC_PLAN_STATIC,
            0,
            "a small literal family has a static GC scan plan"
        );
        assert!(
            descriptor.contains(&format!(
                "ptr null, i32 0, i32 {}, ptr getelementptr",
                plan as i32
            )),
            "the identity cell must remain unpublished until first birth, and the plan is emitted"
        );
        assert!(
            descriptor.contains("i32 0, i32 0, ptr null"),
            "literal identity must not claim a synthetic class prototype"
        );
        assert!(
            walk_ir.contains("icmp eq i32"),
            "current shape must be compared"
        );
    }

    /// A laid out literal's added key is stored into the slot its one layout
    /// reserves: no second descriptor of the family, no new layout word.
    #[test]
    fn a_late_key_store_keeps_the_one_layout() {
        let source = r#"
            function make(value: any, f: any): any {
                const item: any = { name: "a", event: "press" };
                // An opaque call between birth and add keeps the add a store
                // (a straight-line add is folded into the literal).
                f(value);
                item.mouse = value;
                return item;
            }
            function read(item: any): any { return item.event + item.mouse; }
            const use = (x: any) => x;
            console.log(read(make(1, use)), read(make("x", use)));
        "#;
        let ast = perry_parser::parse_typescript(source, "late-store.ts").unwrap();
        let hir = perry_hir::lower_module(&ast, "late-store", "late-store.ts").unwrap();
        let layouts = compute([("late-store.ts", &hir)], true, &BTreeMap::new());
        let family = layouts
            .literal_families
            .iter()
            .map(|id| &layouts.families[id])
            .find(|family| family.keys.iter().any(|(key, _)| key == "mouse"))
            .expect("the late key must be laid out");
        let slot = family.keys.iter().find(|(k, _)| k == "mouse").unwrap().1;
        let opts = crate::CompileOptions {
            emit_ir_only: true,
            program_layouts: std::sync::Arc::new(layouts),
            ..Default::default()
        };
        let ir = String::from_utf8(crate::compile_module(&hir, opts).unwrap()).unwrap();
        assert!(
            !ir.contains("@perry_layout_fam_"),
            "the program layouts are the family's only descriptor"
        );
        let make = ir
            .split("\ndefine ")
            .find(|body| body.lines().next().is_some_and(|l| l.contains("make(")))
            .expect("make must be emitted");
        let make = make.split("\n}").next().unwrap();
        assert!(
            make.contains("family_set.gc_bookkeeping"),
            "the add must be an inline slot store (slot {slot}):\n{make}"
        );
        assert!(
            !make.contains("js_put_value_set") && !make.contains("i64 4"),
            "the add must neither call nor touch the layout word:\n{make}"
        );
    }

    /// The slot store asks nothing about integrity levels or inheritors, so
    /// only an object nothing else can reach may take it: once the object was
    /// passed on, aliased into another object or captured between its birth
    /// and the add, the add is the ordinary `[[Set]]`.
    #[test]
    fn a_late_key_store_is_inline_only_while_nothing_else_reaches_the_object() {
        let source = r#"
            function plain(value: any, f: any): any {
                const item: any = { name: "a", event: "press" };
                f(value);
                item.mouse = value;
                return item;
            }
            function passed(value: any, f: any): any {
                const item: any = { name: "a", event: "press" };
                f(item);
                item.mouse = value;
                return item;
            }
            function boxed(value: any, f: any): any {
                const item: any = { name: "a", event: "press" };
                const box: any = { item };
                f(box);
                item.mouse = value;
                return item;
            }
            function captured(value: any, f: any): any {
                const item: any = { name: "a", event: "press" };
                f(() => item);
                item.mouse = value;
                return item;
            }
            function read(item: any): any { return item.event + item.mouse; }
            const use = (x: any) => x;
            console.log(read(plain(1, use)), read(passed(1, use)), read(boxed(1, use)), read(captured(1, use)));
        "#;
        let ast = perry_parser::parse_typescript(source, "late-reach.ts").unwrap();
        let hir = perry_hir::lower_module(&ast, "late-reach", "late-reach.ts").unwrap();
        let layouts = compute([("late-reach.ts", &hir)], true, &BTreeMap::new());
        let opts = crate::CompileOptions {
            emit_ir_only: true,
            program_layouts: std::sync::Arc::new(layouts),
            ..Default::default()
        };
        let ir = String::from_utf8(crate::compile_module(&hir, opts).unwrap()).unwrap();
        let inline = |name: &str| {
            let call = format!("__{name}(");
            let bodies: Vec<_> = ir
                .split("\ndefine ")
                .filter(|body| body.lines().next().is_some_and(|l| l.contains(&call)))
                .filter_map(|body| body.split("\n}").next())
                .collect();
            assert!(!bodies.is_empty(), "{name} must be emitted");
            bodies.iter().any(|body| body.contains("family_set"))
        };
        assert!(inline("plain"), "the control must take the inline store");
        for name in ["passed", "boxed", "captured"] {
            assert!(!inline(name), "{name}: the object was reachable elsewhere");
        }
    }

    #[test]
    fn unknown_shared_name_stores_do_not_admit_literal_families() {
        let source = r#"
            function make() { const record = { first: 1, second: 2 }; return record; }
            function edit(record) {
                console.log(record.first, record.second);
                record.unrelated = 3;
            }
            const item = make();
            edit(item);
        "#;
        let ast = perry_parser::parse_typescript(source, "unknown-late.ts").unwrap();
        let hir = perry_hir::lower_module(&ast, "unknown-late", "unknown-late.ts").unwrap();
        assert!(hir.classes.iter().any(Class::is_literal_shape));
        let layouts = compute([("unknown-late.ts", &hir)], true, &BTreeMap::new());
        assert!(
            layouts.literal_families.is_empty(),
            "a parameter's shared keys are not creation-linked late stores"
        );
        assert!(receiver_groups(&hir, &layouts).0.is_empty());
    }

    #[test]
    fn literal_without_late_stores_keeps_its_existing_birth() {
        let ast = perry_parser::parse_typescript(
            "const value = { first: 1, second: 2 }; console.log(value.first);",
            "closed.ts",
        )
        .unwrap();
        let hir = perry_hir::lower_module(&ast, "closed", "closed.ts").unwrap();
        assert!(hir.classes.iter().any(Class::is_literal_shape));
        let layouts = compute([("closed.ts", &hir)], true, &BTreeMap::new());
        assert!(layouts.literal_families.is_empty());
        assert!(receiver_groups(&hir, &layouts).0.is_empty());
    }

    /// A deleted key keeps its literal on the fixed layout, whatever the keys
    /// are called: `constructor` is an ordinary own key of a literal.
    #[test]
    fn a_literal_with_a_constructor_key_has_the_facts_layout() {
        let ast = perry_parser::parse_typescript(
            "const value = { a: 1, constructor: 2, c: 3 }; console.log(value.c);",
            "ctor-key.ts",
        )
        .unwrap();
        let hir = perry_hir::lower_module(&ast, "ctor-key", "ctor-key.ts").unwrap();
        let class = hir.classes.iter().find(|c| c.is_literal_shape()).unwrap();
        let birth = ["a", "constructor", "c"].map(String::from).to_vec();
        let facts = BTreeMap::from([(
            class.id,
            FactsLate {
                birth: birth.clone(),
                late: Vec::new(),
                deleted: true,
            },
        )]);
        let layouts = compute_image_with_facts(
            [("ctor-key.ts", &hir)],
            true,
            true,
            &BTreeMap::new(),
            &facts,
            &FromHir,
        );
        let family = &layouts.families[&class.id];
        for (slot, key) in birth.iter().enumerate() {
            assert!(
                family
                    .keys
                    .iter()
                    .any(|(k, at)| k == key && *at == slot as u32),
                "{key} at {slot}"
            );
        }
    }
}

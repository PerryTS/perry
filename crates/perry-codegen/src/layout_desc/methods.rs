//! Static family method tables, derived only from complete prototype shapes.
use super::*;
use crate::layout_ordinals::StaticWord;
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Weak};

type SelectedMethod = (String, Vec<(u32, u32)>, usize);

// Guards name the prototype's shape identity.
// One selection rule serves both the emitted index and call-site eligibility.
// In particular, an unrelated prototype's method cannot make a family eligible.
fn selected(fam: &ClassFamilyLayout) -> Vec<SelectedMethod> {
    let mut cid = fam.class_id;
    let mut guards = Vec::new();
    let mut seen = BTreeSet::new();
    let mut names = BTreeSet::new();
    let mut methods = Vec::new();
    for _ in 0..64 {
        if !seen.insert(cid) {
            break;
        }
        let Some((identity, shape)) =
            crate::codegen::static_shape_ids::static_prototype_identity(cid)
        else {
            break;
        };
        guards.push((cid, identity));
        for (slot, bytes) in shape
            .keys
            .split(|b| *b == 0)
            .take(shape.key_count as usize)
            .enumerate()
        {
            let Ok(name) = std::str::from_utf8(bytes) else {
                continue;
            };
            if name.is_empty()
                || !names.insert(name.to_string())
                || fam.keys.iter().any(|(k, _)| k == name)
                || name == "constructor"
                || !shape.constfn.iter().any(|f| f.slot as usize == slot)
            {
                continue;
            }
            methods.push((name.to_string(), guards.clone(), slot));
        }
        match shape.proto {
            crate::codegen::BirthProto::Prototype(_, parent) if parent != 0 => cid = parent,
            _ => break,
        }
    }
    methods
}

/// The families whose instances answer each method name, for one module's
/// view of the program: its class families, its completed contents and the
/// image's layout plan. All three are immutable `Arc`s, so the view is stale
/// exactly when one of them is another value. The module owns the first two: a
/// `Weak` keeps their addresses from being used again, not their contents.
struct FamilyMethods {
    layouts: Weak<ProgramLayouts>,
    finals: Weak<crate::codegen::static_shape_ids::FinalIds>,
    plan: Arc<crate::layout_ordinals::PlanIndex>,
    /// Method name -> the keys of the families whose emitted index holds it.
    families: HashMap<String, Vec<u32>>,
    /// The answers given so far.
    words: RefCell<HashMap<String, Arc<[StaticWord]>>>,
}

impl FamilyMethods {
    fn new(layouts: &Arc<ProgramLayouts>) -> Self {
        let mut families: HashMap<String, Vec<u32>> = HashMap::new();
        // A family answers a method only through its own prototype's content.
        for cid in crate::codegen::static_shape_ids::static_prototype_classes() {
            let Some(fam) = layouts.families.get(&cid) else {
                continue;
            };
            for (name, _, _) in selected(fam) {
                families.entry(name).or_default().push(cid);
            }
        }
        Self {
            layouts: Arc::downgrade(layouts),
            finals: Arc::downgrade(&crate::codegen::static_shape_ids::final_ids()),
            plan: crate::layout_ordinals::current_index(),
            families,
            words: Default::default(),
        }
    }

    fn describes(&self, layouts: &Arc<ProgramLayouts>) -> bool {
        std::ptr::eq(self.layouts.as_ptr(), Arc::as_ptr(layouts))
            && std::ptr::eq(
                self.finals.as_ptr(),
                Arc::as_ptr(&crate::codegen::static_shape_ids::final_ids()),
            )
            && Arc::ptr_eq(&self.plan, &crate::layout_ordinals::current_index())
    }

    fn words(&self, layouts: &ProgramLayouts, property: &str) -> Arc<[StaticWord]> {
        if let Some(words) = self.words.borrow().get(property) {
            return words.clone();
        }
        let mut rows: Vec<StaticWord> = Vec::new();
        for key in self.families.get(property).into_iter().flatten() {
            let fam = &layouts.families[key];
            let symbol = format!("perry_layout_class_{}", fam.class_id);
            rows.extend(crate::layout_ordinals::family_rows(&symbol));
            for i in 0..fam.variants.len() {
                rows.extend(crate::layout_ordinals::family_rows(&format!(
                    "{symbol}_v{i}"
                )));
            }
        }
        // In plan order.
        crate::layout_ordinals::sort_by_number(&mut rows, |word| *word);
        rows.dedup();
        let words: Arc<[StaticWord]> = rows.into();
        self.words
            .borrow_mut()
            .insert(property.to_string(), words.clone());
        words
    }
}

/// The layout words of every family instance whose emitted method index
/// contains `property`, in plan order.
pub(crate) fn family_words(layouts: &Arc<ProgramLayouts>, property: &str) -> Arc<[StaticWord]> {
    thread_local! {
        static CURRENT: RefCell<Option<FamilyMethods>> = const { RefCell::new(None) };
    }
    CURRENT.with(|current| {
        let mut current = current.borrow_mut();
        if !current.as_ref().is_some_and(|c| c.describes(layouts)) {
            *current = Some(FamilyMethods::new(layouts));
        }
        current.as_ref().unwrap().words(layouts, property)
    })
}

pub(super) fn emit(
    llmod: &mut LlModule,
    strings: &mut StringPool,
    atoms: &mut BTreeMap<String, String>,
    fam: &ClassFamilyLayout,
) -> String {
    let methods: Vec<_> = selected(fam)
        .into_iter()
        .filter_map(|(name, guards, slot)| {
            let a = atom(llmod, strings, atoms, &name)?;
            Some((name, a, guards, slot))
        })
        .collect();
    if methods.is_empty() {
        return "null".into();
    }
    let cap = (methods.len() * 2).next_power_of_two();
    let mut entries = vec!["{ ptr, ptr, i32, i32 } zeroinitializer".to_string(); cap];
    for (i, (name, a, chain, slot)) in methods.iter().enumerate() {
        let g = format!("perry_family_method_guards_{}_{}", fam.class_id, i);
        let chain: Vec<(u32, StaticWord)> = chain
            .iter()
            .map(|(cid, identity)| (*cid, crate::layout_ordinals::static_word(*identity)))
            .collect();
        let items = chain
            .iter()
            .enumerate()
            .map(|(at, (cid, word))| {
                let word = word.field(&g, 8 * at as u64 + 4);
                format!("{{ i32, i32 }} {{ i32 {cid}, i32 {word} }}")
            })
            .collect::<Vec<_>>()
            .join(", ");
        let kind = chain
            .first()
            .map_or("constant", |(_, word)| word.data_kind());
        llmod.add_raw_global(format!(
            "@{g} = private {kind} [{} x {{ i32, i32 }}] [{items}], align 4",
            chain.len()
        ));
        let mut at = atom_hash(name) as usize & (cap - 1);
        while !entries[at].ends_with("zeroinitializer") {
            at = (at + 1) & (cap - 1);
        }
        // The holder is a class prototype, which carries the meta word.
        let off = key_off(
            &llmod.target_triple,
            crate::target_layout::HeaderForm::Meta,
            *slot as u32,
        );
        entries[at] = format!(
            "{{ ptr, ptr, i32, i32 }} {{ ptr @{a}, ptr @{g}, i32 {}, i32 {off} }}",
            chain.len()
        );
    }
    let name = format!("perry_family_methods_{}", fam.class_id);
    llmod.add_raw_global(format!(
        "@{name}_entries = private constant [{cap} x {{ ptr, ptr, i32, i32 }}] [{}], align 8",
        entries.join(", ")
    ));
    llmod.add_raw_global(format!("@{name} = private constant {{ i32, i32, ptr }} {{ i32 {}, i32 0, ptr @{name}_entries }}, align 8", cap - 1));
    format!("@{name}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codegen::{BirthProto, BirthShape, ConstFnBirth};
    use std::collections::HashMap;

    fn prototype(cid: u32, parent: u32, keys: &[(&str, bool)]) -> BirthShape {
        BirthShape {
            keys: keys
                .iter()
                .flat_map(|(k, _)| k.bytes().chain([0]))
                .collect(),
            key_count: keys.len() as u32,
            live: keys.len() as u32,
            proto: BirthProto::Prototype(cid, parent),
            typed: None,
            rep: 0,
            constfn: keys
                .iter()
                .enumerate()
                .filter(|(_, (_, method))| *method)
                .map(|(i, _)| ConstFnBirth {
                    slot: i as u32,
                    symbol: format!("body_{cid}_{i}$info"),
                })
                .collect(),
            private: vec![],
            brands: vec![],
            attrs: vec![0; keys.len()],
        }
    }
    fn table(own: &[&str], complete_leaf: bool) -> String {
        table_naming(own, complete_leaf, false)
    }
    fn table_naming(own: &[&str], complete_leaf: bool, word_cells: bool) -> String {
        let mut shapes = vec![(
            prototype(
                700,
                0,
                &[("constructor", false), ("m", true), ("blocked", true)],
            ),
            100000,
        )];
        if complete_leaf {
            shapes.push((
                prototype(
                    701,
                    700,
                    &[("constructor", false), ("own", true), ("blocked", false)],
                ),
                100001,
            ));
        }
        let descriptors = [
            "perry_layout_class_701",
            "perry_layout_class_701_v0",
            "perry_layout_class_701_v1",
            "perry_layout_class_702",
        ]
        .into_iter()
        .map(|symbol| crate::layout_ordinals::OrdinalInput {
            key: crate::layout_ordinals::LayoutKey::Descriptor {
                module: "test".into(),
                symbol: symbol.into(),
                content: vec![],
            },
            requested_shape_id: 0,
            band: 0,
            proto_kind: u8::from(symbol.ends_with("_v1")),
            role: crate::layout_ordinals::LayoutRole::ClassFamily,
        });
        let mut plan = crate::ProgramLayoutOrdinals::assign(
            crate::layout_ordinals::native_inputs(),
            shapes
                .iter()
                .map(|(s, id)| crate::layout_ordinals::identity_input(s, *id))
                .chain(descriptors),
        )
        .unwrap();
        plan.word_cells = word_cells;
        crate::layout_ordinals::begin_module("test", std::sync::Arc::new(plan), false);
        crate::codegen::static_shape_ids::set_module_static_ids(
            "test",
            &[],
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
            &shapes,
            &Default::default(),
        );
        let family = ClassFamilyLayout {
            class_id: 701,
            parent_class_id: 700,
            keys: own
                .iter()
                .enumerate()
                .map(|(i, k)| (k.to_string().into(), i as u32))
                .collect(),
            slot_count: own.len() as u32,
            own_count: own.len() as u32,
            init_count: own.len() as u32,
            discriminant: 0,
            variants: vec![],
            born_with_keys: false,
        };
        let mut layouts = ProgramLayouts::default();
        let mut eligible = family.clone();
        eligible
            .variants
            .push(crate::layout_families::FamilyVariant {
                key_bits: 0,
                keys: vec![],
                slot_count: 0,
            });
        // A descriptor with a non-default prototype tag is outside the
        // runtime's family band, even when it shares a method table.
        eligible
            .variants
            .push(crate::layout_families::FamilyVariant {
                key_bits: 1,
                keys: vec![],
                slot_count: 0,
            });
        layouts.families.insert(701, eligible);
        let mut unrelated = family.clone();
        unrelated.class_id = 702; // no complete prototype for this family
        layouts.families.insert(702, unrelated);
        let layouts = Arc::new(layouts);
        for property in ["m", "own", "blocked", "missing", "m"] {
            let words = family_words(&layouts, property);
            let expected = match property {
                "m" | "own" if complete_leaf && !own.contains(&property) => 2,
                _ => 0,
            };
            assert_eq!(
                words.len(),
                expected,
                "{property}: own/accessor shadows, incomplete holders and unrelated families must be excluded"
            );
            let mut spelled: Vec<String> = words.iter().map(|word| word.to_string()).collect();
            spelled.sort();
            if word_cells && expected != 0 {
                let cell = "%perry.word.i32.perry_layout_word_perry_layout_class_701";
                assert_eq!(spelled, [cell.to_string(), format!("{cell}_v0")]);
            } else {
                assert!(spelled.iter().all(|word| word.parse::<u32>().is_ok()));
            }
        }
        let mut module = LlModule::new("x86_64-unknown-linux-gnu");
        let mut strings = StringPool::new();
        let pointer = emit(&mut module, &mut strings, &mut BTreeMap::new(), &family);
        crate::layout_ordinals::word_cells::finish_module(&mut module, "test");
        let ir = module.to_ir();
        crate::codegen::static_shape_ids::set_module_static_ids(
            "test",
            &[],
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
            &[],
            &Default::default(),
        );
        format!("{pointer}\n{ir}")
    }
    #[test]
    fn family_method_index_keeps_complete_inherited_proofs_and_stops_at_accessors() {
        let ir = table(&[], true);
        assert!(ir.contains(&format!(
            "i32 701, i32 {}",
            crate::layout_ordinals::static_word(100001)
        )));
        assert!(ir.contains(&format!(
            "i32 700, i32 {}",
            crate::layout_ordinals::static_word(100000)
        )));
        let off = key_off(
            "x86_64-unknown-linux-gnu",
            crate::target_layout::HeaderForm::Meta,
            1,
        );
        assert!(
            ir.contains(&format!("i32 2, i32 {off}")),
            "inherited m needs both holder words and its slot offset"
        );
        assert!(
            !ir.contains("c\"blocked"),
            "an accessor blocks the parent's same-name method"
        );
        assert!(!ir.starts_with("null"));
    }
    /// In a build with word cells every word of the guard tables starts
    /// unfixed and is listed with its holder's cell.
    #[test]
    fn family_method_guards_list_every_word_with_its_cell() {
        let ir = table_naming(&[], true, true);
        let unfixed = perry_abi::LAYOUT_WORD_UNFIXED;
        let mut fields = 0;
        for line in ir
            .lines()
            .filter(|line| line.starts_with("@perry_family_method_guards_"))
        {
            let global = &line[1..line.find(' ').unwrap()];
            assert!(line.contains(" = private global ["), "{line}");
            let holders: Vec<&str> = line
                .split("{ i32, i32 } { i32 ")
                .skip(1)
                .map(|item| item.split(" }").next().unwrap())
                .collect();
            for (at, holder) in holders.into_iter().enumerate() {
                let (cid, word) = holder.split_once(", i32 ").unwrap();
                assert_eq!(word, unfixed.to_string(), "{line}");
                // Prototype 700 has identity 100000, 701 has 100001.
                let row = format!(
                    "{{ ptr getelementptr (i8, ptr @{global}, i64 {}), ptr @perry_layout_word_{} }}",
                    8 * at + 4,
                    cid.parse::<u32>().unwrap() + 99300
                );
                assert_eq!(ir.matches(&row).count(), 1, "{row}\n{ir}");
                fields += 1;
            }
        }
        assert!(fields >= 2, "{ir}");
        assert_eq!(ir.matches("{ ptr getelementptr (i8, ").count(), fields);
    }
    #[test]
    fn own_layout_keys_and_incomplete_chains_cannot_bind_inherited_methods() {
        assert!(table(&[], false).starts_with("null"));
        let ir = table(&["m", "own"], true);
        assert!(
            ir.starts_with("null"),
            "own slots shadow both callable candidates"
        );
    }
}

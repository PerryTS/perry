use super::*;
use crate::codegen::BirthProto;
use crate::stubs::SeedImage;
use std::sync::Arc;

const TRIPLE: &str = "x86_64-unknown-linux-gnu";

fn shape(key: &str) -> crate::BirthShape {
    crate::BirthShape {
        keys: format!("{key}\0").into_bytes(),
        key_count: 1,
        live: 4,
        proto: BirthProto::Literal,
        typed: None,
        rep: 0,
        constfn: Vec::new(),
        private: Vec::new(),
        brands: Vec::new(),
        attrs: Vec::new(),
    }
}

fn descriptor(module: &str, symbol: &str, content: &str) -> OrdinalInput {
    OrdinalInput {
        key: LayoutKey::Descriptor {
            module: module.into(),
            symbol: symbol.into(),
            content: content.as_bytes().to_vec(),
        },
        requested_shape_id: 0,
        band: 0,
        proto_kind: 0,
        role: LayoutRole::ClassFamily,
    }
}

const X: u32 = 0x9000_0001;
const Y: u32 = 0x9000_0002;

/// A program of the shapes `x` and `y` and one family, `extra` rows first.
fn plan(extra: usize, word_cells: bool) -> Arc<ProgramLayoutOrdinals> {
    let mut inputs: Vec<OrdinalInput> = (0..extra)
        .map(|i| identity_input(&shape(&format!("a{i}")), 0x8000_1000 + i as u32))
        .collect();
    inputs.extend((0..extra).map(|i| descriptor("a", &format!("a_family_{i}"), "")));
    inputs.push(identity_input(&shape("x"), X));
    inputs.push(identity_input(&shape("y"), Y));
    inputs.push(descriptor("m", "family", "f"));
    let mut plan = ProgramLayoutOrdinals::assign(native_inputs(), inputs).unwrap();
    plan.word_cells = word_cells;
    Arc::new(plan)
}

/// A module that names words in code, in data and in a phi.
fn module_ir(plan: Arc<ProgramLayoutOrdinals>) -> String {
    module_ir_for(plan, TRIPLE)
}

fn module_ir_for(plan: Arc<ProgramLayoutOrdinals>, triple: &str) -> String {
    begin_module("m", plan, false);
    let mut module = LlModule::new(triple);
    emit_request(&mut module, X);
    let (x, y) = (static_word(X), static_word(Y));
    let family = current_plan().descriptor_template_word("family").unwrap();
    let kind = x.data_kind();
    module.add_raw_global(format!(
        "@guards = private {kind} [2 x {{ i32, i32 }}] [{{ i32, i32 }} {{ i32 1, i32 {} }}, {{ i32, i32 }} {{ i32 2, i32 {} }}], align 4",
        x.field("guards", 4),
        family.field("guards", 12)
    ));
    let func = module.define_function("site", I32, vec![(I64, "%header".into())]);
    let other = func.create_block("entry").label.clone();
    let join = func.create_block("join").label.clone();
    let blk = func.block_mut(0).unwrap();
    let same = blk.icmp_eq(I64, "%header", &x.packed(7));
    let wide = blk.icmp_eq(I64, "%header", &y.wide(1 << 63));
    let same = blk.or(crate::types::I1, &same, &wide);
    blk.emit_raw(format!("call void @use(i32 {}, i32 {family})", y.signed()));
    blk.cond_br(&same, &join, &join);
    let blk = func.block_mut(1).unwrap();
    let word = StaticWord::phi(blk, &[(x, other.as_str()), (y, other.as_str())]);
    blk.ret(I32, &word);
    word_cells::finish_module(&mut module, "m");
    module.to_ir()
}

fn seed_ir(plan: &ProgramLayoutOrdinals) -> String {
    crate::stubs::static_shape_seed_ll_with_plan(
        &[(X, shape("x"))],
        plan,
        true,
        Some(TRIPLE),
        SeedImage {
            permanent_image: true,
            layouts: None,
            desc_rows: &[],
            seed_image: None,
            row_colours: Default::default(),
        },
    )
}

#[test]
fn a_moved_row_changes_no_module_unit_that_names_words_by_cell() {
    assert_ne!(
        plan(0, true).identity_word(X),
        plan(3, true).identity_word(X),
        "the extra rows move x"
    );
    assert_eq!(module_ir(plan(0, true)), module_ir(plan(3, true)));
    assert_ne!(module_ir(plan(0, false)), module_ir(plan(3, false)));
}

#[test]
fn the_default_mode_spells_immediates_and_no_cell() {
    let plan = plan(0, false);
    let word = plan.identity_word(X).unwrap();
    let ir = module_ir(plan.clone());
    assert!(ir.contains(&format!("{{ i32 {X}, i32 {word} }}")), "{ir}");
    assert!(ir.contains("@guards = private constant"), "{ir}");
    assert!(
        ir.contains(&((u64::from(word) << 32) | 7).to_string()),
        "{ir}"
    );
    for absent in ["perry_layout_word_", "perry_word_fix", "%perry.word"] {
        assert!(!ir.contains(absent), "{absent}: {ir}");
    }
    assert!(!seed_ir(&plan).contains("perry_layout_word_"));
}

#[test]
fn a_coff_debug_unit_keeps_the_immediate() {
    const COFF: &str = "x86_64-pc-windows-msvc";
    let debug = |triple| super::super::build_names_words_by_cell(true, true, triple);
    assert!(debug(TRIPLE));
    assert!(debug("arm64-apple-macosx15.0.0"));
    let plan = plan(0, debug(COFF));
    let word = plan.identity_word(X).unwrap();
    let ir = module_ir_for(plan, COFF);
    assert!(ir.contains(&format!("{{ i32 {X}, i32 {word} }}")), "{ir}");
    for absent in ["perry_layout_word_", "pwfix", "%perry.word"] {
        assert!(!ir.contains(absent), "{absent}: {ir}");
    }
}

#[test]
fn the_seed_unit_defines_each_cell_and_request_once() {
    let plan = plan(2, true);
    let ir = seed_ir(&plan);
    for id in [X, Y] {
        let word = plan.identity_word(id).unwrap();
        for line in [
            format!("@perry_layout_word_{id} = hidden constant i32 {word}, align 4"),
            format!(
                "@perry_layout_request_{id} = hidden global {{ i32, i32 }} {{ i32 {id}, i32 {word} }}, align 4"
            ),
        ] {
            assert_eq!(ir.matches(&line).count(), 1, "{line}\n{ir}");
        }
    }
    let family = plan.descriptor_template_word("family").unwrap().word;
    let line = format!("@perry_layout_word_family = hidden constant i32 {family}, align 4");
    assert_eq!(ir.matches(&line).count(), 1, "{ir}");
    let module = module_ir(plan);
    assert!(!module.contains("%perry.word"), "{module}");
    assert!(module.contains(&format!(
        "@perry_layout_word_{X} = external hidden constant i32"
    )));
    assert!(module.contains(&format!(
        "@perry_layout_request_{X} = external hidden global {{ i32, i32 }}"
    )));
}

/// Every word field starts unfixed and is listed with its own cell.
#[test]
fn a_module_lists_every_word_field_of_its_data() {
    let ir = module_ir(plan(0, true));
    let unfixed = perry_abi::LAYOUT_WORD_UNFIXED;
    assert_eq!(ir.matches(&format!("i32 {unfixed}")).count(), 2, "{ir}");
    assert!(ir.contains("@guards = private global"), "{ir}");
    for (offset, cell) in [(4, X.to_string()), (12, "family".into())] {
        let row = format!(
            "{{ ptr getelementptr (i8, ptr @guards, i64 {offset}), ptr @perry_layout_word_{cell} }}"
        );
        assert_eq!(ir.matches(&row).count(), 1, "{row}\n{ir}");
    }
    assert!(ir.contains("section \"perry_word_fix\""), "{ir}");
    assert!(ir.contains("@llvm.used"), "{ir}");
}

#[test]
fn a_phi_that_takes_a_placeholder_falls_back_to_the_immediate() {
    let plan = plan(0, true);
    begin_module("m", plan.clone(), false);
    let mut module = LlModule::new(TRIPLE);
    let func = module.define_function("site", I32, vec![]);
    let blk = func.create_block("entry");
    let word = blk.phi(I32, &[(&static_word(X).to_string(), "a")]);
    blk.ret(I32, &word);
    let ir = module.to_ir();
    let word = plan.identity_word(X).unwrap();
    assert!(ir.contains(&format!("phi i32 [ {word}, %a ]")), "{ir}");
}

/// Two descriptors of one symbol have two cells, and a third row does not
/// rename either.
#[test]
fn descriptors_that_share_a_symbol_have_their_own_cells() {
    let cells = |extra: usize| {
        let mut inputs = vec![descriptor("m", "twin", "1"), descriptor("n", "twin", "2")];
        inputs.extend((0..extra).map(|i| descriptor("a", &format!("other{i}"), "")));
        let mut plan = ProgramLayoutOrdinals::assign(native_inputs(), inputs).unwrap();
        plan.word_cells = true;
        let index = PlanIndex::new(Arc::new(plan.clone()));
        for entry in &plan.entries {
            if matches!(entry.key, LayoutKey::Descriptor { .. }) {
                let cell = index.descriptor_cell(entry.ordinal);
                assert_eq!(plan.word_cells()[&cell], entry.word());
            }
        }
        let mut names: Vec<String> = plan.word_cells().into_keys().collect();
        names.retain(|name| name.contains("twin"));
        names
    };
    assert_eq!(cells(0).len(), 2);
    assert_eq!(cells(0), cells(3));
}

#[test]
fn the_index_names_every_row_as_the_plan_does() {
    for cells in [false, true] {
        let plan = plan(2, cells);
        begin_module("m", plan.clone(), false);
        let index = current_index();
        let names = plan.word_cells();
        for id in [X, Y] {
            let word = index.static_word(id).unwrap();
            assert_eq!(Some(word.word), plan.identity_word(id));
            assert_eq!(word.in_cell(), cells);
        }
        for symbol in ["family", "a_family_1"] {
            let [word] = index.family_rows(symbol)[..] else {
                panic!("one row of {symbol}")
            };
            assert_eq!(word.word, names[&format!("perry_layout_word_{symbol}")]);
            let spelled = if cells {
                format!("%perry.word.i32.perry_layout_word_{symbol}")
            } else {
                word.word.to_string()
            };
            assert_eq!(word.to_string(), spelled);
        }
        assert_eq!(index.static_word(1), None);
    }
}

#[test]
fn the_fix_function_exists_only_with_cells() {
    for (word_cells, defined) in [(true, true), (false, false)] {
        begin_module("m", plan(0, word_cells), false);
        for triple in [TRIPLE, "aarch64-apple-darwin", "x86_64-pc-windows-msvc"] {
            let mut module = LlModule::new(triple);
            assert_eq!(define_fix_function(&mut module), defined);
            assert_eq!(module.to_ir().contains("perry_word_fix"), defined);
        }
    }
}

/// A callable worker numbers its site globals from zero; the merge renames
/// them, and the list of word fields with them.
#[test]
fn a_workers_word_field_keeps_its_global_through_the_merge() {
    let mut names = crate::codegen::callable_reloc::Relocations::new("m", 5, 0);
    let mut symbols = Default::default();
    names.add_site("candidate__1", &mut symbols);
    names.symbols = symbols;
    begin_module("m", plan(0, true), false);
    static_word(X).field("candidate__1", 4);
    let mut requests = take_callable_requests();
    requests.relocate(&names);
    merge_callable_requests(requests);
    let mut module = LlModule::new(TRIPLE);
    module.add_raw_global("@candidate__6 = private global [1 x i64] zeroinitializer".into());
    word_cells::finish_module(&mut module, "m");
    let ir = module.to_ir();
    assert!(ir.contains("ptr @candidate__6, i64 4"), "{ir}");
    assert!(!ir.contains("candidate__1"), "{ir}");
}

/// The questions `f` asks in module `m` of `plan`, with their answers, and
/// the IR it writes.
fn told(
    plan: &Arc<ProgramLayoutOrdinals>,
    f: impl FnOnce(&mut LlBlock),
) -> (Vec<(crate::read_log::Query, u64)>, String) {
    let log = crate::read_log::ReadLog::default();
    let scope = crate::read_log::enter(Some(log.clone()));
    begin_module("m", plan.clone(), false);
    let mut module = LlModule::new(TRIPLE);
    let func = module.define_function("site", I32, vec![]);
    func.create_block("entry");
    f(func.block_mut(0).unwrap());
    drop(scope);
    (log.reads(), module.to_ir())
}

fn changed(
    reads: &[(crate::read_log::Query, u64)],
    plan: Arc<ProgramLayoutOrdinals>,
) -> Option<&crate::read_log::Query> {
    let opts = crate::CompileOptions {
        program_layout_ordinals: plan,
        ..Default::default()
    };
    crate::read_log::changed_read(reads, &opts, &Default::default())
}

type Site<'a> = &'a dyn Fn(&mut LlBlock);

#[test]
fn a_moved_word_is_another_answer_only_where_its_number_is_used() {
    use crate::read_log::Query;
    // Loads, a phi over cells, a descriptor's word: names only.
    let names = |blk: &mut LlBlock| {
        let (x, y) = (static_word(X), static_word(Y));
        blk.icmp_eq(I64, "%header", &x.packed(7));
        StaticWord::phi(blk, &[(x, "a"), (y, "b")]);
        for word in family_rows("family") {
            blk.icmp_eq(I32, "%word", &word.signed());
        }
        descriptor_template_word("family");
    };
    let (reads, ir) = told(&plan(0, true), names);
    assert_eq!(changed(&reads, plan(0, true)), None);
    assert_eq!(changed(&reads, plan(3, true)), None);
    assert_eq!(ir, told(&plan(3, true), names).1);
    let (default, ir) = told(&plan(0, false), names);
    assert_eq!(changed(&default, plan(0, false)), None);
    assert!(changed(&default, plan(3, false)).is_some());
    assert_ne!(ir, told(&plan(3, false), names).1);
    // An entry of one mode is none of the other.
    assert!(changed(&reads, plan(0, false)).is_some());
    assert!(changed(&default, plan(0, true)).is_some());

    let cell = || Query::CellNumber(format!("perry_layout_word_{X}"));
    // A phi beside a register takes the number.
    let phi = |blk: &mut LlBlock| {
        let x = static_word(X).signed();
        blk.phi(I32, &[(&x, "a"), ("%loaded", "b")]);
    };
    // The bounds of the class family rows are numbers in every mode.
    let bounds = |blk: &mut LlBlock| {
        let (first, count) = family_block();
        blk.sub(I32, &first.to_string(), &count.to_string());
    };
    let uses: [(Site<'_>, Query); 2] = [(&phi, cell()), (&bounds, Query::FamilyBlock)];
    for (site, query) in uses {
        let (mut reads, ir) = told(&plan(0, true), site);
        assert_eq!(changed(&reads, plan(0, true)), None);
        assert_ne!(ir, told(&plan(3, true), site).1, "{query:?}");
        assert_eq!(changed(&reads, plan(3, true)), Some(&query));
        // Only that question tells the two programs apart.
        reads.retain(|(asked, _)| *asked != query);
        assert_eq!(changed(&reads, plan(3, true)), None, "{query:?}");
    }
    // A comparison with a number uses the number too.
    let (compared, _) = told(&plan(0, true), |_| {
        WordOperand::parse("5").unwrap().is(static_word(X));
    });
    assert_eq!(changed(&compared, plan(3, true)), Some(&cell()));
}

#[test]
fn words_sorted_by_number_are_an_answer_about_their_order() {
    use crate::read_log::Query;
    let base = plan(0, true);
    let guards = |blk: &mut LlBlock| {
        let mut words = [static_word(Y), static_word(X)];
        sort_by_number(&mut words, |word| *word);
        for word in words {
            blk.icmp_eq(I32, "%word", &word.signed());
        }
    };
    let (mut reads, ir) = told(&base, guards);
    assert_eq!(changed(&reads, plan(3, true)), None, "moved, in one order");
    assert_eq!(ir, told(&plan(3, true), guards).1);
    let mut swapped = (*base).clone();
    let at = |id| {
        let of = |e: &OrdinalEntry| e.requested_shape_id == id;
        base.entries.iter().position(of).unwrap()
    };
    let (x, y) = (at(X), at(Y));
    swapped.entries[x].ordinal = base.entries[y].ordinal;
    swapped.entries[y].ordinal = base.entries[x].ordinal;
    let swapped = Arc::new(swapped);
    assert_ne!(ir, told(&swapped, guards).1);
    assert!(matches!(
        changed(&reads, swapped.clone()),
        Some(Query::CellOrder(_))
    ));
    reads.retain(|(asked, _)| !matches!(asked, Query::CellOrder(_)));
    assert_eq!(changed(&reads, swapped), None);
}

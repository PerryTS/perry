use super::*;

#[test]
fn callable_workers_preserve_fixed_generator_controls() {
    let mut source = String::new();
    for i in 0..16 {
        source.push_str(&format!("const pad{i} = (x: any) => x;\n"));
    }
    source.push_str("const gen = function* () { yield 1; yield 2; };\n");
    for i in 16..63 {
        source.push_str(&format!("const pad{i} = (x: any) => x;\n"));
    }
    source.push_str("console.log(gen().next().value);\n");
    let ast = perry_parser::parse_typescript(&source, "generator-workers.ts").unwrap();
    let mut hir =
        perry_hir::lower_module(&ast, "generator-workers", "generator-workers.ts").unwrap();
    perry_transform::transform_generators_without_private_frames(&mut hir);
    // Four workers split 65 closures into chunks of 17. The wrapper is the
    // last closure in the first chunk; its resume body starts the next one.
    assert_eq!(
        perry_hir::emitted_closures::emitted_closures(&hir).len(),
        65
    );
    let compile = |jobs| {
        with_jobs(jobs, || {
            crate::compile_module(
                &hir,
                crate::CompileOptions {
                    emit_ir_only: true,
                    ..Default::default()
                },
            )
            .unwrap()
        })
    };
    let serial = compile(1);
    assert!(String::from_utf8_lossy(&serial).contains("fptosi double"));
    assert_same(&serial, &compile(4));
    assert_same(&serial, &compile(3));
}

fn module() -> perry_hir::Module {
    let mut source =
        String::from("const shared = 'shared'; const proto = { method() { return 'ok'; } };\n");
    for i in 0..72 {
        source.push_str(&format!(
            "function fn{i}(x: any) {{ return [x.name, 'shared', 'str{i}', '\\ud800']; }}\n\
             const cb{i} = (x: any) => {{ const obj = {{name: 'str{i}', method() {{ return shared; }} }}; \
             const a = [x, obj]; a.push(obj); return [x.name, obj.method(), a[0], /ok/.test('ok'), '\\ud800']; }};\n"
        ));
    }
    for i in 0..72 {
        source.push_str(&format!(
            "class C{i} {{ value: number; constructor(x: number) {{ this.value = x; }} \
             get doubled() {{ return this.value * 2; }} \
             set doubled(x: number) {{ this.value = x / 2; }} \
             method(x: any) {{ return x.name + this.value; }} \
             static tag() {{ return 'shared'; }} }}\n"
        ));
    }
    // A site global of its own in every callback: a declared accessor global.
    for i in 0..72 {
        source.push_str(&format!("const now{i} = () => [performance, {i}];\n"));
    }
    source.push_str("console.log(fn0(cb0), new C0(1).method({ name: 'ok' }));");
    let parsed = perry_parser::parse_typescript(&source, "callable-workers.ts").unwrap();
    perry_hir::lower_module(&parsed, "callable-workers", "callable-workers.ts").unwrap()
}

#[test]
fn callable_workers_preserve_serial_ir() {
    let compile = |jobs| {
        with_jobs(jobs, || {
            crate::compile_module(
                &module(),
                crate::CompileOptions {
                    emit_ir_only: true,
                    ..Default::default()
                },
            )
            .unwrap()
        })
    };
    let serial = compile(1);
    let parallel = compile(4);
    assert_same(&serial, &parallel);
    assert_same(&parallel, &compile(3));
    let text = String::from_utf8(serial).unwrap();
    assert!(
        text.matches("define ").count() > 140,
        "callables must be live"
    );
    assert!(
        text.contains("perry_regexp_site_"),
        "site relocation must be live"
    );
    assert!(text.contains(".str."), "literal relocation must be live");
    // Whatever a site global's family is, each worker numbers it from zero:
    // the merge must leave one definition per name.
    let mut defined = std::collections::HashSet::new();
    for name in text
        .lines()
        .filter_map(|line| line.strip_prefix('@')?.split_once(" = "))
        .map(|(name, _)| name)
    {
        assert!(defined.insert(name), "@{name} is defined twice");
    }
    assert!(
        defined
            .iter()
            .filter(|n| n.starts_with("perry_gacc_site_"))
            .count()
            >= 72,
        "the accessor-global sites must be live"
    );
    assert!(!text.contains("__perry_callable_site_"));
}

/// Dead-body removal reads the module's body classifications while each
/// body is lowered. A worker must see them too: whether a module lowers in
/// parallel depends on the free CPU slots at that moment, so without them
/// the same compile emits an inactive body as a trap or in full.
#[test]
fn callable_workers_keep_dead_body_removal() {
    struct Restore;
    impl Drop for Restore {
        fn drop(&mut self) {
            crate::verify_facts::DCE_FOR_TESTS.with(|d| d.set(false));
        }
    }
    crate::verify_facts::DCE_FOR_TESTS.with(|d| d.set(true));
    let _restore = Restore;
    let hir = module();
    let bodies: std::collections::BTreeMap<(u32, String), bool> = hir
        .functions
        .iter()
        .enumerate()
        .map(|(i, f)| ((f.id, String::new()), i % 2 == 0))
        .collect();
    let compile = |jobs| {
        with_jobs(jobs, || {
            crate::compile_module(
                &hir,
                crate::CompileOptions {
                    emit_ir_only: true,
                    program_facts: crate::codegen::ProgramFactsView {
                        verification_bodies: Some(std::sync::Arc::new(bodies.clone())),
                        ..Default::default()
                    },
                    ..Default::default()
                },
            )
            .unwrap()
        })
    };
    let serial = compile(1);
    assert!(
        String::from_utf8_lossy(&serial).contains("llvm.trap"),
        "an inactive body must trap"
    );
    assert_same(&serial, &compile(4));
    assert_same(&serial, &compile(3));
}

/// A constructor's `this[key] = v` store reads the module's constructor-layout
/// plans while its body is lowered. A worker must see them too, or it emits
/// the generic store where the serial loop emits the family store.
#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn callable_workers_keep_constructor_layout_stores() {
    let mut source = String::from(
        "const a = Symbol('a'), b = Symbol('b');\n\
         const F = function (this: any, n: any) { this.x = n; this[a] = n; this[b] = 'q'; this.z = 1; };\n\
         function mk(k: symbol) { return function H(this: any) { this.first = 1; this[k] = 2; this.last = 3; }; }\n",
    );
    for i in 0..72 {
        source.push_str(&format!(
            "const pc{i} = function (x: any) {{ return '' + x + '{i}'; }};\n"
        ));
    }
    source.push_str("console.log(new (F as any)(1)[a], new (mk(b) as any)()[b], pc0(0));");
    let parsed = perry_parser::parse_typescript(&source, "callable-plans.ts").unwrap();
    let hir = perry_hir::lower_module(&parsed, "callable-plans", "callable-plans.ts").unwrap();
    let compile = |jobs| {
        with_jobs(jobs, || {
            crate::compile_module(
                &hir,
                crate::CompileOptions {
                    emit_ir_only: true,
                    ..Default::default()
                },
            )
            .unwrap()
        })
    };
    let serial = compile(1);
    assert!(
        String::from_utf8_lossy(&serial).contains("call double @perry_function_family_symbol_set"),
        "the family store must be live"
    );
    assert_same(&serial, &compile(4));
    assert_same(&serial, &compile(3));
}

#[test]
fn owned_function_roundtrip_keeps_builder_state() {
    let mut module = LlModule::new("x86_64-unknown-linux-gnu");
    let f = module.define_function("worker", crate::types::DOUBLE, vec![]);
    let address = f.alloca_entry(crate::types::DOUBLE);
    let block = f.create_block("entry");
    block.store(crate::types::DOUBLE, "4.0", &address);
    let value = block.load(crate::types::DOUBLE, &address);
    block.ret(crate::types::DOUBLE, &value);
    let before = module.to_ir();
    let input = module.callable_input();
    let output = std::thread::spawn(move || {
        // Constructed on this worker; only owned fields are returned.
        let mut local = input.module();
        let f = local.define_function("worker", crate::types::DOUBLE, vec![]);
        let address = f.alloca_entry(crate::types::DOUBLE);
        let block = f.create_block("entry");
        block.store(crate::types::DOUBLE, "4.0", &address);
        let value = block.load(crate::types::DOUBLE, &address);
        block.ret(crate::types::DOUBLE, &value);
        local.into_callable_output()
    })
    .join()
    .unwrap();
    let mut restored = LlModule::new("x86_64-unknown-linux-gnu");
    restored.merge_callable(output, &restored.callable_input(), Default::default());
    assert_eq!(before, restored.to_ir());
}

#[test]
fn callable_lowering_uses_multiple_owned_workers() {
    let owners = std::sync::Mutex::new(std::collections::HashSet::new());
    let mut module = LlModule::new("x86_64-unknown-linux-gnu");
    let mut strings = StringPool::new();
    let items: Vec<u32> = (0..72).collect();
    with_jobs(4, || {
        lower(
            &mut module,
            &mut strings,
            &items,
            true,
            |module, strings, id| {
                owners.lock().unwrap().insert(std::thread::current().id());
                let index = strings.intern(&format!("literal{}", id % 7));
                let global = strings.entry(index).handle_global.clone();
                let f = module.define_function(format!("f{id}"), crate::types::DOUBLE, vec![]);
                let block = f.create_block("entry");
                let value = block.load(crate::types::DOUBLE, &format!("@{global}"));
                block.ret(crate::types::DOUBLE, &value);
                Ok(())
            },
            |_| {},
        )
    })
    .unwrap();
    assert_eq!(
        owners.into_inner().unwrap().len(),
        4,
        "parallel path must be live"
    );
    assert_eq!(module.function_count(), 72);
    assert_eq!(
        strings.len(),
        7,
        "group-local literals must coalesce in serial order"
    );
    let ir = module.to_ir();
    assert!(ir.contains("define double @f71"));
}

#[test]
fn a_failed_worker_still_hands_over_its_unknown_ui_calls() {
    crate::unknown_ui_calls::begin_module();
    let mut module = LlModule::new("x86_64-unknown-linux-gnu");
    let mut strings = StringPool::new();
    let items: Vec<u32> = (0..72).collect();
    let err = with_jobs(4, || {
        lower(
            &mut module,
            &mut strings,
            &items,
            true,
            |_, _, id| match id {
                0 => {
                    crate::unknown_ui_calls::record("failedWorkerCall", 0);
                    anyhow::bail!("argument failed")
                }
                71 => {
                    crate::unknown_ui_calls::record("lastWorkerCall", 0);
                    Ok(())
                }
                _ => Ok(()),
            },
            |_| {},
        )
    })
    .unwrap_err();
    assert_eq!(err.to_string(), "argument failed");
    let msg = crate::unknown_ui_calls::finish_module()
        .unwrap_err()
        .to_string();
    assert!(msg.contains("'failedWorkerCall'"), "{msg}");
    assert!(msg.contains("'lastWorkerCall'"), "{msg}");
}

fn assert_same(expected: &[u8], actual: &[u8]) {
    if expected == actual {
        return;
    }
    let a = String::from_utf8_lossy(expected);
    let b = String::from_utf8_lossy(actual);
    for (i, (x, y)) in a.lines().zip(b.lines()).enumerate() {
        assert_eq!(x, y, "first IR difference at line {}", i + 1);
    }
    panic!("IR length differs: {} vs {}", expected.len(), actual.len());
}

#[test]
fn callable_preinline_budget_uses_serial_symbol_lengths() {
    use crate::codegen::callable_reloc::Relocations;
    use crate::types::DOUBLE;
    for (suffix, admitted) in [("1", true), ("1000000", false)] {
        let mut f = crate::function::LlFunction::new("edge", DOUBLE, vec![]);
        let b = f.create_block("entry");
        let value = b.load(DOUBLE, "@m_.str.1.handle");
        let base = f.estimated_ir_bytes();
        let padding = 16 * 1024 - base - 3;
        let b = f.block_mut(0).unwrap();
        b.emit_raw(format!(";{}", "x".repeat(padding - 1)));
        b.ret(DOUBLE, &value);
        // Include the return's contribution in the exact boundary adjustment.
        let excess = f.estimated_ir_bytes() - 16 * 1024;
        let b = f.block_mut(0).unwrap();
        let crate::inst::LlInst::Raw(comment) = &mut b.insts_mut()[1] else {
            panic!("padding")
        };
        comment.truncate(comment.len() - excess);
        assert_eq!(f.estimated_ir_bytes(), 16 * 1024);
        f.defer_self_preinline(usize::MAX);
        f.name = "edge$generic".into();
        let mut reloc = Relocations::new("m", 0, 0, 0);
        reloc
            .symbols
            .insert("m_.str.1.handle".into(), format!("m_.str.{suffix}.handle"));
        f.relocate_callable(&reloc);
        f.resolve_callable_preinline(|_| None);
        assert_eq!(f.pre_statepoint_inline, admitted);
    }
}

#[test]
fn callable_workers_release_analysis_options_before_emission() {
    let hir = module();
    let mut opts = crate::CompileOptions {
        emit_ir_only: true,
        ..Default::default()
    };
    super::super::ensure_layout_plan(&hir, &mut opts).unwrap();
    let layouts = std::sync::Arc::clone(&opts.program_layouts);
    let lowered = with_jobs(4, || super::super::lower_module(&hir, opts, None))
        .unwrap()
        .unwrap();
    assert_eq!(
        std::sync::Arc::strong_count(&layouts),
        1,
        "worker transport must release the lowering-options graph before LLVM emission"
    );
    drop(lowered);
}

#[cfg(feature = "llvm-inprocess")]
#[test]
fn callable_workers_preserve_object_bytes() {
    let hir = module();
    let compile = |jobs| {
        with_jobs(jobs, || {
            crate::compile_module(
                &hir,
                crate::CompileOptions {
                    emit_ir_only: false,
                    ..Default::default()
                },
            )
            .unwrap()
        })
    };
    let serial = compile(1);
    assert!(!serial.is_empty());
    for jobs in [3, 4] {
        let parallel = compile(jobs);
        assert_eq!(serial.len(), parallel.len(), "object length jobs={jobs}");
        let difference = serial.iter().zip(&parallel).position(|(a, b)| a != b);
        assert!(
            difference.is_none(),
            "object bytes differ jobs={jobs} at {difference:?}"
        );
    }
}

/// Whether an ordinary method joins the closed-target inliner is decided by
/// its lowered size against a fixed budget. A worker lowers with its own
/// literal numbering, so the size it sees is not the serial one: the decision
/// waits until the body carries its module names. Seventy classes come before
/// `K` and intern a thousand literals, so `K.m`'s literal symbols are longer
/// in the serial numbering than in its worker's; at the boundary of the
/// budget the two decisions differ unless the worker defers (#12693).
#[test]
fn callable_workers_preserve_closed_target_admission() {
    let source = |statements: usize| {
        let mut s = String::new();
        for c in 0..70 {
            let strings: Vec<String> = (0..15).map(|i| format!("'c{c}s{i}'")).collect();
            s.push_str(&format!(
                "class C{c} {{ m() {{ return [{}]; }} }}\n",
                strings.join(", ")
            ));
        }
        s.push_str("class K { m() { let x = '';\n");
        for j in 0..statements {
            s.push_str(&format!("x = 'k{j}';\n"));
        }
        s.push_str("return x; } }\nconsole.log(new K().m(), new C0().m());\n");
        let ast = perry_parser::parse_typescript(&s, "closed-target.ts").unwrap();
        perry_hir::lower_module(&ast, "closed-target", "closed-target.ts").unwrap()
    };
    let admitted = |hir: &perry_hir::Module, jobs| {
        let mut opts = crate::CompileOptions {
            emit_ir_only: true,
            ..Default::default()
        };
        super::super::ensure_layout_plan(hir, &mut opts).unwrap();
        let mut lowered = with_jobs(jobs, || super::super::lower_module(hir, opts, None))
            .unwrap()
            .unwrap();
        let llmod = &mut lowered.llmod;
        (0..llmod.function_count())
            .find_map(|i| {
                let f = llmod.function_mut(i)?;
                f.name
                    .ends_with("__K__m")
                    .then_some(f.closed_target_preinline)
            })
            .expect("K.m is lowered")
    };
    // The largest body the serial path admits.
    let (mut lo, mut hi) = (20, 2000);
    assert!(admitted(&source(lo), 1) && !admitted(&source(hi), 1));
    while hi - lo > 1 {
        let mid = (lo + hi) / 2;
        if admitted(&source(mid), 1) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    for statements in [lo, hi] {
        let hir = source(statements);
        assert_eq!(
            admitted(&hir, 4),
            admitted(&hir, 1),
            "closed-target admission of a {statements}-statement K.m"
        );
    }
}

/// A deferred admission resolves to the flags the serial path sets at the same
/// site. A body admitted for itself is a guarded body and stays under the
/// physical-site growth bound (`preinline_growth`). A wrapper sized by the
/// body it enters is not, and the serial path never marks it guarded. A worker
/// that marks it anyway exposes it to that bound, and the bound then removes
/// an admission the serial compile keeps (#12693).
#[test]
fn deferred_preinline_marks_guarded_bodies_as_the_serial_path_does() {
    use crate::types::DOUBLE;
    let small = |_: &str| Some(64);
    let mut wrapper = crate::function::LlFunction::new("wrapper", DOUBLE, vec![]);
    wrapper.defer_body_preinline(1, "wrapper$idx".into());
    wrapper.resolve_callable_preinline(small);
    assert!(wrapper.pre_statepoint_inline);
    assert!(
        !wrapper.guarded_preinline,
        "a wrapper is not a guarded body"
    );
    let mut body = crate::function::LlFunction::new("body", DOUBLE, vec![]);
    body.create_block("entry").ret(DOUBLE, "0.0");
    body.defer_self_preinline(1);
    body.resolve_callable_preinline(small);
    assert!(body.pre_statepoint_inline && body.guarded_preinline);
}

/// The guarded index wrapper is admitted on the size of the body its guard
/// calls: the clone's raw-i32 body when there is one, which can be far larger
/// than the clone's boxed shim. A worker must size the same body (#12693).
#[test]
fn callable_workers_size_index_wrappers_by_the_raw_body() {
    let mut source = String::new();
    for c in 0..70 {
        source.push_str(&format!("class P{c} {{ m() {{ return {c}; }} }}\n"));
    }
    // Few statements, so only the IR size decides; the raw body is far over
    // the budget, the boxed shim far under it.
    let terms: Vec<String> = (0..2000).map(|k| format!("v + {k}")).collect();
    source.push_str(&format!(
        "class K {{ a: number[] = []; set(i: number, v: number) {{ \
         this.a[i] = v; return [this.a[i], {}]; }} }}\n",
        terms.join(", ")
    ));
    source.push_str("const k = new K(); k.a.push(1); console.log(k.set(0, 2), new P0().m());\n");
    let ast = perry_parser::parse_typescript(&source, "index-wrapper.ts").unwrap();
    let hir = perry_hir::lower_module(&ast, "index-wrapper", "index-wrapper.ts").unwrap();
    let compile = |jobs| {
        with_jobs(jobs, || {
            crate::compile_module(
                &hir,
                crate::CompileOptions {
                    emit_ir_only: true,
                    ..Default::default()
                },
            )
            .unwrap()
        })
    };
    let serial = compile(1);
    let text = String::from_utf8_lossy(&serial);
    assert!(
        text.contains("__K__set$idx_u31"),
        "index wrapper must be live"
    );
    assert_same(&serial, &compile(4));
}

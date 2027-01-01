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
    // The calling thread lowers up to the wrapper and a helper starts with
    // its resume body, or the other way round, wherever the two meet.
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
    for helped in 44..=52 {
        assert_same(&serial, &with_helped(helped, || compile(4)));
    }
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
        "site globals must be live"
    );
    assert!(text.contains(".str."), "literal relocation must be live");
    // Whatever a site global's family is, it has one definition per name.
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
}

/// The bodies of a module's text, by symbol.
fn bodies(ir: &[u8]) -> std::collections::BTreeMap<String, String> {
    let text = std::str::from_utf8(ir).unwrap();
    let mut bodies = std::collections::BTreeMap::new();
    let mut open: Option<(String, String)> = None;
    for line in text.lines() {
        if line.starts_with("define ") {
            let name = line.split_once('@').unwrap().1;
            open = Some((name.split('(').next().unwrap().into(), String::new()));
        }
        if let Some((_, body)) = &mut open {
            body.push_str(line);
            body.push('\n');
        }
        if line == "}" {
            let (name, body) = open.take().expect("a body is open");
            assert!(bodies.insert(name, body).is_none());
        }
    }
    bodies
}

/// One more local or one more property read in ONE function leaves the text of
/// every other function alone, whoever lowers it.
#[test]
fn an_edit_changes_the_text_of_its_own_function_only() {
    let source = |edit: &str| {
        let mut source = String::new();
        for i in 0..72 {
            let edit = if i == 30 { edit } else { "" };
            source.push_str(&format!(
                "function fn{i}(x: any, y: any) {{ {edit} const o = {{ name: y }}; \
                 const cb = (z: any, w: any) => [z.name, w, x, /ok/.test(w), z[w]]; \
                 x.name = y; return [x.name, x[y], cb(o, x), performance]; }}\n"
            ));
        }
        source.push_str("console.log(");
        for i in 0..72 {
            source.push_str(&format!("fn{i}({{ name: 1 }}, 'name'), "));
        }
        source.push_str("0);\n");
        source
    };
    let compile = |edit: &str, jobs| {
        let ast = perry_parser::parse_typescript(&source(edit), "one-edit.ts").unwrap();
        let hir = perry_hir::lower_module(&ast, "one-edit", "one-edit.ts").unwrap();
        let ir = with_jobs(jobs, || {
            crate::compile_module(
                &hir,
                crate::CompileOptions {
                    emit_ir_only: true,
                    ..Default::default()
                },
            )
            .unwrap()
        });
        bodies(&ir)
    };
    for jobs in [1, 4] {
        let before = compile("", jobs);
        for edit in ["const added = y; if (added === 1) return added;", "x.name;"] {
            let after = compile(edit, jobs);
            assert!(
                before.keys().eq(after.keys()),
                "{edit}: no function is added or renamed"
            );
            let changed: Vec<_> = before
                .iter()
                .filter(|(name, body)| after[*name] != **body)
                .map(|(name, _)| name.as_str())
                .collect();
            assert!(!changed.is_empty(), "{edit}: the edited function changes");
            assert!(
                changed.iter().all(|name| name.contains("__fn30")),
                "{edit}, {jobs} jobs: {changed:?}"
            );
        }
    }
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

/// Wait until `ready`, at most half a minute.
fn wait_until(ready: impl Fn() -> bool) {
    let started = std::time::Instant::now();
    while !ready() && started.elapsed().as_secs() < 30 {
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

#[test]
fn callable_lowering_uses_multiple_owned_workers() {
    let owners = std::sync::Mutex::new(std::collections::HashSet::new());
    let mut module = LlModule::new("x86_64-unknown-linux-gnu");
    let mut strings = StringPool::new();
    let items: Vec<u32> = (0..72).collect();
    let lower_item = |module: &mut LlModule, strings: &mut StringPool, id: &u32| {
        owners.lock().unwrap().insert(std::thread::current().id());
        // The calling thread is one of the four.
        wait_until(|| owners.lock().unwrap().len() == 4);
        let index = strings.intern(&format!("literal{}", id % 7));
        let global = strings.entry(index).handle_global.clone();
        let f = module.define_function(format!("f{id}"), crate::types::DOUBLE, vec![]);
        let block = f.create_block("entry");
        let value = block.load(crate::types::DOUBLE, &format!("@{global}"));
        block.ret(crate::types::DOUBLE, &value);
        Ok(())
    };
    // The first two helpers take 18 and 13 items and leave the rest to the
    // third and the calling thread.
    with_jobs(4, || {
        with_helped(24, || {
            lower(&mut module, &mut strings, &items, true, lower_item, |_| {})
        })
    })
    .unwrap();
    assert_eq!(
        owners.lock().unwrap().len(),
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
    let at = |id: u32| ir.find(&format!("define double @f{id}(")).expect("body");
    assert!((1..72).all(|id| at(id - 1) < at(id)), "source order");
}

/// The module's IR does not depend on where the calling thread and the
/// helpers meet, nor on how many helpers there are.
#[test]
fn callable_workers_preserve_serial_ir_wherever_they_meet() {
    let hir = module();
    let compile = |jobs, helped| {
        with_jobs(jobs, || {
            with_helped(helped, || {
                crate::compile_module(
                    &hir,
                    crate::CompileOptions {
                        emit_ir_only: true,
                        ..Default::default()
                    },
                )
                .unwrap()
            })
        })
    };
    let serial = compile(1, 0);
    for jobs in [2, 4, 8] {
        for helped in [0, 1, 20, 50, usize::MAX] {
            assert_same(&serial, &compile(jobs, helped));
        }
    }
}

/// A module that starts while every CPU slot is taken gets a helper when one
/// becomes free, and never more threads than slots.
#[test]
fn a_helper_joins_when_a_slot_becomes_free() {
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    let budget = std::sync::Arc::new(crate::workers::CodegenBudget::new(2, 8 << 30));
    let _own = budget.acquire(1 << 20);
    let other = std::sync::Mutex::new(Some(budget.acquire(1 << 20)));
    let owners = std::sync::Mutex::new(std::collections::HashSet::new());
    let (running, most) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let caller = std::thread::current().id();
    let items: Vec<u32> = (0..256).collect();
    let mut module = LlModule::new("x86_64-unknown-linux-gnu");
    let mut strings = StringPool::new();
    crate::workers::with_budget(&budget, 1 << 20, || {
        with_jobs(8, || {
            with_helped(0, || {
                lower(
                    &mut module,
                    &mut strings,
                    &items,
                    true,
                    |_, _, id| {
                        most.fetch_max(running.fetch_add(1, SeqCst) + 1, SeqCst);
                        owners.lock().unwrap().insert(std::thread::current().id());
                        if *id == 10 {
                            assert_eq!(owners.lock().unwrap().len(), 1, "no slot is free yet");
                            drop(other.lock().unwrap().take());
                        }
                        if *id == 11 && std::thread::current().id() == caller {
                            wait_until(|| owners.lock().unwrap().len() == 2);
                        }
                        running.fetch_sub(1, SeqCst);
                        Ok(())
                    },
                    |_| {},
                )
            })
        })
    })
    .unwrap();
    assert_eq!(owners.lock().unwrap().len(), 2, "a helper joined");
    assert!(most.load(SeqCst) <= 2, "one thread per slot");
}

/// The module's error is the first one in the order of the items, with the
/// unknown perry/ui calls up to it, whoever lowered them: what the serial
/// loop reports.
#[test]
fn a_failed_helper_reports_what_the_serial_loop_does() {
    let report = |jobs| {
        crate::unknown_ui_calls::begin_module();
        let mut module = LlModule::new("x86_64-unknown-linux-gnu");
        let mut strings = StringPool::new();
        let items: Vec<u32> = (0..72).collect();
        let err = with_jobs(jobs, || {
            lower(
                &mut module,
                &mut strings,
                &items,
                true,
                |_, _, id| match id {
                    3 | 40 | 71 => {
                        crate::unknown_ui_calls::record(&format!("call{id}"), 0);
                        anyhow::ensure!(*id != 71, "last argument failed");
                        Ok(())
                    }
                    41 => anyhow::bail!("argument failed"),
                    _ => Ok(()),
                },
                |_| {},
            )
        })
        .unwrap_err();
        let calls = crate::unknown_ui_calls::finish_module().unwrap_err();
        (err.to_string(), calls.to_string())
    };
    let serial = report(1);
    assert_eq!(serial.0, "argument failed");
    assert!(serial.1.contains("'call3'") && serial.1.contains("'call40'"));
    assert!(!serial.1.contains("'call71'"));
    assert_eq!(report(4), serial);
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
        let mut reloc = Relocations::new(0, 0);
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

fn lowered(source: &str) -> perry_hir::Module {
    let ast = perry_parser::parse_typescript(source, "once.ts").unwrap();
    perry_hir::lower_module(&ast, "once", "once.ts").unwrap()
}

fn ir_text(hir: &perry_hir::Module) -> Vec<u8> {
    let options = crate::CompileOptions {
        emit_ir_only: true,
        ..Default::default()
    };
    crate::compile_module(hir, options).unwrap()
}

/// The bodies marked as run once, `main` aside.
fn run_once_closures(ir: &[u8]) -> usize {
    String::from_utf8_lossy(ir)
        .lines()
        .filter(|l| l.starts_with("define ") && l.contains("perry_closure_"))
        .filter(|l| l.contains("\"perry-runs-once\""))
        .count()
}

/// A worker knows which functions run once.
#[test]
fn callable_workers_lower_run_once_functions_as_the_serial_path_does() {
    let mut source = String::new();
    for i in 0..72 {
        source.push_str(&format!("const pad{i} = (x: any) => x;\n"));
    }
    source.push_str(
        "const r = (() => { const o: any = { n: 1, l: [1] }; \
         const p: any = [o.n, o.l.length]; return p[0] + o.n; })();\nconsole.log(r);\n",
    );
    let hir = lowered(&source);
    let serial = with_jobs(1, || ir_text(&hir));
    assert_eq!(run_once_closures(&serial), 1);
    assert_same(&serial, &with_jobs(4, || ir_text(&hir)));
}

/// Straight code of a function called in place is small. A loop in it keeps its
/// fast paths, and LLVM optimizes the function.
#[test]
fn a_function_called_in_place_is_small_until_it_loops() {
    let ir = |body: &str| {
        let source = format!(
            "const o: any = {{ n: 1, l: [1, 2] }};\n\
             const r = (() => {{ let t: any = 0; {body} return t; }})();\nconsole.log(r);\n"
        );
        ir_text(&lowered(&source))
    };
    let (once, looped) = (ir("t += o.n;"), ir("for (let i = 0; i < 9; i++) t += o.n;"));
    let fast = |ir: &[u8]| {
        let text = String::from_utf8_lossy(ir);
        let body = text.split("define ").find(|f| {
            f.lines()
                .next()
                .is_some_and(|l| l.contains("perry_closure_") && !l.contains("$call_entry"))
        });
        body.expect("the closure").contains("guarded_add.")
    };
    assert_eq!((run_once_closures(&once), fast(&once)), (1, false));
    assert_eq!((run_once_closures(&looped), fast(&looped)), (0, true));
}

/// The inliner copies a function literal with its id, so one body can serve a
/// top-level statement and a loop.
#[test]
fn a_literal_that_the_inliner_copied_does_not_run_once() {
    let mut hir = lowered(
        "const o: any = { n: 1, l: [1, 2] };\n\
         function work() { return (() => { const p: any = [o.n, o.l.length]; \
         const q: any = p[0] + o.n; return q + o.l[1]; })(); }\n\
         const first = work();\nlet t = 0;\n\
         for (let i = 0; i < 1e7; i++) t += work();\nconsole.log(first, t);\n",
    );
    perry_transform::inline_functions(
        &mut hir,
        &Default::default(),
        &Default::default(),
        &Default::default(),
    );
    assert_eq!(run_once_closures(&ir_text(&hir)), 0);
}

//! The closure-convention entries of class methods: the code a class's own
//! function objects run (`<body>__clo` for a static method, `<method>__eclo`
//! for an instance method on the prototype). Split out of `string_pool.rs`,
//! whose class-registration loop emits them, for the file-size gate.

use super::InitChunker;
use crate::types::{DOUBLE, I32, I64, PTR};

/// A ClassBody static method's closure-convention entry (`<body>__clo`).
pub(super) struct StaticMethodEntry {
    pub(super) cid: u32,
    pub(super) llvm_name: String,
    pub(super) param_count: u32,
    pub(super) spec_length: u32,
    pub(super) has_user_rest: bool,
    pub(super) has_synth_args: bool,
    /// The class is a per-evaluation template: each evaluation's function
    /// object for this method is at home in that evaluation's class object.
    pub(super) home: bool,
    /// The body reads captured variables from hidden fields of its receiver.
    pub(super) instance_captures: bool,
    /// Those are all it reads of its evaluation.
    pub(super) captures_only: bool,
    pub(super) generator_owner: bool,
    /// The method's intrinsic prototype (the shared predicate's).
    pub(super) kind: perry_hir::fn_proto::FnProtoKind,
}

/// Define `<body>__clo(callee, this, args...)`, the code of a ClassBody static
/// method's own function object: the call's `this` (the JS body ABI's receiver
/// parameter) becomes the body's `this` (enter), the body runs, leave drops
/// what enter set up. Arity, rest bundling, length and strictness are facts of
/// the entry's own `JsFunctionInfo`, as for any function body (the caller
/// registers the name against the code). Returns `(@<body>__clo,
/// @<body>__clo$info)`: the code and the info a function object allocates
/// from.
pub(super) fn emit_static_method_entry(
    chunker: &mut InitChunker<'_>,
    e: &StaticMethodEntry,
) -> (String, String) {
    use crate::fn_info::RestKind;
    let entry_name = format!("{}__clo", e.llvm_name);
    let _fallback = crate::fallback_diag::emission(
        &entry_name,
        "lexical home",
        "static method entry",
        "static method entry requires selecting/restoring its lexical class and this binding",
        "class identity, lexical home and static this binding",
        &[],
    );
    {
        let n = e.param_count as usize;
        let mut params: Vec<(crate::types::LlvmType, String)> =
            vec![(I64, "%callee".to_string()), (I64, "%this".to_string())];
        params.extend((0..n).map(|i| (DOUBLE, format!("%a{}", i))));
        let f = chunker
            .module()
            .define_function(&entry_name, DOUBLE, params);
        if e.generator_owner {
            f.enable_shadow_frame(2);
        }
        let _ = f.create_block("entry");
        let b = f.block_mut(0).unwrap();
        let roots = if e.generator_owner {
            let owner = b.alloca(I64);
            b.store(I64, "%callee", &owner);
            b.call_void("js_shadow_slot_bind", &[(I32, "0"), (PTR, &owner)]);
            let recv = b.alloca(DOUBLE);
            let this = b.bitcast_i64_to_double("%this");
            b.store(DOUBLE, &this, &recv);
            b.call_void("js_shadow_slot_bind", &[(I32, "1"), (PTR, &recv)]);
            Some((owner, recv))
        } else {
            None
        };
        if e.home {
            b.call_void(
                "js_static_method_entry_enter_home",
                &[(I32, &e.cid.to_string()), (I64, "%this"), (I64, "%callee")],
            );
        } else {
            b.call_void(
                "js_static_method_entry_enter",
                &[(I32, &e.cid.to_string()), (I64, "%this")],
            );
        }
        let arg_names: Vec<String> = (0..n).map(|i| format!("%a{}", i)).collect();
        let mut call_args: Vec<(crate::types::LlvmType, &str)> =
            arg_names.iter().map(|a| (DOUBLE, a.as_str())).collect();
        let owner_arg;
        let target = if e.generator_owner {
            let owner = b.load(I64, &roots.as_ref().unwrap().0);
            // The backing operand must outlive the call-argument borrow below.
            owner_arg = owner;
            call_args.insert(0, (I64, owner_arg.as_str()));
            crate::codegen::helpers::generator_method_owner_name(&e.llvm_name)
        } else {
            e.llvm_name.clone()
        };
        let r = b.call(DOUBLE, &target, &call_args);
        b.call_void("js_static_method_entry_leave", &[]);
        b.ret(DOUBLE, &r);
    }
    let (rest, rest_kind) = match (e.has_user_rest, e.has_synth_args) {
        (true, true) => (
            Some(e.param_count.saturating_sub(2)),
            Some(RestKind::UserAndArguments),
        ),
        (true, false) => (Some(e.param_count.saturating_sub(1)), Some(RestKind::User)),
        (false, true) => (
            Some(e.param_count.saturating_sub(1)),
            Some(RestKind::SyntheticArguments),
        ),
        (false, false) => (None, None),
    };
    chunker.module().note_fn_info(&entry_name, |f| {
        match (rest, rest_kind) {
            (Some(fixed), Some(kind)) => f.set_rest(fixed as usize, kind),
            _ => f.set_declared(e.param_count),
        }
        f.set_length(e.spec_length);
        f.set_strict();
        set_fn_proto_kind(f, e.kind);
        // A static method is a method definition: no [[Construct]] and so no
        // own `prototype` (only construct-capable bodies get that key).
        f.set_non_constructor();
    });
    let info_ref = chunker.current_block().fn_info_ref(&entry_name);
    (format!("@{}", entry_name), info_ref)
}

/// Define `<method>__eclo(callee, this, args...)`, the code of the function
/// object a class's prototype holds for an instance method: the call's `this`
/// is the body's receiver, and the body runs in the evaluation the function
/// object belongs to (its home class object, the object's one capture; a
/// declared class's object has no home and runs in its receiver's) for its
/// private names and captured environment. Arity, rest bundling, length,
/// strictness and being no constructor are facts of the entry's own
/// `JsFunctionInfo`. Returns `(@<method>__eclo, @<method>__eclo$info)`.
pub(super) fn emit_class_method_entry(
    chunker: &mut InitChunker<'_>,
    e: &StaticMethodEntry,
) -> (String, String) {
    use crate::fn_info::RestKind;
    let entry_name = format!("{}__eclo", e.llvm_name);
    let _fallback = crate::fallback_diag::emission(
        &entry_name,
        "lexical home",
        "method entry",
        "per-evaluation method entry requires selecting/restoring its lexical home and private brand",
        "per-evaluation class identity and private lexical brand",
        &[],
    );
    {
        let n = e.param_count as usize;
        let mut params: Vec<(crate::types::LlvmType, String)> =
            vec![(I64, "%callee".to_string()), (I64, "%this".to_string())];
        params.extend((0..n).map(|i| (DOUBLE, format!("%a{}", i))));
        let f = chunker
            .module()
            .define_function(&entry_name, DOUBLE, params);
        if e.generator_owner {
            f.enable_shadow_frame(2);
        }
        let _ = f.create_block("entry");
        let b = f.block_mut(0).unwrap();
        let roots = if e.generator_owner {
            let owner = b.alloca(I64);
            b.store(I64, "%callee", &owner);
            b.call_void("js_shadow_slot_bind", &[(I32, "0"), (PTR, &owner)]);
            let recv = b.alloca(DOUBLE);
            let this = b.bitcast_i64_to_double("%this");
            b.store(DOUBLE, &this, &recv);
            b.call_void("js_shadow_slot_bind", &[(I32, "1"), (PTR, &recv)]);
            Some((owner, recv))
        } else {
            None
        };
        // Declarations and fresh receiver-only bodies use the explicit
        // receiver. Home-dependent fresh bodies keep their lexical scope;
        // their function objects retain the same home capture in either case.
        let depth = e.home.then(|| {
            let cid = e.cid.to_string();
            let mut args = vec![(I32, cid.as_str()), (I64, "%this"), (I64, "%callee")];
            let enter = if e.instance_captures {
                args.push((I32, if e.captures_only { "1" } else { "0" }));
                "js_class_method_entry_enter_captures"
            } else {
                "js_class_method_entry_enter_home"
            };
            b.call(I64, enter, &args)
        });
        let this_box = if let Some((_, recv)) = &roots {
            b.load(DOUBLE, recv)
        } else {
            b.bitcast_i64_to_double("%this")
        };
        let arg_names: Vec<String> = (0..n).map(|i| format!("%a{}", i)).collect();
        let mut call_args: Vec<(crate::types::LlvmType, &str)> = vec![(DOUBLE, this_box.as_str())];
        call_args.extend(arg_names.iter().map(|a| (DOUBLE, a.as_str())));
        let owner_arg;
        let target = if e.generator_owner {
            let owner = b.load(I64, &roots.as_ref().unwrap().0);
            // The backing operand must outlive the call-argument borrow below.
            owner_arg = owner;
            call_args.insert(0, (I64, owner_arg.as_str()));
            crate::codegen::helpers::generator_method_owner_name(&e.llvm_name)
        } else {
            e.llvm_name.clone()
        };
        let r = b.call(DOUBLE, &target, &call_args);
        if let Some(depth) = depth {
            b.call_void("js_class_method_entry_leave", &[(I64, &depth)]);
        }
        b.ret(DOUBLE, &r);
    }
    let (rest, rest_kind) = match (e.has_user_rest, e.has_synth_args) {
        (true, true) => (
            Some(e.param_count.saturating_sub(2)),
            Some(RestKind::UserAndArguments),
        ),
        (true, false) => (Some(e.param_count.saturating_sub(1)), Some(RestKind::User)),
        (false, true) => (
            Some(e.param_count.saturating_sub(1)),
            Some(RestKind::SyntheticArguments),
        ),
        (false, false) => (None, None),
    };
    chunker.module().note_fn_info(&entry_name, |f| {
        match (rest, rest_kind) {
            (Some(fixed), Some(kind)) => f.set_rest(fixed as usize, kind),
            _ => f.set_declared(e.param_count),
        }
        f.set_length(e.spec_length);
        f.set_strict();
        set_fn_proto_kind(f, e.kind);
        f.set_non_constructor();
    });
    let info_ref = chunker.current_block().fn_info_ref(&entry_name);
    (format!("@{}", entry_name), info_ref)
}

/// A fresh instance method needs a lexical-home scope only when its own
/// code can consume that scope. Its closure still retains the home capture;
/// ordinary receiver-only bodies never read the private/environment stacks.
pub(super) fn source_needs_home(classes: &[(u32, &perry_hir::Class)], cid: u32, id: u32) -> bool {
    classes
        .iter()
        .find(|(c, _)| *c == cid)
        .and_then(|(_, c)| c.methods.iter().find(|f| f.id == id))
        .is_none_or(reads_home)
}

/// Whether `f` reads the captured variables that its class keeps in hidden
/// fields of the instance.
pub(in crate::codegen) fn reads_instance_captures(f: &perry_hir::Function) -> bool {
    // The reads of a suspending method are in its first step's closure.
    fn reads(e: &perry_hir::Expr) -> bool {
        let mut found = crate::expr::instance_capture::is_instance_capture(e)
            || matches!(e, perry_hir::Expr::Closure { body, .. } if in_body(body));
        perry_hir::walker::walk_expr_children(e, &mut |child| found |= reads(child));
        found
    }
    fn in_body(body: &[perry_hir::Stmt]) -> bool {
        body.iter()
            .any(|s| perry_hir::walker::stmt_any_expr(s, &mut reads))
    }
    let mut defaults = f.params.iter().filter_map(|p| p.default.as_ref());
    in_body(&f.body) || defaults.any(reads)
}

pub(super) fn source_reads_instance_captures(
    classes: &[(u32, &perry_hir::Class)],
    cid: u32,
    id: u32,
) -> bool {
    classes
        .iter()
        .find(|(c, _)| *c == cid)
        .and_then(|(_, c)| c.methods.iter().find(|f| f.id == id))
        .is_some_and(reads_instance_captures)
}

/// Whether method `id` of class `cid` reads nothing else of its evaluation than
/// captured variables in hidden fields of its receiver.
pub(super) fn source_reads_captures_only(
    classes: &[(u32, &perry_hir::Class)],
    cid: u32,
    id: u32,
) -> bool {
    classes
        .iter()
        .find(|(c, _)| *c == cid)
        .and_then(|(_, c)| c.methods.iter().find(|f| f.id == id))
        .is_some_and(|f| !reads_home_besides_captures(f))
}

pub(in crate::codegen) fn has_instance_captures(class: &perry_hir::Class) -> bool {
    let accessors = class.getters.iter().chain(&class.setters).map(|(_, f)| f);
    let computed = class.computed_members.iter().map(|m| &m.function);
    class
        .methods
        .iter()
        .chain(accessors)
        .chain(computed)
        .any(reads_instance_captures)
}

/// Whether the body or a parameter default of `f` reads what belongs to the
/// evaluation of its class.
pub(in crate::codegen) fn reads_home(f: &perry_hir::Function) -> bool {
    reads_home_besides_captures(f) || reads_instance_captures(f)
}

/// [`reads_home`], but for the captured variables in hidden fields of the
/// receiver.
fn reads_home_besides_captures(f: &perry_hir::Function) -> bool {
    fn uses_home(e: &perry_hir::Expr) -> bool {
        use perry_hir::Expr;
        if crate::expr::instance_capture::is_instance_capture(e) {
            return false;
        }
        if matches!(
            e,
            Expr::PrivateLexicalBrand(_)
                | Expr::PrivateLexicalBrandPush(_)
                | Expr::PrivateLexicalBrandPop
                | Expr::PrivateGuard { .. }
                | Expr::PrivateBrandCheck { .. }
                | Expr::ClassEnvGet { .. }
                | Expr::ClassEnvSet { .. }
                | Expr::ClassEnvCurrent { .. }
                | Expr::ClassCaptureValue { .. }
                | Expr::ClassEnvStamp { .. }
                | Expr::ClassMethodHome { .. }
                | Expr::ClassRef(_)
                | Expr::ClassExprFresh { .. }
                | Expr::SuperMethodCall { .. }
                | Expr::SuperMethodCallSpread { .. }
                | Expr::SuperPropertyGet { .. }
                | Expr::SuperPropertySet { .. }
                | Expr::SuperCall(_, _)
                | Expr::SuperCallSpread(_)
                | Expr::Closure { .. }
                | Expr::New { .. }
        ) {
            return true;
        }
        let mut found = false;
        perry_hir::walker::walk_expr_children(e, &mut |child| found |= uses_home(child));
        found
    }
    !f.captures.is_empty()
        || f.params
            .iter()
            .filter_map(|p| p.default.as_ref())
            .any(uses_home)
        || f.body
            .iter()
            .any(|s| perry_hir::walker::stmt_any_expr(s, &mut uses_home))
}

/// Source flags of a class member, without another persistent metadata table.
pub(super) fn source_needs_owner(
    classes: &[(u32, &perry_hir::Class)],
    cid: u32,
    id: u32,
    fresh: bool,
) -> bool {
    classes
        .iter()
        .find(|(c, _)| *c == cid)
        .is_some_and(|(_, class)| {
            class
                .methods
                .iter()
                .chain(class.static_methods.iter())
                .chain(class.computed_members.iter().map(|m| &m.function))
                .any(|f| {
                    f.id == id
                        && crate::codegen::helpers::body_needs_explicit_method_owner(&f.body, fresh)
                })
        })
}

/// A method's function object is born with the intrinsic prototype the
/// shared predicate names (`perry_hir::fn_proto::FnProtoKind`): an async
/// method's is `%AsyncFunction.prototype%`, a generator method's
/// `%GeneratorFunction.prototype%`, an async generator's
/// `%AsyncGeneratorFunction.prototype%`.
pub(super) fn set_fn_proto_kind(
    f: &mut crate::fn_info::FnInfoFacts,
    kind: perry_hir::fn_proto::FnProtoKind,
) {
    f.set_proto_kind(kind);
}

/// The predicate's kind of class member `id` of class `cid`.
pub(super) fn source_fn_proto_kind(
    module: &perry_hir::Module,
    classes: &[(u32, &perry_hir::Class)],
    cid: u32,
    id: u32,
) -> perry_hir::fn_proto::FnProtoKind {
    classes
        .iter()
        .find(|(c, _)| *c == cid)
        .and_then(|(_, class)| {
            class
                .methods
                .iter()
                .chain(class.static_methods.iter())
                .chain(class.computed_members.iter().map(|m| &m.function))
                .find(|f| f.id == id)
        })
        .map_or(perry_hir::fn_proto::FnProtoKind::Function, |f| {
            perry_hir::fn_proto::FnProtoKind::of_function(module, f)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(home: bool) -> String {
        let mut module = crate::module::LlModule::new("x86_64-unknown-linux-gnu");
        module.declare_function("method_body", DOUBLE, &[DOUBLE, DOUBLE]);
        let mut chunker = InitChunker::new(&mut module, "init".into(), 100);
        chunker.roll_if_full();
        emit_class_method_entry(
            &mut chunker,
            &StaticMethodEntry {
                cid: 801,
                llvm_name: "method_body".into(),
                param_count: 1,
                spec_length: 1,
                has_user_rest: false,
                has_synth_args: false,
                home,
                instance_captures: false,
                captures_only: false,
                generator_owner: false,
                kind: perry_hir::fn_proto::FnProtoKind::Function,
            },
        );
        chunker.finish();
        module.to_ir()
    }

    #[test]
    fn declaration_super_home_shares_the_direct_body_but_fresh_home_needs_owner() {
        let body = vec![perry_hir::Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 1,
            name: "home".into(),
            ty: perry_hir::types::Type::Any,
            mutable: false,
            init: Some(perry_hir::Expr::ClassMethodHome {
                class_name: "C".into(),
                is_static: false,
            }),
        }];
        assert!(crate::codegen::helpers::body_needs_method_owner(&body));
        assert!(!crate::codegen::helpers::body_needs_explicit_method_owner(
            &body, false
        ));
        assert!(crate::codegen::helpers::body_needs_explicit_method_owner(
            &body, true
        ));
        let resumable = vec![perry_hir::Stmt::Expr(perry_hir::Expr::LocalSet(
            1,
            Box::new(perry_hir::Expr::ClassMethodHome {
                class_name: "C".into(),
                is_static: false,
            }),
        ))];
        assert!(crate::codegen::helpers::body_needs_explicit_method_owner(
            &resumable, true
        ));
    }

    #[test]
    fn fresh_receiver_only_body_does_not_consume_the_lexical_home_scope() {
        let ast = perry_parser::parse_typescript(
            "class C { #v = 1; plain(x: number) { return this.value + x; } privateRead() { return this.#v; } nested() { return () => this.value; } }",
            "home_scope.ts").unwrap();
        let hir = perry_hir::lower_module(&ast, "home_scope.ts", "home_scope.ts").unwrap();
        let classes: Vec<_> = hir.classes.iter().map(|c| (c.id, c)).collect();
        let class = hir.classes.iter().find(|c| c.name == "C").unwrap();
        let needs = |name: &str| {
            source_needs_home(
                &classes,
                class.id,
                class.methods.iter().find(|m| m.name == name).unwrap().id,
            )
        };
        assert!(!needs("plain"));
        assert!(needs("privateRead"));
        assert!(needs("nested"));
    }

    #[test]
    fn a_body_that_reads_only_captures_says_so() {
        let ast = perry_parser::parse_typescript(
            "function make(k: string) { class C { #v = 1; cap() { return k; } both() { return k + this.#v; } none(d = k) { return d; } } return C; } make(\"a\"); make(\"b\");",
            "captures.ts").unwrap();
        let hir = perry_hir::lower_module(&ast, "captures.ts", "captures.ts").unwrap();
        let class = hir
            .classes
            .iter()
            .find(|c| c.name.starts_with('C'))
            .unwrap();
        let method = |name: &str| class.methods.iter().find(|m| m.name == name).unwrap();
        let reads = |name| {
            let m = method(name);
            (reads_instance_captures(m), reads_home_besides_captures(m))
        };
        assert_eq!(reads("cap"), (true, false));
        assert_eq!(reads("both"), (true, true));
        assert_eq!(reads("none"), (true, false), "a parameter default");
    }

    #[test]
    fn declaration_entries_forward_the_receiver_without_a_home_scope() {
        let ir = entry(false);
        assert!(ir.contains("define double @method_body__eclo"));
        assert!(ir.contains("call double @method_body("));
        assert!(!ir.contains("@js_class_method_entry_enter_home"));
        assert!(!ir.contains("@js_class_method_entry_leave"));
    }

    #[test]
    fn evaluation_entries_keep_their_lexical_home() {
        let ir = entry(true);
        assert!(ir.contains("call i64 @js_class_method_entry_enter_home"));
        assert!(ir.contains("call void @js_class_method_entry_leave"));
    }
}

/// Whether a computed instance method's function object is born from its own
/// `<method>__eclo` entry info: when that info carries what the bare code
/// pointer cannot, the prototype kind (`FnProtoKind`: an async or generator
/// method is not a `Function.prototype` function), the fixed generator state,
/// a known-symbol member (a declared prototype key), or the home of a body that
/// reads its evaluation.
/// The class's member table (`class_declarations.rs`) names the entry exactly
/// when this holds; `emit_computed_method_entries` defines it.
pub(crate) fn computed_method_has_entry(
    module: &perry_hir::Module,
    m: &perry_hir::ClassComputedMember,
    cid: u32,
    fresh: &std::collections::HashSet<u32>,
) -> bool {
    !m.is_static
        && m.kind == perry_hir::ClassComputedMemberKind::Method
        && (cfg!(feature = "native-frontend-host")
            && module.native_function_sources.contains_key(&m.function.id)
            || crate::codegen::class_declarations::declared_symbol_member(m, cid, fresh).is_some()
            || fresh.contains(&cid) && reads_home(&m.function)
            || perry_hir::fn_proto::FnProtoKind::of_function(module, &m.function)
                != perry_hir::fn_proto::FnProtoKind::Function
            || crate::codegen::helpers::body_has_fixed_generator_state(&m.function.body))
}

/// Computed instance methods need a callable entry as named ones do whenever
/// the member table names one, or the body needs its lexical owner.
pub(super) fn emit_computed_method_entries(
    chunker: &mut InitChunker<'_>,
    module: &perry_hir::Module,
    classes: &[(u32, &perry_hir::Class)],
    fresh: &std::collections::HashSet<u32>,
    prefix: &str,
) {
    for &(cid, class) in classes {
        for m in class.computed_members.iter().filter(|m| !m.is_static) {
            let f = &m.function;
            let owner = crate::codegen::helpers::body_needs_explicit_method_owner(
                &f.body,
                fresh.contains(&cid),
            );
            if !owner && !computed_method_has_entry(module, m, cid, fresh) {
                continue;
            }
            let llvm_name = crate::symbol_names::method(&prefix, &class.name, &f.name);
            emit_class_method_entry(
                chunker,
                &StaticMethodEntry {
                    cid,
                    llvm_name,
                    param_count: f.params.len() as u32,
                    spec_length: crate::codegen::spec_function_length(&f.params) as u32,
                    has_user_rest: f
                        .params
                        .iter()
                        .any(|p| p.is_rest && p.arguments_object.is_none()),
                    has_synth_args: f.params.iter().any(|p| p.arguments_object.is_some()),
                    home: fresh.contains(&cid),
                    instance_captures: reads_instance_captures(f),
                    captures_only: !reads_home_besides_captures(f),
                    generator_owner: owner,
                    kind: perry_hir::fn_proto::FnProtoKind::of_function(module, f),
                },
            );
        }
    }
}

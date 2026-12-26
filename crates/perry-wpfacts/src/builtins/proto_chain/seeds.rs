//! Prototype seeds: the intrinsic prototype a token's chain starts from.

use crate::builtins::*;

/// The intrinsic family whose chain `ObjectProto` stands for on the chain
/// of `t`, when `t`'s kind puts it there (`proto_node` seeds it): a
/// function's is `Function.prototype` (with the async/generator function
/// prototypes above it), an array's `Array.prototype`, a site builtin
/// object's its own builtin's, a namespace's its chain's, anything else's
/// `Object.prototype`. `None`: the chain's prototypes are values (`new
/// f()`, `extends <value>`, `Object.create(p)`, whose seed is no prototype
/// it has) or a class's. A builtin prototype given as a value later adds ⊤
/// to the chain (`Cons::ProtoGiven`).
pub(in crate::builtins) fn seed_family(m: &Model, t: Tok) -> Option<Family> {
    match &m.toks[t as usize] {
        // A bound value's chain is its root target's (`bound_root`).
        TokKind::Bound(b) => seed_family(m, m.bound_root[*b as usize]),
        TokKind::Obj(tm, _) => match &m.tmpls[*tm as usize].kind {
            TmplKind::Class { .. } | TmplKind::FnInst { .. } | TmplKind::ObjCreate { .. } => None,
            _ if m.virt_protos.contains_key(&t) => None,
            TmplKind::Arr { .. } => Some(Family::Array),
            TmplKind::BObj { what, .. } => Some(members::bobj_family(what)),
            TmplKind::Lit { .. } | TmplKind::Args { .. } => Some(Family::Object),
        },
        TokKind::Proto(tm) => {
            let tm = &m.tmpls[*tm as usize];
            (tm.parent.is_none() && tm.native_parent.is_none() && tm.parent_value.is_none())
                .then_some(Family::Object)
        }
        TokKind::NativeProto(..) => Some(Family::Object),
        TokKind::Func(_, _) | TokKind::BuiltinFn(_) => Some(Family::Function),
        TokKind::ClassObj(tm) => {
            let tm = &m.tmpls[*tm as usize];
            (tm.parent.is_none() && tm.parent_value.is_none()).then_some(Family::Function)
        }
        TokKind::Builtin(ns) => Some(members::ns_chain(*ns)),
        _ => None,
    }
}

/// Rule OPROTO-V: dst ⊇ the [[Prototype]] value of `t` where its chain seed
/// holds `ObjectProto` in place of another intrinsic prototype
/// (`Model::proto_node` found no exact birth seed, `intrinsic_proto_seeds`,
/// and `chain_ns` names none): that prototype's own token
/// (`loads::family_proto_value`: a native prototype under its kind's name
/// where the model does not describe it), and for an intrinsic prototype
/// whose [[Prototype]] the realm does not declare (`declared_proto`), the
/// opaque `%UnknownPrototype%`; for a namespace whose [[Prototype]] is
/// undescribed, a native prototype under its name. The `ObjectProto` the seed also gives stays
/// %Object.prototype% only, so a value holding it is never another
/// intrinsic prototype (`given_chain`).
pub(crate) fn stand_in_proto_value(m: &mut Model, t: Tok, dst: NodeId) {
    if m.birth_protos.contains_key(&t) {
        return;
    }
    match m.toks[t as usize] {
        TokKind::NativeProto(..) => {
            if declared_proto(m, t).is_err() {
                let p = native_proto(m, "%UnknownPrototype%");
                m.add_tok(dst, p);
            }
        }
        // A namespace whose [[Prototype]] the model does not describe
        // (`members::NsProto::Unknown`): a native prototype of its own.
        // STDOUT-CHAIN: `process.stdout` / `process.stderr` is the realm
        // birth on the declared `process.stdio.<prototype>` or the TTY
        // layout, whose [[Prototype]] is the declared
        // `node:tty.WriteStream.prototype` (`members::stdio_layouts`).
        TokKind::Builtin(BuiltinNs::Stdout | BuiltinNs::Stderr) if members::stdout_chain() => {
            for name in [members::STDIO_PROTO, members::TTY_WRITE_PROTO] {
                let p = native_proto(m, name);
                m.add_tok(dst, p);
            }
        }
        TokKind::Builtin(ns)
            if matches!(
                members::ns_statics(ns).prototype,
                members::NsProto::Unknown(_)
            ) =>
        {
            let p = native_proto(m, &format!("{ns:?}"));
            m.add_tok(dst, p);
        }
        // A host object whose declaration names its [[Prototype]]
        // (`members::NsProto::Realm`: `node:crypto.webcrypto`'s is
        // `Crypto.prototype`): that prototype's token.
        TokKind::Builtin(ns)
            if matches!(
                members::ns_statics(ns).prototype,
                members::NsProto::Realm(_)
            ) =>
        {
            if let members::NsProto::Realm(proto) = members::ns_statics(ns).prototype {
                let p = loads::realm_proto_tok(m, proto);
                m.add_tok(dst, p);
            }
        }
        TokKind::Obj(_, _) | TokKind::Builtin(_) => {
            let what = match &m.toks[t as usize] {
                TokKind::Obj(tm, _) => match &m.tmpls[*tm as usize].kind {
                    TmplKind::BObj { what, .. } => Some(*what),
                    _ => None,
                },
                _ => None,
            };
            match seed_family(m, t) {
                None | Some(Family::Object) => {}
                Some(fam) => loads::family_proto_value(m, fam, what, dst),
            }
        }
        _ => {}
    }
}

/// Rule OPROTO: the realm-table name of the intrinsic prototype a builtin
/// made object `t` is born with where its chain seed (`Model::proto_node`)
/// holds `ObjectProto` in that prototype's place: an array, Map, Set or
/// String iterator's (ECMA-262 23.1.5.1 CreateArrayIterator, 24.1.5.1,
/// 24.2.6.1, 22.1.5.1), and the `prototype` object a generator function is
/// created with (27.3.4.3, 27.4.4.3: `%GeneratorPrototype%`,
/// `%AsyncGeneratorPrototype%`). `ObjectProto` is %Object.prototype% only,
/// so its value is not this prototype's.
fn born_realm_proto(m: &Model, t: Tok) -> Option<&'static str> {
    use perry_hir::fn_proto::FnProtoKind as K;
    match &m.toks[t as usize] {
        TokKind::Obj(_, _) if m.virt_protos.contains_key(&t) => None,
        TokKind::Obj(tm, _) => match &m.tmpls[*tm as usize].kind {
            TmplKind::BObj { what, .. } if *what == members::ARRAY_ITERATOR => {
                Some("%ArrayIteratorPrototype%")
            }
            TmplKind::BObj { what, .. } => members::image_locked_prototype(what)
                .map(|(name, _)| name)
                .filter(|name| name.starts_with('%')),
            _ => None,
        },
        TokKind::Func(f, _) => fn_kind_proto(m, *f),
        TokKind::Proto(tm) => match &m.tmpls[*tm as usize].kind {
            TmplKind::FnInst { func } => match m.funcs[*func as usize].proto {
                Some(K::Generator) => Some("%GeneratorPrototype%"),
                Some(K::AsyncGenerator) => Some("%AsyncGeneratorPrototype%"),
                _ => None,
            },
            _ => None,
        },
        _ => None,
    }
}

/// Is program function `f` born with `%Function.prototype%` as its
/// `[[Prototype]]` (the prototype-kind predicate,
/// `perry_hir::fn_proto::FnProtoKind::Function`)? Not an async, generator
/// or async-generator function (`%AsyncFunction.prototype%` & co.), and not
/// a generator's step closure, which stands for the generator object
/// (`FuncInfo::gen_step`).
pub(crate) fn born_with_function_proto(m: &Model, f: FnIdx) -> bool {
    let fi = &m.funcs[f as usize];
    let plain = fi.proto == Some(perry_hir::fn_proto::FnProtoKind::Function)
        || (m.fn_kind_sabotage && fi.proto.is_some());
    plain && !fi.gen_step()
}

/// Rule FN-KIND-PROTO: the realm-table name of the intrinsic prototype an
/// async, generator or async-generator function `f` is born with (ECMA-262
/// 15.8.2, 15.5.3, 15.6.3 InstantiateXFunctionObject: OrdinaryFunctionCreate
/// with `%AsyncFunction.prototype%`, `%GeneratorFunction.prototype%`,
/// `%AsyncGeneratorFunction.prototype%`). `None`: `Function.prototype`, a
/// generator's step closure (the generator object), or a function no lowered
/// body gives a kind.
pub(crate) fn fn_kind_proto(m: &Model, f: FnIdx) -> Option<&'static str> {
    use perry_hir::fn_proto::FnProtoKind as K;
    let fi = &m.funcs[f as usize];
    if fi.gen_step() || m.fn_kind_sabotage {
        return None;
    }
    match fi.proto? {
        K::Function => None,
        K::Async => Some("%AsyncFunctionPrototype%"),
        K::Generator => Some("%GeneratorFunctionPrototype%"),
        K::AsyncGenerator => Some("%AsyncGeneratorFunctionPrototype%"),
    }
}

/// Rule OPROTO (M1): the [[Prototype]] a builtin-made receiver `t` is born
/// with, as the exact token of that prototype object (a function's
/// `Function.prototype`, an array's `Array.prototype`, a builtin object's
/// its builtin's or its realm declaration's), which `proto_node` seeds its
/// chain with; that token's own chain is the realm's (`Object.prototype`).
/// Empty: the receiver's chain starts at %Object.prototype% itself
/// (`ObjectProto`), or at a prototype the model does not describe, which
/// keeps the family read of its kind (`seed_family`).
pub(crate) fn intrinsic_proto_seeds(m: &mut Model, t: Tok) -> Vec<Tok> {
    if let Some(name) = born_realm_proto(m, t) {
        return vec![loads::realm_proto_tok(m, name)];
    }
    if any_iterator(m, t) {
        // An iterator of unknown kind is one of the realm's iterators: its
        // prototype is one the realm declares to inherit %IteratorPrototype%
        // (ECMA-262 27.1.2: every built-in iterator prototype does).
        let names: Vec<&'static str> = crate::native_effects::realm()
            .iter()
            .filter(|e| {
                e.kind == perry_hir::realm_manifest::RealmKind::Prototype
                    && e.proto == Some("%IteratorPrototype%")
            })
            .map(|e| e.name)
            .collect();
        return names
            .into_iter()
            .map(|n| loads::realm_proto_tok(m, n))
            .collect();
    }
    intrinsic_proto_seed(m, t).into_iter().collect()
}

/// Is `t` an iterator a builtin made whose kind the model does not know
/// (`members::ANY_ITERATOR`)?
fn any_iterator(m: &Model, t: Tok) -> bool {
    match &m.toks[t as usize] {
        TokKind::Obj(_, _) if m.virt_protos.contains_key(&t) => false,
        TokKind::Obj(tm, _) => matches!(
            &m.tmpls[*tm as usize].kind,
            TmplKind::BObj { what, .. } if *what == members::ANY_ITERATOR
        ),
        _ => false,
    }
}

/// Rule OPROTO (M1): the [[Prototype]] the realm declares for intrinsic
/// prototype `p` (`NativeProto` with a realm `Prototype` declaration): its
/// token, `Ok(None)` for null; `Err(())` where the realm declares none.
pub(crate) fn declared_proto(m: &mut Model, p: Tok) -> Result<Option<Tok>, ()> {
    let TokKind::NativeProto(n, _) = &m.toks[p as usize] else {
        return Err(());
    };
    let is_proto = |e: &&perry_hir::realm_manifest::RealmEntry| {
        e.kind == perry_hir::realm_manifest::RealmKind::Prototype
    };
    // A constructor's `.prototype` first, then an exact prototype name
    // (`node:tty.WriteStream.prototype`, `process.stdio.<prototype>`): a host
    // surface declares its constructors with the same kind as its prototypes.
    let e = match n.starts_with('%') {
        true => members::realm_entry(n),
        false => members::realm_entry(&format!("{n}.prototype"))
            .filter(is_proto)
            .or_else(|| members::realm_entry(n)),
    };
    match e.filter(is_proto) {
        Some(e) => Ok(e.proto.map(|q| loads::realm_proto_tok(m, q))),
        None => Err(()),
    }
}

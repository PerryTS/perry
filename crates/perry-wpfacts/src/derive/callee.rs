use super::*;

/// [`Verdict::IntrinsicCall`]: the callee set is one `BuiltinFn` token of a
/// named native (closed markers stand for their callers' values beside
/// them), no ⊤, no primitive. Its name. The caller adds
/// `!unseen_builtin_writer` (INTERP PREMISE, owner 2026-11-29).
pub(super) fn intrinsic_callee(m: &Model, toks: &[Tok], prim: u16) -> Option<String> {
    if prim != 0 {
        return None;
    }
    let mut it = toks.iter().copied().filter(|&t| !m.closed_marker(t));
    let t = it.next()?;
    if it.next().is_some() {
        return None;
    }
    matches!(
        m.toks[t as usize],
        TokKind::BuiltinFn(Native::Member { .. })
    )
    .then(|| m.tok_name(t))
}

/// MATHB1 rule R1: is the callee of call site `s` exactly the realm's
/// original builtin namespace member `N.m`?
///
/// The site names `N.m` when it is a member call `recv.m(…)` whose receiver
/// set holds a builtin namespace token `N` (the direct form is the HIR pair
/// `NamespacePatched(N) ? N.m(…) : <intrinsic>`, whose generic arm is this
/// ordinary member call), or a value call whose callee set holds the
/// builtin function value `N.m` (`const c = N.m; c(…)`). It is exact iff:
/// - the set is that one token (no other token, no ⊤, no primitive) and no
///   source left a value out (`dropped`);
/// - `m` is a member the realm declares on `N` (`members::ns_member`);
/// - no write may reach the member: no `native_writes` entry for (N, m),
///   (N, every key), (⊤, m) or (⊤, every key): every [[Set]] (a store
///   through any reference, a computed store whose key may be `m`, Reflect.set,
///   Object.assign), [[DefineOwnProperty]] (defineProperty /
///   defineProperties / Reflect.defineProperty, accessors), [[Delete]], a
///   Proxy's target, and a value given to unknown code records one there
///   (`note_native_write` / `note_native_data_write`); no program field of
///   N holds a stored value under `m` or a computed key (`fields`,
///   `field_any`);
/// - the global binding `N` is not replaced: no `native_writes` entry on the
///   global object (`globalThis` or the HIR's global sentinel) under the
///   key `N` or every key (`globalThis.N = v`, a sloppy `N = v`,
///   `globalThis[k] = v`);
/// - the whole program is solved (no unit mode: units use the facts-off
///   rule) and no unknown code holds the realm (`realm_held`).
///   CLOSED-WORLD PREMISE (owner 2026-11-14): code the solve does not see
///   (eval, `new Function`, an open native addon) is exactly what
///   `realm_held` names; nothing else can write `N.m`.
///
/// Lexical shadowing (a local, parameter, import or class named `N`) is the
/// HIR's: the pair and the global read are emitted only for an unshadowed
/// `N` (`shadows_unqualified_global`).
pub(crate) fn namespace_callee(
    m: &Model,
    s: &crate::r#gen::ReadSite,
    toks: &[Tok],
    prim: u16,
    dropped: bool,
) -> Option<IntrinsicCallee> {
    use crate::model::BuiltinNs;
    let named: Vec<Tok> = toks
        .iter()
        .copied()
        .filter(|&t| !m.closed_marker(t))
        .collect();
    // The namespace and member the site names.
    let (ns, member): (BuiltinNs, String) = if s.value_call {
        let mut ids = named.iter().filter_map(|&t| match m.toks[t as usize] {
            TokKind::BuiltinFn(Native::Member { identity, .. }) => {
                let (n, k) = identity.rsplit_once('.')?;
                Some((crate::builtins::ns_by_name(n)?, k.to_string()))
            }
            _ => None,
        });
        ids.next()?
    } else {
        let ns = named.iter().find_map(|&t| match m.toks[t as usize] {
            TokKind::Builtin(ns) if !crate::builtins::global_object(m, t) => Some(ns),
            _ => None,
        })?;
        (ns, m.atoms[s.key as usize].clone())
    };
    let name = format!("{ns:?}.{member}");
    let no = |why: &str| Some(IntrinsicCallee::No(format!("{name}: {why}")));
    let ns_tok = m.tok_index.get(&TokKind::Builtin(ns)).copied();
    let one = named.len() == 1
        && match m.toks[named[0] as usize] {
            TokKind::BuiltinFn(_) => s.value_call,
            _ => Some(named[0]) == ns_tok,
        };
    if !one || prim != 0 || toks.contains(&TOP) {
        let mut held: Vec<String> = named.iter().map(|&t| m.tok_name(t)).collect();
        if toks.contains(&TOP) {
            held.push("⊤".into());
        }
        if prim != 0 {
            held.push(format!("primitives {prim:#x}"));
        }
        return no(&format!(
            "the set holds more than the one namespace member: {}",
            held.join(", ")
        ));
    }
    if dropped {
        return no("a source left a value out");
    }
    if m.unit_mode {
        return no("units mode: the facts-off rule decides");
    }
    // CLOSED-WORLD PREMISE: unknown code that holds the realm is the
    // runtime's natives, which replace no namespace member (R-GLOBAL step 3);
    // an unseen module may.
    // Interpreted code that may run replaces no member (R-INTERP-NS, owner
    // 2026-12-13: the runtime refuses it) but `console`'s (`console.log = f`,
    // CWN Q2): no solve sees that write.
    if m.interp_reachable() && interp_patchable_host(ns, &member) {
        return no("interpreted code may replace the member");
    }
    if m.realm_held && m.unseen_module_runs {
        return no("an unseen module holds the realm and may replace the member");
    }
    if !crate::builtins::members::ns_declares(ns, &member) {
        return no("not a member the realm declares on the namespace");
    }
    let a = m.atom_index.get(&member).copied();
    let written = |t: Tok| {
        m.native_writes.contains_key(&(t, None))
            || a.is_some_and(|a| m.native_writes.contains_key(&(t, Some(a))))
    };
    if written(TOP) {
        return no("a write on an unknown receiver may reach the member");
    }
    if let Some(t) = ns_tok {
        if written(t) {
            return no("a write on the namespace may reach the member");
        }
        let empty = |n: Option<&NodeId>| {
            n.is_none_or(|&n| {
                let nd = &m.nodes[n as usize];
                !nd.dropped() && nd.pts.is_empty() && nd.prim == 0
            })
        };
        if !empty(a.and_then(|a| m.fields.get(&(t, a)))) || !empty(m.field_any.get(&t)) {
            return no("a store on the namespace may reach the member");
        }
    }
    // The member may be inherited (`TypeError.apply`): a constructor of the
    // chain that holds the key first answers the read (10.1.8.1).
    if a.is_some_and(|a| !crate::builtins::ns_chain_unstored(m, ns, a)) {
        return no("a store on the namespace's chain may reach the member");
    }
    for (&(t, k), _) in m.native_writes.iter() {
        if t == TOP || !crate::builtins::global_object(m, t) {
            continue;
        }
        if k.is_none_or(|k| crate::builtins::ns_by_name(&m.atoms[k as usize]) == Some(ns)) {
            return no("the global binding of the namespace may be replaced");
        }
    }
    Some(IntrinsicCallee::Exact(name))
}

/// [`Verdict::NsExport`]: every receiver is a module namespace token of
/// this program's modules (`ns_own` names what each module exports itself;
/// a unit's stand-in namespace has none), the key one each resolves to
/// exactly one binding (`resolve_export`), no
/// primitive, no ⊤. A call reads the binding the same way; its callee is
/// that binding's value set, checked by the call rule (`ns_call_binding`,
/// `callee_set`).
pub(super) fn ns_export(
    m: &Model,
    s: &crate::r#gen::ReadSite,
    toks: &[Tok],
    prim: u16,
) -> Option<Vec<String>> {
    if s.is_call || prim != 0 || toks.is_empty() || m.is_private_atom(s.key) {
        return None;
    }
    toks.iter()
        .all(|&t| {
            matches!(m.toks[t as usize], TokKind::ModNs(_))
                && matches!(resolve_export(m, t, s.key, &mut Vec::new()), Ok(Some(_)))
        })
        .then(|| toks.iter().map(|&t| m.tok_name(t)).collect())
}

/// BFRECV1: the node of the one binding name `a` of namespace `ns`
/// resolves to (`resolve_export`), for a call `ns.a( … )`: the value its
/// [[Get]] gives (10.4.6.8). `None` for a private name, an absent or
/// ambiguous name, or a binding the solve made no field for.
pub(super) fn ns_call_binding(m: &Model, ns: Tok, a: Atom) -> Option<NodeId> {
    m.fields.get(&(ns_binding(m, ns, a)?, a)).copied()
}

/// Rule R-NS-GET (ECMA-262 10.4.6.8 [[Get]] of a module namespace): the
/// namespace whose module binds name `a` of namespace `ns`, when `a`
/// resolves to exactly one binding (`resolve_export`). A read of `a` from
/// `ns` is that binding's value and nothing else: a namespace has no
/// prototype (10.4.6.1 [[GetPrototypeOf]] is null) and no accessor
/// (10.4.6.6 [[DefineOwnProperty]] adds none), and a bound name is never
/// absent. `None` for a private name, an absent, ambiguous or unknown name
/// (`default` through `export *`, a star source outside the program, a name
/// exported to the module's other units only).
pub(crate) fn ns_binding(m: &Model, ns: Tok, a: Atom) -> Option<Tok> {
    if m.is_private_atom(a) || !matches!(m.toks[ns as usize], TokKind::ModNs(_)) {
        return None;
    }
    resolve_export(m, ns, a, &mut Vec::new()).ok().flatten()
}

/// ResolveExport (ECMA-262 16.2.1.6.3) of name `a` on the module of
/// namespace `ns`: `Ok(Some(b))` one binding, named by the namespace whose
/// module exports `a` itself (`ns_own`: a local or indirect export, or
/// `export * as`); `Ok(None)` none (a cycle: `(ns, a)` already in the
/// resolve set; `default`, which no `export *` provides; no star source
/// has it); `Err(())` ambiguous (two star sources resolve to different
/// bindings) or unknown (a star source outside the program). Own exports
/// shadow star ones; star sources are followed recursively. The name never
/// changes along a star edge, so the resolve set is the namespaces seen.
/// An indirect export is its own module's binding here, so the same
/// binding reached once through it and once directly counts as two
/// (refused, never wrongly proven).
fn resolve_export(m: &Model, ns: Tok, a: Atom, seen: &mut Vec<Tok>) -> Result<Option<Tok>, ()> {
    if seen.contains(&ns) {
        return Ok(None);
    }
    seen.push(ns);
    if m.ns_own.contains(&(ns, a)) {
        // A name exported to the module's other units only is no key of
        // the namespace (§12.3): what a read of it gives is not modeled here.
        if m.ns_unit_only.contains(&(ns, a)) {
            return Err(());
        }
        return Ok(Some(ns));
    }
    if &*m.atoms[a as usize] == "default" {
        return Ok(None);
    }
    let mut found = None;
    for &src in m.star_from.get(&ns).map_or(&[][..], |v| v.as_slice()) {
        if !matches!(m.toks[src as usize], TokKind::ModNs(_)) {
            return Err(());
        }
        if let Some(b) = resolve_export(m, src, a, seen)? {
            if found.is_some_and(|f| f != b) {
                return Err(());
            }
            found = Some(b);
        }
    }
    Ok(found)
}

/// The bodies a callee set holds, or why it is not a set of bodies: it
/// holds ⊤, a builtin function value, a bound function, a class, a function
/// only the runtime has (a resolver), or a value that is no
/// function (calling a primitive throws).
pub(super) fn callee_set(
    m: &Model,
    runtime: &FxHashSet<FnIdx>,
    toks: &[Tok],
    prim: u16,
    top_node: NodeId,
) -> Result<FxHashMap<FnIdx, String>, String> {
    if toks.contains(&TOP) {
        return Err(if m.explain {
            format!("callee set holds ⊤ <- {}", m.top_origin(top_node))
        } else {
            "callee set holds ⊤".into()
        });
    }
    let mut out = FxHashMap::default();
    for &t in toks {
        let why = match &m.toks[t as usize] {
            // A generator object (the model's step closure token) is an
            // ordinary object without [[Call]] (ECMA-262 27.5, 7.3.13 Call
            // step 2): the call of one throws a TypeError, it runs no body.
            TokKind::Func(f, _) if m.funcs[*f as usize].gen_step() && !m.gencallee_sabotage => {
                "callee set holds a non-function value".into()
            }
            TokKind::Func(f, _) if !runtime.contains(f) => {
                out.insert(*f, body_name(m, *f));
                continue;
            }
            TokKind::Obj(..) if m.closed_marker(t) => continue,
            TokKind::BuiltinFn(_) | TokKind::Builtin(_) => {
                "callee set holds a builtin function value".into()
            }
            TokKind::Bound(_) => "callee set holds a bound function".into(),
            TokKind::ClassObj(_) => "callee set holds a class".into(),
            TokKind::Func(..) => "callee set holds a runtime function".into(),
            _ => "callee set holds a non-function value".into(),
        };
        return Err(why);
    }
    if prim != 0 {
        return Err("callee set holds a non-function value".into());
    }
    if out.is_empty() {
        return Err("dead site (no callee flows)".into());
    }
    Ok(out)
}

/// A body's name in a site record: a compiled body by its HIR id too (two
/// methods share a name), another unit's by its contract name.
pub(super) fn body_name(m: &Model, f: FnIdx) -> String {
    let fi = &m.funcs[f as usize];
    if fi.func_id == u32::MAX {
        fi.name.clone()
    } else {
        format!("{}#{}", fi.name, fi.func_id)
    }
}

/// R-INTERP-NS: the host objects interpreted code may still patch (`console`,
/// CWN Q2; the stdio streams, no namespace holder): a member call there keeps
/// the generic arm beside interpreted code.
pub(crate) fn interp_patchable_host(ns: BuiltinNs, member: &str) -> bool {
    matches!(
        ns,
        BuiltinNs::Console | BuiltinNs::Stdout | BuiltinNs::Stderr | BuiltinNs::Stdin
    ) || crate::builtins::host_of(ns, member, true).is_some()
}

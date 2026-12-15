use super::*;

/// The static prototype chain tokens of a template (plus every prototype
/// object a `new f()` / literal `__proto__` can name).
/// R9BIRTH3 rule M, against the solved program: for each method `k` a
/// constructor on `tm`'s chain (class `Q`) follows (`Model::rule_m`), every
/// instance of `tm` has `tm`'s prototype as its [[Prototype]] (no
/// `Reflect.construct` with another new target, 10.2.2 / 10.1.13), no
/// prototype of a class from `tm` up to below `Q` holds a value or accessor
/// under `k` or an unknown key, and `Q`'s prototype holds exactly one value
/// under `k` (its method: nothing stored another there) and no accessor.
/// Else the followed call may run other code: the chain is not stable.
pub(in crate::derive) fn rule_m_problem(m: &Model, tm: TmplId, ts: &[Tok]) -> Option<String> {
    let proto = |q: TmplId| m.tok_index.get(&TokKind::Proto(q)).copied();
    let pts_len = |n: Option<&NodeId>| n.map_or(0, |&n| m.nodes[n as usize].pts.to_sorted().len());
    let mut below: Vec<TmplId> = Vec::new();
    let mut cur = Some(tm);
    let mut checked_instances = false;
    while let Some(q) = cur {
        // R9STORE3 rule S: every instance of `tm` has `tm`'s prototype, and
        // from it up to the class `D` that declares the followed setter of
        // `a` no prototype holds a value, an accessor or an unknown key under
        // `a`; `D`'s prototype holds exactly one setter there and no value:
        // the [[Set]] of every instance calls that setter (10.1.9.2).
        if let Some(ss) = m.rule_s.get(&q) {
            let own = proto(tm);
            for t in ts {
                if let Some(&pn) = m.proto_node.get(t) {
                    let ps = m.nodes[pn as usize].pts.to_sorted();
                    if own.is_none() || ps.iter().any(|&p| Some(p) != own) {
                        return Some("rule S: an instance's prototype is not its class's".into());
                    }
                }
            }
            for &(a, d) in ss {
                let Some(d) = d else {
                    return Some("rule S: setter owner not resolved".into());
                };
                let mut x = Some(tm);
                loop {
                    let Some(xq) = x else {
                        return Some("rule S: setter owner not on the chain".into());
                    };
                    let Some(p) = proto(xq) else {
                        return Some("rule S: no prototype token".into());
                    };
                    let value =
                        pts_len(m.fields.get(&(p, a))) != 0 || pts_len(m.field_any.get(&p)) != 0;
                    if xq == d {
                        if value || m.accessors.get(&(p, a)).is_none_or(|(_, s)| s.len() != 1) {
                            return Some(format!(
                                "rule S: prototype member {} not the setter alone",
                                m.atoms[a as usize]
                            ));
                        }
                        break;
                    }
                    if value || m.accessors.contains_key(&(p, a)) {
                        return Some(format!(
                            "rule S: a prototype below holds {}",
                            m.atoms[a as usize]
                        ));
                    }
                    x = m.tmpls[xq as usize].parent;
                }
            }
        }
        if let Some(names) = m.rule_m.get(&q) {
            if !checked_instances {
                checked_instances = true;
                let own = proto(tm);
                for t in ts {
                    if let Some(&pn) = m.proto_node.get(t) {
                        let ps = m.nodes[pn as usize].pts.to_sorted();
                        if own.is_none() || ps.iter().any(|&p| Some(p) != own) {
                            return Some(
                                "rule M: an instance's prototype is not its class's".into(),
                            );
                        }
                    }
                }
            }
            // RULEM2: an instance of a class below `Q` whose chain up to
            // `Q` overrides a followed method may run the override at the
            // call (10.1.8 [[Get]] from its prototype, a subclass's first).
            // Nothing its layout claims depends on that callee when `Q`'s
            // birth is the one with every followed call a leak
            // (`rule_m_free`) and every class from `tm` up to below `Q` took
            // its own keys with the parent leaking (`birth_parent_leaks`):
            // `Q`'s followed names put no obligation on `tm`'s prototypes.
            let moot = !below.is_empty()
                && m.rule_m_free.contains(&q)
                && below.iter().all(|x| m.birth_parent_leaks.contains(x));
            for &(a, owner) in names.iter().filter(|_| !moot) {
                // RULEM1: the method may be inherited: `owner` is the class
                // on `q`'s chain that declares it (`Gen::method_owner`); the
                // prototypes from `q` up to below `owner` hold nothing under
                // `a` either (10.1.8.1: the nearest one decides).
                let Some(owner) = owner else {
                    return Some("rule M: method owner not resolved".into());
                };
                let mut between: Vec<TmplId> = Vec::new();
                let mut x = Some(q);
                while let Some(xq) = x {
                    if xq == owner {
                        break;
                    }
                    between.push(xq);
                    x = m.tmpls[xq as usize].parent;
                }
                if x.is_none() {
                    return Some("rule M: method owner not on the chain".into());
                }
                for &d in below.iter().chain(&between) {
                    let Some(p) = proto(d) else {
                        if between.contains(&d) {
                            return Some("rule M: no prototype token".into());
                        }
                        continue;
                    };
                    if pts_len(m.fields.get(&(p, a))) != 0
                        || m.accessors.contains_key(&(p, a))
                        || pts_len(m.field_any.get(&p)) != 0
                    {
                        return Some(format!(
                            "rule M: a prototype below holds {}",
                            m.atoms[a as usize]
                        ));
                    }
                }
                let Some(p) = proto(owner) else {
                    return Some("rule M: no prototype token".into());
                };
                if pts_len(m.fields.get(&(p, a))) != 1
                    || m.accessors.contains_key(&(p, a))
                    || pts_len(m.field_any.get(&p)) != 0
                {
                    return Some(format!(
                        "rule M: prototype member {} not the method alone",
                        m.atoms[a as usize]
                    ));
                }
            }
        }
        below.push(q);
        cur = m.tmpls[q as usize].parent;
    }
    None
}

pub(in crate::derive) fn chain_tokens(m: &Model, tm: TmplId) -> Vec<Tok> {
    let mut seen: FxHashSet<Tok> = FxHashSet::default();
    let mut stack = Vec::new();
    stack.extend(m.tmpl_toks(tm));
    let mut out = Vec::new();
    while let Some(t) = stack.pop() {
        let Some(&pn) = m.proto_node.get(&t) else {
            continue;
        };
        for p in m.nodes[pn as usize].pts.to_sorted() {
            if seen.insert(p) {
                out.push(p);
                stack.push(p);
            }
        }
    }
    out
}

/// DEC 250 (Q2): every object of template `tm` has a chain on which the
/// collapsed `ObjectProto` token is `%Object.prototype%` and nothing else:
/// a class (a literal shape or a declared class) whose prototypes are
/// program class prototypes with no native parent and no `extends`
/// expression, ending at the static seed. A literal (`__proto__` member),
/// `Object.create(p)`, `new f()` (`f.prototype`) or a [[Prototype]] write
/// (`super_relink`) can give the token any builtin prototype, add-open ones
/// (`Map.prototype`, `Array.prototype` under a name) included.
pub(in crate::derive) fn plain_chain(m: &Model, tm: TmplId) -> bool {
    if !matches!(m.tmpls[tm as usize].kind, TmplKind::Class { .. }) {
        return false;
    }
    if m.tmpl_toks(tm).iter().any(|t| m.super_relink.contains(t)) {
        return false;
    }
    chain_tokens(m, tm)
        .iter()
        .all(|&p| match &m.toks[p as usize] {
            TokKind::ObjectProto => true,
            TokKind::Proto(c) => {
                let c = &m.tmpls[*c as usize];
                c.native_parent.is_none() && c.parent_value.is_none()
            }
            _ => false,
        })
}

/// The native root of `tm` (DEC 251 flip regression A): the first class
/// along its linked chain (`tm`, then `tmpls[].parent`) whose instance a
/// native constructor births: a native parent without a summary, or an
/// ancestor whose evaluated `extends` is not one class (E11, e.g. `class Own
/// extends RegExp`). Every instance of the chain is then that native exotic
/// object, never a class layout, so no template below the root is
/// fixed-layout or prefix-stable.
pub(in crate::derive) fn native_root(m: &Model, tm: TmplId) -> Option<String> {
    let name = |c: TmplId| {
        m.tok_index
            .get(&TokKind::Obj(c, NO_CTX))
            .map_or_else(|| format!("#{c}"), |&t| m.tok_name(t))
    };
    let mut cur = Some(tm);
    for _ in 0..=m.tmpls.len() {
        let c = cur?;
        let tpl = &m.tmpls[c as usize];
        if let Some((_, n)) = &tpl.native_parent {
            if !crate::builtins::native_parent_summarized(n) {
                return Some(if c == tm {
                    "E21 native parent without a summary".into()
                } else {
                    format!(
                        "E21 native parent without a summary on ancestor {}",
                        name(c)
                    )
                });
            }
        }
        if c != tm
            && m.tmpl_toks(c)
                .iter()
                .filter_map(|t| m.hard.get(t))
                .any(|(k, _)| matches!(k, Hard::E11ReflectConstruct))
        {
            return Some(format!(
                "E21 native parent: ancestor {} is born by a native constructor (E11)",
                name(c)
            ));
        }
        cur = tpl.parent;
    }
    Some("E21 native parent: cyclic parent chain".into())
}

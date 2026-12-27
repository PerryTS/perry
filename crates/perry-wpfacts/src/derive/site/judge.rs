use super::*;

pub(in crate::derive) fn judge(
    m: &Model,
    by_id: &FxHashMap<TmplId, &TemplateFacts>,
    runtime: &FxHashSet<FnIdx>,
    s: &crate::r#gen::ReadSite,
    key: &str,
    toks: &[Tok],
    prim: u16,
    top_recv: NodeId,
) -> (Vec<String>, bool, Verdict, bool, FxHashMap<FnIdx, String>) {
    if let Access::Set { strict, .. } = s.access {
        return judge_store(m, by_id, s, key, toks, prim, strict);
    }
    if s.value_call {
        let top = toks.contains(&TOP);
        // S8 (`ReadSite::global_get`): an `undefined` / `null` callee of
        // the [[Get]] is the throw arm (ReferenceError when absent,
        // 9.1.1.2.6; TypeError, 7.3.14): nothing is called (CWN
        // 2026-11-16: an always-throwing arm counts as proven). The other
        // values are the callee set.
        let throws = s.global_get && prim & (prim::UNDEF | prim::NULL) != 0;
        let prim = if s.global_get {
            prim & !(prim::UNDEF | prim::NULL)
        } else {
            prim
        };
        if throws && prim == 0 && !top && toks.iter().all(|&t| m.closed_marker(t)) {
            let arms = vec!["ReferenceError (absent global)".to_string()];
            return (arms, false, Verdict::PerKind, true, FxHashMap::default());
        }
        if prim == 0 && toks.iter().all(|&t| m.closed_marker(t)) {
            return (Vec::new(), false, Verdict::Dead, true, FxHashMap::default());
        }
        if !m.unit_mode {
            if let Some(name) = intrinsic_callee(m, toks, prim) {
                if !m.unseen_builtin_writer() {
                    return (
                        vec![name],
                        false,
                        Verdict::IntrinsicCall,
                        true,
                        FxHashMap::default(),
                    );
                }
                let why =
                    "intrinsic callee: unknown code holds the realm and may replace the member";
                return (
                    Vec::new(),
                    false,
                    Verdict::No(why.into()),
                    true,
                    FxHashMap::default(),
                );
            }
        }
        return match callee_set(m, runtime, toks, prim, top_recv) {
            Ok(t) if t.len() == 1 => (Vec::new(), top, Verdict::T0Mono, true, t),
            Ok(t) => (Vec::new(), top, Verdict::T0Set, true, t),
            Err(why) => (
                Vec::new(),
                top,
                Verdict::No(why),
                true,
                FxHashMap::default(),
            ),
        };
    }
    // An Array's and a String's `length` is a non-configurable own data
    // property (a String's is its UTF-16 count): no prototype or
    // definition can override it. Unlike T0 it names no layout slot or body.
    if !s.is_call && key == "length" {
        if let Some(receivers) = own_length(m, toks, prim) {
            return (
                receivers,
                false,
                Verdict::OwnLength,
                true,
                FxHashMap::default(),
            );
        }
        if let Some(receivers) = indexed_length(m, s, toks, prim) {
            return (
                receivers,
                false,
                Verdict::NativeMember,
                true,
                FxHashMap::default(),
            );
        }
    }
    // The intrinsic member of one builtin family. Like OwnLength it names
    // no layout slot or body. A write onto a builtin prototype that alone
    // keeps it from the site is the site's reason.
    // HOSTSURF §2.3: a provider member on host receivers.
    let op = match s.is_call {
        true => crate::host::verdict::Op::Call,
        false => crate::host::verdict::Op::Read,
    };
    if let Some((v, receivers)) = crate::host::verdict::site(m, s.key, op, toks, prim) {
        return (receivers, false, v, true, FxHashMap::default());
    }
    let native_why = match native_member(m, s, toks, prim) {
        Ok(receivers) => {
            return (
                receivers,
                false,
                Verdict::NativeMember,
                true,
                FxHashMap::default(),
            );
        }
        Err(why) => why,
    };
    // A host object's member (console, the stdio streams): the runtime's
    // own native until a store reaches the key (`builtins::host_native`,
    // the predicate the solver's host calls and loads read).
    // R9READ10: a nullish value beside the builtin namespaces is the
    // read's TypeError arm (13.3.2.1, 7.3.2 GetV: ToObject(undefined /
    // null) throws, 7.1.18); the namespaces' arm stays the realm's member.
    // The site is then decided per kind (PerKind: no claim, generic read).
    let nn = prim & (crate::model::prim::NULL | crate::model::prim::UNDEF);
    if let Some(r) = host_member(m, s, toks, prim & !nn) {
        return match r {
            Ok(mut receivers) if nn != 0 => {
                if nn & crate::model::prim::UNDEF != 0 {
                    receivers.push("primitive:undefined (TypeError)".into());
                }
                if nn & crate::model::prim::NULL != 0 {
                    receivers.push("primitive:null (TypeError)".into());
                }
                (
                    receivers,
                    false,
                    Verdict::PerKind,
                    true,
                    FxHashMap::default(),
                )
            }
            Ok(receivers) => (
                receivers,
                false,
                Verdict::NativeMember,
                true,
                FxHashMap::default(),
            ),
            Err(why) => (
                Vec::new(),
                false,
                Verdict::No(why),
                true,
                FxHashMap::default(),
            ),
        };
    }
    if let Some(receivers) = ns_export(m, s, toks, prim) {
        return (
            receivers,
            false,
            Verdict::NsExport,
            true,
            FxHashMap::default(),
        );
    }
    let mut receivers = Vec::new();
    let mut top = false;
    let mut verdict: Option<Verdict> = None;
    let mut slots: Vec<Option<u32>> = Vec::new();
    // Receivers read by an own data lookup or `undefined` (OwnDataOrAbsent).
    let mut own_or_absent = 0usize;
    // A slot in `slots` that is not a definite own data field: one a
    // private-name lookup reads (not [[Get]]), or a declared / reserved
    // slot that may hold the hole.
    let mut not_definite_slot = false;
    let mut fixed_shape = true;
    // Rule A (ONCHANGE3): a call receiver read by its born-with own slot,
    // and one read on the chain. Both together stay generic (owner
    // 2026-11-15: mixed sites are unproven).
    let (mut born_own, mut chain_read) = (false, false);
    // A call: the nodes whose values the lookups give.
    let mut callee: Vec<NodeId> = Vec::new();
    // Reads of a class object's constant static (3.4).
    let mut statics = 0usize;
    // ACCSITE1 P2: the getter each receiver's lookup ends at.
    let mut acc: Vec<Tok> = Vec::new();
    // R9READ6: receivers decided by their builtin family's intrinsic member
    // (`native_arm`), and call receivers whose chain lacks the key (the
    // TypeError arm of calling `undefined`).
    let (mut native_arms, mut throw_arms) = (0usize, 0usize);
    // OHOP: call receivers that read `%Object.prototype%`'s intrinsic
    // method (`object_proto_member`), counted in `native_arms` too.
    let mut objproto_arms = 0usize;
    // PROXY3: receivers that are modeled Proxy objects (`Verdict::ProxyTrap`).
    let mut traps = 0usize;
    for &t in toks {
        match &m.toks[t as usize] {
            TokKind::Proxy(_) => {
                receivers.push(m.tok_name(t));
                traps += 1;
            }
            TokKind::Top => {
                top = true;
                verdict.get_or_insert_with(|| {
                    if m.explain {
                        Verdict::No(format!(
                            "receiver from unmodeled code (TOP) <- {}",
                            m.top_origin(top_recv)
                        ))
                    } else {
                        Verdict::No("receiver from unmodeled code (TOP)".into())
                    }
                });
            }
            // A closed function's parameter marker (decision 13): what
            // its callers pass is the stand-ins beside it; the marker
            // only records the uses for its contract. A published method's
            // receiver marker with published receivers too (DECISIONS 107).
            TokKind::Obj(..) if m.closed_marker(t) => {}
            // Any other marker stands for another unit's values with
            // nothing beside it (DECISIONS 119): it reads as ⊤.
            TokKind::Obj(..) if m.is_marker(t) => {
                top = true;
                receivers.push(m.tok_name(t));
                verdict.get_or_insert(Verdict::No(
                    "receiver is another unit's value (marker)".into(),
                ));
            }
            TokKind::Obj(tm, _) => {
                let Some(tf) = by_id.get(tm) else {
                    receivers.push(m.tok_name(t));
                    if !s.is_call && key == "length" && args_own_length(m, t, s.key) {
                        own_or_absent += 1;
                        continue;
                    }
                    // An array the program stores no named key on reads
                    // `undefined` under a key its chain lacks.
                    if !s.is_call && array_absent(m, t, key, s.key) {
                        own_or_absent += 1;
                        continue;
                    }
                    // An array whose own keys are data (a stored named key,
                    // an index, `length`) and whose chain lacks the key past
                    // it: an own data value or `undefined`.
                    if !s.is_call && json_chain_array(m, t, key, s.key) {
                        own_or_absent += 1;
                        continue;
                    }
                    if !s.is_call && json_own_or_absent(m, t, key, s.key) {
                        own_or_absent += 1;
                        if m.json_relink.contains(&t)
                            && json_relink_closed(m, t, key, s.key) == Ok(true)
                        {
                            receivers
                                .push("json: [[Prototype]] chain ends at null (undefined)".into());
                        }
                        continue;
                    }
                    match native_arm(m, s, t, key) {
                        Some(true) => native_arms += 1,
                        Some(false) => throw_arms += 1,
                        None => {
                            verdict.get_or_insert_with(|| {
                                Verdict::No(not_unit_why(m, t, key, s.key, s.is_call))
                            });
                        }
                    }
                    continue;
                };
                receivers.push(tf.display.clone());
                // Rule C: each evaluation of the class is its own private
                // brand; the template's slot is not this evaluation's.
                if m.tmpls[*tm as usize].per_evaluation && m.is_private_atom(s.key) {
                    verdict.get_or_insert(Verdict::No("per class evaluation".into()));
                    continue;
                }
                if !tf.prefix_stable {
                    if !s.is_call {
                        if let Some(slot) = private_own_slot(m, tf, t, key, s.key) {
                            slots.push(Some(slot));
                            not_definite_slot = true;
                            // This proves one slot, not a fixed full layout.
                            fixed_shape = false;
                            continue;
                        }
                    }
                    // OWNABS1: a layout that is not stable only through HARD
                    // marks (no escape, a stable chain) still answers the
                    // token claim of a read: each receiver whose own marks
                    // store no value (`own_data_or_absent_why`: deletes and
                    // named data definitions, `hard_unseeded`) holds the key
                    // as own data or not at all (ECMA-262 10.1.10, 10.1.8.1).
                    // The claim names no slot: the read keeps the shape
                    // lookup (a delete moves later slots at run time).
                    if !s.is_call
                        && tf.escape.is_none()
                        && tf.chain.is_none()
                        && own_data_or_absent_tok(m, t, key, s.key)
                    {
                        own_or_absent += 1;
                        fixed_shape = false;
                        continue;
                    }
                    let why = if let Some(e) = &tf.escape {
                        format!("escape: {e}")
                    } else if let Some(h) = &tf.hard {
                        format!("hard: {h}")
                    } else {
                        format!("chain: {}", tf.chain.clone().unwrap_or_default())
                    };
                    verdict.get_or_insert(Verdict::No(why));
                    continue;
                }
                if !tf.fixed_layout {
                    fixed_shape = false;
                }
                if s.is_call {
                    match lookup_holders(m, tf, t, key, s.key) {
                        Ok(hs) => {
                            for (h, n) in hs {
                                if h == t && m.born_with.contains(&(t, s.key)) {
                                    born_own = true;
                                } else if h != t {
                                    chain_read = true;
                                }
                                callee.push(n);
                            }
                        }
                        // R9READ6: no holder on the chain and none can
                        // appear (the `absent_key` walk: own field node, computed stores,
                        // accessors, the chain): GetValue gives `undefined`, Call
                        // throws (7.3.14): the receiver's TypeError arm.
                        // OHOP: no program holder on the chain, which ends
                        // at `%Object.prototype%` holding the key as its
                        // intrinsic method (`object_proto_member`): GetValue
                        // reads the realm's method (10.1.8.1).
                        Err(_) if object_proto_member(m, tf, t, key, s.key) => {
                            native_arms += 1;
                            objproto_arms += 1;
                        }
                        Err(_) if instance_absent(m, tf, t, key, s.key) => throw_arms += 1,
                        // R9READ11: a key the instance gains by a store that
                        // may not run (a conditional store in a method, a
                        // copy after birth) and that its chain lacks
                        // (`own_data_or_absent`: no accessor, escape, hard
                        // operation or descriptor define on it, nothing on
                        // the chain or on Object.prototype; the computed-key
                        // refusal above came first): OrdinaryGet (10.1.8.1)
                        // reads the own data property, whose values are the
                        // field's (every store of the key on the token), or
                        // `undefined`, and the call throws a TypeError
                        // (13.3.6.2, 7.3.14): the field's callees plus the
                        // TypeError arm; the site stays generic.
                        Err(why)
                            if why == "key not a definite birth field"
                                && own_data_or_absent(m, tf, t, key, s.key) =>
                        {
                            if let Some(&n) = m.fields.get(&(t, s.key)) {
                                callee.push(n);
                            }
                            throw_arms += 1;
                        }
                        Err(why) => {
                            // Diagnostic (off: one flag read): the refused arm.
                            if why_indexed() {
                                eprintln!(
                                    "WHY_ARM @{} {} .{key} call: {why} unwritten={} absent_key={}",
                                    s.byte_offset,
                                    m.tok_name(t),
                                    key_unwritten(m, tf, key, s.key),
                                    absent_key(m, t, key, s.key)
                                );
                            }
                            verdict.get_or_insert(Verdict::No(why));
                        }
                    }
                    continue;
                }
                let row = tf
                    .fields
                    .iter()
                    .find(|f| f.is(key, m.is_private_atom(s.key)));
                // No store names the key: a row only a read made, or none.
                let unwritten = key_unwritten(m, tf, key, s.key);
                match row {
                    Some(f)
                        if (f.definite || f.declared || f.reserved)
                            && f.data_field
                            && f.slot.is_some() =>
                    {
                        // A declared or reserved slot may hold the hole
                        // (the key absent: [[Get]] goes on up the chain).
                        not_definite_slot |= !f.definite;
                        slots.push(f.slot)
                    }
                    Some(f) if !f.data_field => match accessor_one(m, t, s.key, false) {
                        // An own data property shadows the getter (10.1.8.1).
                        Ok(AccOne::Fn(_)) if may_own_data_key(m, *tm, s.key) => {
                            verdict.get_or_insert(Verdict::No(
                                "read: an instance may own the key".into(),
                            ));
                        }
                        Ok(AccOne::Fn(x)) => acc.push(x),
                        _ => {
                            verdict.get_or_insert(Verdict::No("accessor key (E25)".into()));
                        }
                    },
                    // An absent key is one outcome, as one slot is: the
                    // read gives `undefined` (`None` in `slots`).
                    // (`fixed_layout`: the `None` slot names the full layout.)
                    _ if tf.fixed_layout && instance_absent(m, tf, t, key, s.key) => {
                        slots.push(None)
                    }
                    _ if own_data_or_absent(m, tf, t, key, s.key) => own_or_absent += 1,
                    // Rule B3: a key the object never holds as its own (no
                    // store names it, no computed key may hold it: the
                    // `lookup` walk) is read where calls find it: OrdinaryGet
                    // (ECMA-262 10.1.8.1) climbs the stable chain to the first
                    // holder. Proven when every holder is a program class
                    // prototype whose own member is constant (15.7.14), the
                    // same read as one on the prototype itself. The layout
                    // need not be fixed (R9BIRTH5): OrdinaryGet stops at the
                    // first object that has the key itself, so keys the
                    // instance gains after birth that are not this key do not
                    // move the holder; `unwritten` and the walk (no named,
                    // computed or assign/define store may give the instance or
                    // a link below the holder the key) keep it the holder.
                    _ if unwritten
                        && lookup_holders(m, tf, t, key, s.key).is_ok_and(|hs| {
                            !hs.is_empty()
                                && hs.iter().all(|&(h, _)| match &m.toks[h as usize] {
                                    // R9BIRTH6: or a key a settled top-level
                                    // store added (`present_from_start`): the
                                    // field holds every value stored there.
                                    TokKind::Proto(tm) => {
                                        by_id.get(tm).is_some_and(|pf| {
                                            pf.proto_consts.iter().any(|k| k == key)
                                        }) || (m.settled_proto.contains_key(&(*tm, s.key))
                                            && present_from_start(m, h, s.key)
                                            && !m
                                                .accessor_keys
                                                .get(&h)
                                                .is_some_and(|ks| m.accessor_key_in(ks, s.key)))
                                    }
                                    _ => false,
                                })
                        }) =>
                    {
                        statics += 1
                    }
                    // An inherited accessor (ACCSITE1 S5), when no instance
                    // owns the key as data (10.1.8.1 step 1 finds that first).
                    Some(_) | None
                        if !may_own_data_key(m, *tm, s.key)
                            && matches!(accessor_one(m, t, s.key, false), Ok(AccOne::Fn(_))) =>
                    {
                        if let Ok(AccOne::Fn(x)) = accessor_one(m, t, s.key, false) {
                            acc.push(x);
                        }
                    }
                    Some(_) | None => {
                        // Diagnostic (off: one flag read): the refused arm.
                        if why_indexed() {
                            eprintln!(
                                "WHY_ARM @{} {} .{key} read: row={:?} unwritten={unwritten} fixed={} absent_key={} own_or_absent={}",
                                s.byte_offset,
                                m.tok_name(t),
                                row.map(|f| (
                                    f.writers_ctor,
                                    f.writers_post,
                                    f.definite,
                                    f.declared,
                                    f.data_field,
                                    tf.birth_keys.contains(&f.key)
                                )),
                                tf.fixed_layout,
                                absent_key(m, t, key, s.key),
                                own_data_or_absent(m, tf, t, key, s.key)
                            );
                            for w in m
                                .writers
                                .get(&(*tm, s.key))
                                .iter()
                                .flat_map(|w| w.post.iter())
                            {
                                eprintln!(
                                    "WHY_ARM_W @{} named post {}",
                                    s.byte_offset,
                                    m.stores.get(*w as usize).map_or("?", |x| x.desc.as_str())
                                );
                            }
                            for (w, k) in m.any_writers.get(tm).iter().flat_map(|w| w.post.iter()) {
                                if m.any_store_may_name(*tm, *w, *k, s.key) {
                                    eprintln!(
                                        "WHY_ARM_W @{} any post {} fn={} m={} loop={:?} key={:?} shape={:?}",
                                        s.byte_offset,
                                        m.stores.get(*w as usize).map_or("?", |x| x.desc.as_str()),
                                        m.stores
                                            .get(*w as usize)
                                            .and_then(|x| m.funcs.get(x.func as usize))
                                            .map_or("?", |f| f.name.as_str()),
                                        m.stores.get(*w as usize).map_or(0, |x| x.module),
                                        m.stores.get(*w as usize).map(|x| x.in_loop),
                                        k,
                                        match k {
                                            crate::model::Key::Any(i) => m
                                                .key_shapes
                                                .get(*i as usize)
                                                .map(|x| (x.globs.clone(), x.free.len())),
                                            _ => None,
                                        }
                                    );
                                }
                            }
                        }
                        // Not a definite birth field: a prototype member
                        // or a key added after birth.
                        verdict.get_or_insert(Verdict::No("key not a definite birth field".into()));
                    }
                }
            }
            // A class object: the key is one of its constant statics (3.4).
            // A static it inherits is not proven (the class objects' chain is
            // not modeled).
            // FLOOR5A: a call on a function value (a program function of
            // any body kind, a bound function, a class object, a builtin
            // method value) of a key only `%Object.prototype%` holds on its
            // chain (`builtins::fn_object_proto_member`), with no write of
            // the key onto a builtin prototype (where the model's builtin
            // prototypes collapse) or through ⊤: GetValue reads the realm's
            // method (10.1.8.1), an Object.prototype arm as OHOP's.
            TokKind::Func(..)
            | TokKind::Bound(_)
            | TokKind::ClassObj(_)
            | TokKind::BuiltinFn(_)
                if s.is_call
                    && crate::builtins::fn_object_proto_member(m, t, s.key)
                    && object_proto_unwritten(m, s.key)
                    && builtin_protos_unwritten(m, None, s.key).is_ok() =>
            {
                receivers.push(m.tok_name(t));
                native_arms += 1;
                objproto_arms += 1;
            }
            TokKind::ClassObj(tm) => {
                receivers.push(m.tok_name(t));
                // Rule C: each evaluation is its own class object.
                if m.tmpls[*tm as usize].per_evaluation {
                    verdict.get_or_insert(Verdict::No("per class evaluation".into()));
                    continue;
                }
                let constant = by_id
                    .get(tm)
                    .is_some_and(|tf| tf.statics.iter().any(|k| k == key));
                let n = m.fields.get(&(t, s.key)).copied();
                match n {
                    Some(n) if constant && s.is_call => callee.push(n),
                    Some(_) if constant => statics += 1,
                    _ => {
                        verdict.get_or_insert(Verdict::No(
                            "not a constant static of the class (3.4)".into(),
                        ));
                    }
                }
            }
            // A program class's prototype object: the key is one of its own
            // constant members (15.7.14, `constant_proto_members`). A member
            // it inherits is not proven here.
            TokKind::Proto(tm) if by_id.contains_key(tm) => {
                receivers.push(m.tok_name(t));
                let constant = by_id
                    .get(tm)
                    .is_some_and(|tf| tf.proto_consts.iter().any(|k| k == key));
                let n = m.fields.get(&(t, s.key)).copied();
                match n {
                    Some(n) if constant && s.is_call => callee.push(n),
                    Some(_) if constant => statics += 1,
                    _ => {
                        verdict.get_or_insert(Verdict::No(
                            "not a constant own member of the class prototype (15.7.14)".into(),
                        ));
                    }
                }
            }
            // R9READ10: the own `length` of a builtin function value, a
            // Number no program operation reached (`builtin_fn_own_length`,
            // 20.2.4.1): the intrinsic member of its kind; no user code runs.
            TokKind::Builtin(_) | TokKind::BuiltinFn(_)
                if !s.is_call && crate::builtins::builtin_fn_own_length(m, t, s.key) =>
            {
                receivers.push(m.tok_name(t));
                native_arms += 1;
            }
            // R9READ11: a call of a `Function.prototype` method (`F.call(
            // x )`) on a builtin method value: the realm's method of
            // %Function.prototype% (10.3.4: its [[Prototype]]; 20.2.3.3
            // `call`), no own key, no write of the key onto a builtin
            // prototype (where the model's builtin prototypes collapse) or
            // through ⊤. The callee is that builtin; the site stays generic.
            TokKind::BuiltinFn(_)
                if s.is_call
                    && crate::builtins::builtin_fn_proto_method(m, t, s.key)
                    && object_proto_unwritten(m, s.key)
                    && builtin_protos_unwritten(m, None, s.key).is_ok() =>
            {
                receivers.push(m.tok_name(t));
                native_arms += 1;
            }
            // R9READ11: a read of a member of `Array.prototype` taken as a
            // value (`Array.prototype.slice`: `builtins::builtin_proto_value`
            // gives its `NativeProto` token): %Array.prototype% is an Array
            // exotic object (23.1.3) holding the realm's Array methods as own
            // data; the member is the described one when no receiver holds
            // a program-made own key (`native_own_free`) and no builtin
            // prototype is written under the key (`builtin_protos_unwritten`,
            // where a write through the value lands: `native_proto_alias`).
            // A read only: the site stays generic (PerKind, no claim).
            TokKind::NativeProto(_, Some(crate::model::BuiltinNs::Array))
                if !s.is_call
                    && !m.unit_mode
                    && !m.unseen_builtin_writer()
                    && crate::builtins::native_described(
                        m,
                        crate::builtins::NativeFamily::Array,
                        &m.atoms[s.key as usize],
                        false,
                    )
                    && native_own_free(m, crate::builtins::NativeFamily::Array, t, s.key)
                    && builtin_protos_unwritten(
                        m,
                        Some(crate::builtins::NativeFamily::Array),
                        s.key,
                    )
                    .is_ok() =>
            {
                receivers.push(m.tok_name(t));
                native_arms += 1;
            }
            // R9READ9: a read of a key a builtin function value and its
            // chain lack (`builtins::builtin_value_absent`), with no write of
            // the key onto `Object.prototype` (where the model's builtin
            // prototypes collapse) or through ⊤: `undefined` (10.1.8.1).
            //
            // R9READ10: for a call `o.k( … )` that `undefined` is the
            // callee and the call throws a TypeError (13.3.6.2
            // EvaluateCall: IsCallable(undefined) is false, 7.3.14): the
            // receiver's TypeError arm, as for an instance whose chain lacks
            // the key (`instance_absent`); the other arms' callees are
            // checked below and the site stays generic (CWN 2026-11-16: an
            // always-TypeError arm counts as proven).
            TokKind::Builtin(_) | TokKind::BuiltinFn(_)
                if crate::builtins::builtin_value_absent(m, t, s.key)
                    && object_proto_unwritten(m, s.key)
                    && builtin_protos_unwritten(m, None, s.key).is_ok() =>
            {
                receivers.push(m.tok_name(t));
                if s.is_call {
                    throw_arms += 1;
                } else {
                    own_or_absent += 1;
                }
            }
            // SITEB1: the global object's own data property the realm
            // declares, unwritten (`builtins::global_declared_unwritten`):
            // its [[Get]] reads the realm's value (10.1.8.1); for a call that
            // value is the callee, whose set is checked below. A read only
            // decides the arm: the site stays generic (PerKind, no claim).
            TokKind::Builtin(_) if crate::builtins::global_declared_unwritten(m, t, s.key) => {
                receivers.push(m.tok_name(t));
                native_arms += 1;
            }
            // R-GLOBAL-ACCESSOR-READ: the global object's own accessor the
            // realm declares, with a declared getter, that no definition or
            // delete replaced (`builtins::global_declared_accessor_unreplaced`;
            // a [[Set]] runs its setter and keeps it): [[Get]] calls the
            // realm's getter (10.1.8.1), codegen's guarded accessor arm. A
            // read only decides the arm: the site stays generic (PerKind).
            TokKind::Builtin(_)
                if crate::builtins::global_declared_accessor_unreplaced(m, t, s.key) =>
            {
                receivers.push(m.tok_name(t));
                native_arms += 1;
            }
            // BFRECV1: a call `ns.k( … )` on a module namespace exotic object
            // of the program's own modules, under a name that resolves to one
            // binding (`resolve_export`, ResolveExport 16.2.1.6.3: never
            // ambiguous): [[Get]] gives that binding's current value
            // (GetBindingValue, 10.4.6.8), which no [[Set]] or
            // [[DefineOwnProperty]] of the namespace changes (10.4.6.6/9). The
            // callee is the binding's field, checked below as any other
            // member's value (13.3.6.2 EvaluateCall: `this` is the namespace).
            TokKind::ModNs(_) if s.is_call && ns_call_binding(m, t, s.key).is_some() => {
                receivers.push(m.tok_name(t));
                callee.extend(ns_call_binding(m, t, s.key));
            }
            // FNPROTO1: a read or call on a program function value or a
            // bound one (`builtins::program_fn_chain_member`) of a key its
            // own keys lack: a method of %Function.prototype% (`f.bind(
            // this )`, `f.call( x )`) is the realm's method, a key the
            // chain lacks is `undefined` (10.1.8.1), with no write of the
            // key onto a builtin prototype (where the model's builtin
            // prototypes collapse) or through ⊤. A method read is a native
            // arm (the site stays generic); an absent call is the
            // TypeError arm (13.3.6.2 EvaluateCall, 7.3.14), as for a
            // builtin function value (R9READ10).
            TokKind::Func(..) | TokKind::Bound(_)
                if crate::builtins::program_fn_chain_member(m, t, s.key).is_some()
                    && object_proto_unwritten(m, s.key)
                    && builtin_protos_unwritten(m, None, s.key).is_ok() =>
            {
                receivers.push(m.tok_name(t));
                match crate::builtins::program_fn_chain_member(m, t, s.key) {
                    Some(true) => native_arms += 1,
                    _ if s.is_call => throw_arms += 1,
                    _ => own_or_absent += 1,
                }
            }
            other => {
                receivers.push(m.tok_name(t));
                let _ = other;
                verdict.get_or_insert(Verdict::No("receiver is a builtin/function value".into()));
            }
        }
    }
    // A closed marker names no receiver: its callers' values sit beside it.
    // With nothing beside it no receiver flows, and a proof names the
    // receivers it is over (the value-call rule, `callee_set`).
    let none = toks.iter().all(|&t| m.closed_marker(t));
    // The primitives beside the objects: the operation's own dispatch on
    // each value's kind (7.3.2 GetV, 7.1.18 ToObject). A nullish value
    // names its TypeError arm; a String, Number or Boolean reads its
    // family, where the key is absent (`family_absent`): the outcome of an
    // absent key (`undefined`), one more own-data-or-absent receiver or
    // the `None` slot. A call on one of them reads `undefined` there and
    // throws: its TypeError arm.
    if !none && prim != 0 && verdict.is_none() {
        match beside_prims(m, key, s.key, prim, s.is_call) {
            Ok((r, absent)) => {
                receivers.extend(r);
                // R9READ6: beside constant chain members the primitive's
                // absent outcome is one more decided arm (PerKind below).
                if absent && own_or_absent > 0 {
                    own_or_absent += 1;
                } else if absent {
                    slots.push(None);
                }
            }
            Err(w) => {
                verdict = Some(Verdict::No(format!(
                    "primitive beside an object (key not absent on its family) {}: {w}",
                    crate::model::prim::name(prim)
                )))
            }
        }
    }
    let mut seen_r: FxHashSet<String> = FxHashSet::default();
    receivers.retain(|r| seen_r.insert(r.clone()));
    if none && prim == 0 {
        verdict.get_or_insert(Verdict::Dead);
    }
    if none && prim != 0 {
        use crate::model::prim::{NULL, UNDEF};
        if prim & !(NULL | UNDEF) == 0 {
            verdict.get_or_insert(Verdict::Throws);
        }
        if !s.is_call {
            if let Some(r) = prim_absent(m, key, s.key, toks, prim) {
                receivers.extend(r);
                verdict.get_or_insert(Verdict::OwnDataOrAbsent);
            }
        }
        // R9READ10 with no object beside the primitives: a call on a
        // String, Number or Boolean whose family lacks the key
        // (`beside_prims`) reads `undefined` there (10.1.8.1) and throws
        // calling it (13.3.6.2 EvaluateCall, 7.3.14), after its arguments,
        // so not `Throws`; a nullish one throws in ToObject (7.1.18). Each
        // kind is its TypeError arm, as beside an object: PerKind
        // (count-only, no claim).
        if s.is_call {
            if let Ok((r, _)) = beside_prims(m, key, s.key, prim, true) {
                receivers.extend(r);
                verdict.get_or_insert(Verdict::PerKind);
            }
        }
        verdict.get_or_insert(Verdict::No("primitive receiver".into()));
    }
    if born_own && chain_read {
        verdict.get_or_insert(Verdict::No(
            "mixed: born-with own slot and chain receivers".into(),
        ));
    }
    // PROXY3: only modeled Proxy objects: the trap verdict. Beside any other
    // receiver or a primitive the site is not decided by one rule.
    //
    // PROXY9 (owner 2026-11-17): beside `undefined` / `null` only, the site
    // is still the trap verdict: there GetV's ToObject throws the TypeError
    // (7.3.2, 7.1.18), the always-throws arm `beside_prims` named above. The
    // emitted operation stays the generic one, which throws it as node does.
    if traps > 0 {
        use crate::model::prim::{NULL, UNDEF};
        verdict.get_or_insert(if traps == toks.len() && prim & !(NULL | UNDEF) == 0 {
            Verdict::ProxyTrap
        } else {
            Verdict::No("mixed: Proxy and other receivers".into())
        });
    }
    let mut targets = FxHashMap::default();
    let verdict = match verdict {
        Some(v) => v,
        // OHOP: every object receiver is a program object whose [[Get]]
        // reads `%Object.prototype%`'s intrinsic method, and nothing else
        // flows (no throw arm, no other callee, no primitive but a nullish
        // one, whose RequireObjectCoercible TypeError is the read's own
        // first step, 13.3.2.1 / 7.1.18, as `nullish_arms` beside a
        // family): the intrinsic member of the Object family.
        None if s.is_call
            && objproto_arms > 0
            && objproto_arms == native_arms
            && throw_arms == 0
            && callee.is_empty()
            && prim & !(crate::model::prim::NULL | crate::model::prim::UNDEF) == 0 =>
        {
            Verdict::NativeMember
        }
        // R9READ6: a call where some receiver runs its family's intrinsic
        // or throws: the bodies the others reach must still be a closed
        // set; the site stays generic (no `method_calls` target).
        None if s.is_call && native_arms + throw_arms > 0 => {
            callee.sort_unstable();
            callee.dedup();
            let mut ts: Vec<Tok> = callee
                .iter()
                .flat_map(|&n| m.nodes[n as usize].pts.to_sorted())
                .collect();
            ts.sort_unstable();
            ts.dedup();
            let p = callee.iter().fold(0, |p, &n| p | m.nodes[n as usize].prim);
            // R9READ11: beside a TypeError arm an `undefined` / `null`
            // callee is that arm (7.3.14 Call: IsCallable false throws).
            let p = if throw_arms > 0 {
                p & !(crate::model::prim::UNDEF | crate::model::prim::NULL)
            } else {
                p
            };
            let top_node = callee
                .iter()
                .copied()
                .find(|&n| m.nodes[n as usize].pts.contains_tok(TOP))
                .unwrap_or(top_recv);
            if callee.is_empty() {
                Verdict::PerKind
            } else {
                match callee_set(m, runtime, &ts, p, top_node) {
                    Ok(_) => Verdict::PerKind,
                    Err(why) => Verdict::No(why),
                }
            }
        }
        None if s.is_call => {
            callee.sort_unstable();
            callee.dedup();
            let mut ts: Vec<Tok> = callee
                .iter()
                .flat_map(|&n| m.nodes[n as usize].pts.to_sorted())
                .collect();
            ts.sort_unstable();
            ts.dedup();
            let p = callee.iter().fold(0, |p, &n| p | m.nodes[n as usize].prim);
            let top_node = callee
                .iter()
                .copied()
                .find(|&n| m.nodes[n as usize].pts.contains_tok(TOP))
                .unwrap_or(top_recv);
            match callee_set(m, runtime, &ts, p, top_node) {
                Ok(t) => {
                    let one = t.len() == 1 && one_object_receiver(&receivers);
                    targets = t;
                    if one { Verdict::T0Mono } else { Verdict::T0Set }
                }
                Err(why) => Verdict::No(why),
            }
        }
        None if !acc.is_empty() => accessor_verdict(
            m,
            &mut acc,
            slots.len() + own_or_absent + statics + native_arms,
            &mut targets,
            false,
        ),
        // R9READ6: each receiver's [[Get]] decided by its own kind: an own
        // data slot or `undefined`, a constant member on its chain, the
        // intrinsic member of its family.
        None if native_arms > 0 => Verdict::PerKind,
        None if own_or_absent > 0 && statics > 0 => Verdict::PerKind,
        None if own_or_absent > 0 => Verdict::OwnDataOrAbsent,
        None if statics > 0 && !slots.is_empty() => Verdict::PerKind,
        None if statics > 0 => {
            if one_object_receiver(&receivers) {
                Verdict::T0Mono
            } else {
                Verdict::T0Set
            }
        }
        None => {
            let first = slots.first().copied().flatten();
            if slots.iter().all(|s| *s == first) {
                if one_object_receiver(&receivers) {
                    Verdict::T0Mono
                } else {
                    Verdict::T0Set
                }
            } else if !not_definite_slot && !m.is_private_atom(s.key) && !m.optimistic_json_key {
                // Each entry is one receiver's [[Get]] outcome (10.1.8.1):
                // `Some` a definite own data field (found first, whatever
                // the chain holds), `None` a key absent from the object and
                // its whole chain (`undefined`). Different slots, or a slot
                // beside an absent key, are still an own data value or
                // `undefined` on every receiver: the `own_or_absent` outcome.
                //
                // R-WORD-UNSTABLE / R-DEL-HOLE: the receiver set is closed.
                // Codegen selects the slot by class id and gives a template
                // whose objects carry none (a literal family: late keys, a
                // deleted key) the selector's default arm, which tests
                // nothing; with two such templates at different slots it
                // refuses the proof (`wpfacts_access::selector_order`). So
                // the default arm's object must really be that template's,
                // on its family: this verdict says so, and the runtime fact
                // check holds it to that (F4 admits such a class by the
                // family alone).
                Verdict::OwnDataOrAbsent
            } else {
                Verdict::No("slots differ across the receiver set".into())
            }
        }
    };
    let verdict = match (verdict, native_why) {
        (Verdict::No(_), Some(why)) => Verdict::No(why),
        (v, _) => v,
    };
    (receivers, top, verdict, fixed_shape, targets)
}

/// The nullish TypeError arm (13.3.2.1, 7.3.2 GetV) stays in the receiver
/// list but is not an object receiver: T0Mono vs T0Set is decided by the
/// object receivers alone (the same suffix test as lengths.rs).
pub(in crate::derive) fn one_object_receiver(receivers: &[String]) -> bool {
    receivers
        .iter()
        .filter(|r| !r.ends_with("(TypeError)"))
        .count()
        == 1
}

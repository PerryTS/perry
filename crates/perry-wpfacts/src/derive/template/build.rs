use super::*;

pub(in crate::derive) fn template_facts(
    writes: &crate::owner_writes::OwnerWrites<'_>,
    tm: TmplId,
    global: &Option<String>,
    objproto_hard: &Option<String>,
    star: Atom,
) -> TemplateFacts {
    let m = writes.model();
    // The template's own token (`derive` made it) and every birth-site
    // token: one layout.
    let ts = m.tmpl_toks(tm);
    m.charge_derive(1 + ts.len());
    let tpl = m.tmpls[tm as usize].clone();
    // Only code that may write a token beyond a builtin contract changes
    // its layout; a contract writes only what it states (Phase B).
    let escape = ts.iter().find_map(|&t| m.writer_escape_why(t));
    // R-LATE-SLOTS: the keys named stores write onto the template's objects
    // after birth, in the order of each key's first store site.
    let late_cand = late_candidates(m, tm, &tpl, &ts);
    // R-DEL-HOLE: a named delete of a key the layout holds (a birth or late
    // key) is no HARD mark (`Model::laid_out_delete`); of any other key it
    // is one in `Model::hard` (`Model::settle_deleted_keys`, read below as
    // any other mark). The list is in key text order (the model's set is
    // unordered for the facts: atom numbers follow the solve's order).
    let mut deleted: Vec<Atom> = m
        .deleted_keys
        .get(&tm)
        .map(|ks| ks.iter().copied().collect())
        .unwrap_or_default();
    deleted.sort_by(|a, b| m.atoms[*a as usize].cmp(&m.atoms[*b as usize]));
    // The settle step ran on this very state (`solve_fixpoint` ends on it):
    // a delete of a key outside the layout has its mark.
    debug_assert!(
        ts.iter().any(|t| m.hard.contains_key(t))
            || deleted
                .iter()
                .all(|a| tpl.birth_keys.contains(a) || late_cand.contains(a)),
        "R-DEL-HOLE: an unsettled delete of a key outside the layout of {}",
        tpl.display
    );
    let hard = ts
        .iter()
        .find_map(|t| m.hard.get(t))
        .map(|(k, r)| format!("{} {}", k.code(), m.reasons[*r as usize]))
        .or_else(|| {
            ts.iter().find_map(|&t| layout_exit(m, tm, t)).map(|a| {
                format!(
                    "definition on the layout key {} (layout exit)",
                    m.atoms[a as usize]
                )
            })
        });
    // The prototype chain must be stable: no HARD op or escape on any
    // prototype object, no accessor named after a birth key, no computed
    // accessor anywhere.
    let chain = chain_tokens(m, tm);
    let mut chain_problem: Option<String> = None;
    // DECISIONS 242(2,3): an accessor under any key on `Object.prototype`
    // reaches an object only through a key it does not own definitely
    // (`Template::chain_miss`), or through keys made by [[Set]] (a
    // constructor's `this.k =`). A literal's birth keys are defined
    // (CreateDataProperty): no prototype accessor runs for them.
    let set_born = match &tpl.kind {
        TmplKind::Lit { .. }
        | TmplKind::Class {
            literal_shape: true,
            ..
        } => false,
        _ => !tpl.birth_keys.is_empty(),
    };
    // DEC 250 (Q2): where the chain's collapsed prototype token is
    // `Object.prototype` only, an accessor under any key there stands under
    // `constructor` (the one key a program may define on it): only an open
    // miss, or a [[Set]]-born `constructor`, reaches it.
    let chain_miss = if plain_chain(m, tm) {
        tpl.chain_miss_open
            || set_born
                && tpl
                    .birth_keys
                    .iter()
                    .any(|&k| !crate::builtins::object_final_read(&m.atoms[k as usize]))
    } else {
        tpl.chain_miss || set_born
    };
    let objproto_tok = m.tok_index.get(&TokKind::ObjectProto).copied();
    let mut accessor_keys: Vec<Atom> = tpl.accessor_keys.clone();
    for t in &ts {
        if let Some(ks) = m.accessor_keys.get(t) {
            accessor_keys.extend(ks.iter().copied());
        }
    }
    for &p in &chain {
        if p == TOP {
            chain_problem.get_or_insert_with(|| "prototype from unmodeled code".into());
            continue;
        }
        if let Some((k, r)) = m.hard.get(&p) {
            chain_problem.get_or_insert_with(|| {
                format!(
                    "prototype {} {} {}",
                    m.tok_name(p),
                    k.code(),
                    m.reasons[*r as usize]
                )
            });
        }
        if p != m.tok_index[&TokKind::ObjectProto]
            && let Some(r) = m.writer_escape_why(p)
        {
            chain_problem
                .get_or_insert_with(|| format!("prototype {} escapes: {r}", m.tok_name(p)));
        }
        if let Some(ks) = m.accessor_keys.get(&p) {
            let unreached = Some(p) == objproto_tok && !chain_miss;
            accessor_keys.extend(ks.iter().copied().filter(|&k| !(unreached && k == star)));
        }
    }
    if let Some(r) = objproto_hard {
        chain_problem.get_or_insert_with(|| format!("Object.prototype {r}"));
    }
    if let Some(r) = global {
        chain_problem.get_or_insert_with(|| r.clone());
    }
    // This obligation affects every receiver sharing the chain, even when
    // a site's own token has not escaped (DEC220).
    if accessor_keys.contains(&star) {
        chain_problem.get_or_insert_with(|| "accessor under a computed key on the chain".into());
    }
    let escape = if accessor_keys.contains(&star) && escape.is_none() {
        // A computed-key accessor on the chain runs as unknown code with
        // the receiver: treat the template as escaped (kills readonly and
        // kinds, not just the layout facts).
        Some("accessor under a computed key on the chain".to_string())
    } else {
        escape
    };
    if tpl.has_computed_members
        && tpl.birth_keys.is_empty()
        && !matches!(tpl.kind, TmplKind::FnInst { .. })
    {
        chain_problem.get_or_insert_with(|| "computed accessor/layout on the chain".into());
    }
    if let Some(r) = native_root(m, tm) {
        chain_problem.get_or_insert(r);
    }
    let escape = global.clone().or(escape);
    if chain_problem.is_none() {
        chain_problem = rule_m_problem(m, tm, &ts);
    }
    // R-RECV-CHAIN (door 3): an accessor the solved prototypes hold under a
    // key a constructor of the chain creates, or a method name it reads,
    // while `this` counts as unobserved (`Model::birth_step_hit`): the
    // instance is observed there, so no key the construction stores is
    // present from birth on; each keeps its slot as a reservation.
    let birth_step = m.birth_step_hit(tm);
    if let Some(a) = birth_step {
        chain_problem.get_or_insert_with(|| {
            format!(
                "an accessor under {} at a construction step",
                m.atoms[a as usize]
            )
        });
    }
    let prefix_stable = escape.is_none() && hard.is_none() && chain_problem.is_none();
    // A named store the solve counted as a key add while the class had only
    // its own birth keys is no add when the settled layout (the parent unit's
    // class as its prefix) holds the key from birth.
    let settled_stores: u32 = m
        .adds_named
        .iter()
        .filter(|((t, a), _)| *t == tm && tpl.birth_keys.contains(a))
        .map(|(_, n)| *n)
        .sum();
    let adds = m
        .adds_keys
        .get(&tm)
        .copied()
        .unwrap_or(0)
        .saturating_sub(settled_stores);
    // Slots: birth order, valid up to the first non-definite / accessor key.
    let mut fields = Vec::new();
    let mut slot_ok = true;
    // Some earlier birth key may be absent when a later key is added
    // (`FieldFacts::adds_past_hole`).
    let mut hole_before = false;
    // A private field's entry is a birth key at its declaration
    // (`compute_birth_keys`, #8969): present wherever a read finds a value (a
    // read before the claim throws the brand check).
    let mut keys: Vec<Atom> = tpl.birth_keys.clone();
    // R-LATE-SLOTS: on a prefix-stable literal each late key is a slot after
    // the birth keys, in `late_cand` order: the hole until a store adds the
    // key (object model §3.2). Codegen's literal family takes the same list
    // (`TemplateFacts::late_keys`), so the slots agree.
    let late: Vec<Atom> = if prefix_stable { late_cand } else { Vec::new() };
    let deleted: Vec<Atom> = if prefix_stable { deleted } else { Vec::new() };
    keys.extend(late.iter().copied());
    // Fields written later (non-birth) are reported too. Of a template
    // unknown code may write, only those the program writes at the end of the
    // solve (`program_writes`): whether a read alone made the field depends
    // on the worklist order.
    let unlisted = escape.is_some() && !m.escrows_sabotage;
    for t in &ts {
        if let Some(fk) = m.field_keys.get(t) {
            for &a in fk {
                if !m.is_internal_atom(a)
                    && !keys.contains(&a)
                    && (!unlisted || program_writes(m, tm, &ts, a))
                {
                    keys.push(a);
                }
            }
        }
    }
    let mut fixed_layout = prefix_stable && adds == 0 && late.is_empty() && deleted.is_empty();
    // Who can make each key present: a writer that runs after construction
    // (or one of a computed key, which can be any key), and any writer at
    // all.
    let any = m.any_writers.get(&tm).cloned().unwrap_or_default();
    let any_key_written = !any.ctor.is_empty() || !any.post.is_empty();
    let written: Vec<(bool, bool)> = keys
        .iter()
        .map(|&a| {
            let w = m.writers.get(&(tm, a));
            let post = w.is_some_and(|w| !w.post.is_empty());
            let ever = post || w.is_some_and(|w| !w.ctor.is_empty());
            (post, ever)
        })
        .collect();
    // RPG1b: a declared key whose every add runs before any later key can be
    // present (`ordered_declared_adds`): the h4 rule below cannot see write
    // order.
    let ordered = if any_key_written || tpl.declared.is_empty() {
        vec![false; keys.len()]
    } else {
        ordered_declared_adds(m, tm, &keys)
    };
    // A key a birth store defines (a field definition): it is added at its
    // place in the chain's definition order, and a constructor body's
    // stores run after its class's definitions.
    let defined = |a: Atom| {
        m.writers
            .get(&(tm, a))
            .is_some_and(|w| w.ctor.iter().any(|&s| m.stores[s as usize].birth))
    };
    for (i, &a) in keys.iter().enumerate() {
        let birth = i < tpl.birth_keys.len();
        let is_accessor = m.accessor_key_in(&accessor_keys, a);
        // A class evaluated more than once (`Expr::ClassExprFresh`) is
        // constructed through its class object: the runtime allocates the
        // declared width empty and appends each key when it is stored, so
        // its birth keys are reserved, never owned at birth. A key the
        // construction always adds keeps the template's order; a later key
        // keeps its slot only while every earlier one is such a key.
        // R9STORE3: a key rule I keeps present from birth on (`inert_sure`:
        // the construction phase stores it before `this` is observed, its
        // chain reads run no code) is definite like a `CtorPhase::definite` key.
        let def_a = birth_step.is_none() && (tpl.definite.contains(&a) || m.inert_sure(tm, a));
        let added = birth && def_a && !is_accessor;
        let owned = birth && !tpl.per_evaluation && !is_accessor;
        let definite = owned && def_a;
        let declared = owned && tpl.declared.contains(&a);
        let reserved = birth
            && (tpl.per_evaluation
                || tpl.reserved.contains(&a)
                || birth_step.is_some() && !tpl.declared.contains(&a))
            && !definite
            && !is_accessor;
        // A late key (R-LATE-SLOTS) or a deleted layout key (R-DEL-HOLE): its
        // slot is known, its presence is not (the hole until a store adds
        // it, again after a delete): the reservation meaning.
        let late_key = !birth && i < tpl.birth_keys.len() + late.len();
        let gone = deleted.contains(&a) && !m.del_definite_sabotage;
        let definite = definite && !gone;
        let declared = declared && !gone;
        let reserved = reserved || ((late_key || gone) && !is_accessor);
        if birth && !definite && !declared && !reserved {
            slot_ok = false;
            fixed_layout = false;
        }
        // A reserved key keeps its slot, but an instance can be observed
        // while the slot still holds the hole: its presence is not the
        // complete birth layout's, so code compiled for that layout (the
        // `$pshape` clones) keeps its keys recheck.
        if reserved {
            fixed_layout = false;
        }
        // A key that may be absent while the instance is observable keeps
        // its birth slot only when no later key can be present by the time
        // it is added: the runtime then appends it after them, in
        // enumeration order (`fill_out_of_order`), and its birth slot
        // stays the hole for life. A defined key comes after every later
        // key that only construction writes; any other such key can be
        // added at any time, after any later key that is ever written.
        let in_order = added || ordered[i] || {
            let def = defined(a);
            !any_key_written
                && written[i + 1..]
                    .iter()
                    .all(|&(post, ever)| if def { !post } else { !ever })
        };
        if !in_order {
            fixed_layout = false;
        }
        let slot = (birth && (definite || declared || reserved) && slot_ok && in_order
            || late_key && reserved && slot_ok)
            .then_some(i as u32);
        if tpl.per_evaluation && birth && !added {
            slot_ok = false;
        }
        // R-HOLES-TRAIL (object model §3.2): a key that construction does
        // not always add before the next one may still be absent when a later
        // key is added. A plain slot store of that later key would leave the
        // hole before a present key, so its stores keep the checked route,
        // which orders the add (`fill_out_of_order`).
        let adds_past_hole = hole_before;
        let cedes_slot = birth && !added && i + 1 < keys.len();
        if birth && !added {
            hole_before = true;
        }
        let mut w = m.writers.get(&(tm, a)).cloned().unwrap_or_default();
        if escape.is_some() {
            // The same sites `program_writes` takes: which others met the
            // object itself depends on the worklist order.
            w.ctor.retain(|&s| known_receivers(m, s));
            w.post.retain(|&s| known_receivers(m, s));
        }
        // R9BIRTH1 rule A: a computed-key store after birth writes key `a`
        // only when its key may be `a` (ToPropertyKey of a value of the
        // key's shape, ECMA-262 13.15.2 / 10.1.9.2: OrdinarySet creates or
        // changes only property P); a key of unknown content (shape 0) may
        // be any key.
        let any_post = any
            .post
            .iter()
            .filter(|&&(w, k)| m.any_store_may_name(tm, w, k, a))
            .filter(|&&(w, _)| escape.is_none() || known_receivers(m, w))
            .count();
        let readonly = escape.is_none()
            && hard.is_none()
            && !gone
            && w.post.is_empty()
            && any_post == 0
            && !is_accessor;
        let mut kind = field_kind(m, &ts, a, definite);
        if escape.is_some() {
            kind.top = true;
        }
        let ta_stable = readonly && definite && ta_only_sealed(m, &ts, a);
        let ta_kind = if ta_stable {
            ta_one_kind(m, &ts, a)
        } else {
            None
        };
        let fns = if slot.is_some() && !is_accessor && escape.is_none() {
            field_bodies(m, &ts, a)
        } else {
            Vec::new()
        };
        let whole_life =
            m.array_fields && definite && !is_accessor && escape.is_none() && hard.is_none();
        let rep = if whole_life {
            // The field nodes of the tokens that have one, as `field_kind`
            // reads them.
            let nodes: Vec<NodeId> = ts
                .iter()
                .filter_map(|t| m.fields.get(&(*t, a)).copied())
                .collect();
            let ignored = if m.arr_field_sabotage {
                prim::NULL | prim::UNDEF
            } else {
                0
            };
            crate::bindings::arr_rep_beside(writes, &nodes, ignored)
                .map_or(crate::bindings::Rep::Boxed, crate::bindings::Rep::Arr)
        } else {
            crate::bindings::Rep::Boxed
        };
        // I32 at rest (`internals/representation.md` §7, PR A): a whole-life field that holds only
        // Numbers has the Number representation of its joined nodes.
        let mut zero_tol = false;
        let rep = if rep == crate::bindings::Rep::Boxed
            && definite
            && !is_accessor
            && escape.is_none()
            && hard.is_none()
            && crate::demand::at_rest_demand()
        {
            let nodes: Vec<NodeId> = ts
                .iter()
                .filter_map(|t| m.fields.get(&(*t, a)).copied())
                .collect();
            zero_tol = nodes.iter().any(|&n| m.nodes[n as usize].zs_tol());
            crate::bindings::number_rep_of_nodes(m, &nodes)
        } else {
            rep
        };
        let field_nodes = || -> Vec<NodeId> {
            ts.iter()
                .filter_map(|t| m.fields.get(&(*t, a)).copied())
                .collect()
        };
        let booleans = !kind.top
            && definite
            && !is_accessor
            && escape.is_none()
            && hard.is_none()
            && crate::booleans::holds(m, &field_nodes());
        let nullish_booleans = !kind.top
            && definite
            && !is_accessor
            && escape.is_none()
            && hard.is_none()
            && crate::booleans::holds_or_nullish(m, &field_nodes());
        let absent = !birth
            && !is_accessor
            && escape.is_none()
            && hard.is_none()
            && w.ctor.is_empty()
            && w.post.is_empty()
            && any_post == 0
            && !ts.is_empty()
            && class_absent(m, &tpl.kind, &ts, a)
            || m.absent_key_sabotage && w.ctor.is_empty() && !w.post.is_empty();
        fields.push(FieldFacts {
            rep,
            zero_tol,
            rest: false,
            absent,
            booleans,
            nullish_booleans,
            fns,
            ta_stable,
            ta_kind,
            key: m.atoms[a as usize].clone(),
            private: m.is_private_atom(a),
            slot,
            definite,
            declared,
            reserved,
            adds_past_hole,
            cedes_slot,
            data_field: !is_accessor,
            readonly,
            writers_ctor: w.ctor.len(),
            writers_post: w.post.len() + any_post,
            kind,
        });
    }
    // RAYBOX15: an absent row needs the whole layout fixed for life.
    // The control `absentkey` keeps its false row: its key is stored after
    // birth, so the layout is never fixed.
    if !fixed_layout {
        for f in &mut fields {
            f.absent &= m.absent_key_sabotage && f.writers_ctor == 0 && f.writers_post > 0;
        }
    }
    let (kind, module, class_id) = match &tpl.kind {
        TmplKind::Class {
            module,
            class_id,
            literal_shape,
            ..
        } => (
            if *literal_shape { "litclass" } else { "class" },
            Some(*module),
            Some(*class_id),
        ),
        TmplKind::Lit { module, .. } => ("lit", Some(*module), None),
        TmplKind::FnInst { func } => ("fninst", Some(m.funcs[*func as usize].module), None),
        _ => ("other", None, None),
    };
    TemplateFacts {
        id: tm,
        display: tpl.display.clone(),
        kind,
        module,
        class_id,
        escape,
        hard,
        chain: chain_problem,
        prefix_stable,
        fixed_layout,
        own_slot_chain: own_slot_chain(m, tm, &chain),
        adds_keys: adds,
        late_keys: late.iter().map(|a| m.atoms[*a as usize].clone()).collect(),
        deleted: deleted
            .iter()
            .map(|a| m.atoms[*a as usize].clone())
            .collect(),
        birth_keys: tpl
            .birth_keys
            .iter()
            .map(|a| m.atoms[*a as usize].clone())
            .collect(),
        fields,
        statics: constant_statics(m, tm),
        proto_consts: constant_proto_members(m, tm),
        sabotaged: false,
        record: Err(crate::records::Rejected::off()),
        record_elems: Vec::new(),
        ancestors: {
            let mut v = Vec::new();
            let mut cur = tpl.parent;
            while let Some(p) = cur {
                if let TmplKind::Class { class_id, .. } = m.tmpls[p as usize].kind {
                    v.push(class_id);
                }
                cur = m.tmpls[p as usize].parent;
            }
            v
        },
    }
}

/// R-LATE-SLOTS: the late keys of literal template `tm`: every key that is
/// not a birth key and that some named store after birth writes onto one of
/// its objects (a data key a program store names: not internal, private,
/// numeric, `__proto__` or `constructor`), ordered by its first store site,
/// then by where the program first spells it (a table of names is in the order
/// of its adds more often than in that of the alphabet, and every add out of
/// the layout's order moves the object to another shape). A store under a key
/// the solve proves to be one of a few Strings names those keys; any other
/// computed store, or a contract's, makes no late key: the runtime gives such
/// a key the overflow.
pub(crate) fn late_candidates(m: &Model, tm: TmplId, tpl: &Template, ts: &[Tok]) -> Vec<Atom> {
    let literal = matches!(
        tpl.kind,
        TmplKind::Lit { .. }
            | TmplKind::Class {
                literal_shape: true,
                ..
            }
    );
    if !literal || tpl.per_evaluation {
        return Vec::new();
    }
    // An object an accessor is defined on carries descriptors: the runtime
    // adds a key to it off the family layout (the descriptor lane, class id 0,
    // the family word gone), so no late slot holds on any object of the
    // template. A late key's slot is the family's only while every add of it
    // is a family add.
    if !m.late_accessor_sabotage
        && ts
            .iter()
            .any(|t| m.accessor_keys.get(t).is_some_and(|k| !k.is_empty()))
    {
        return Vec::new();
    }
    // A data definition (`Object.defineProperty` and its kin: rule D2,
    // `Model::defined_keys`) under a key that is no birth key. The runtime
    // fills a late key's hole from a definition, or gives the object its
    // overflow; a definition that meets the key PRESENT ([[DefineOwnProperty]]
    // of an existing property, 10.1.6.3 step 5 on: the same site run twice on
    // one object, a definition after the key's store, a second definition)
    // changes a property whose attributes the family's shape carries, and the
    // object leaves its family (class id 0). The solve does not order a
    // definition against the key's presence, so no late slot holds on any
    // object of the template.
    if !m.late_define_sabotage && m.defined_keys.get(&tm).is_some_and(|k| !k.is_empty()) {
        return Vec::new();
    }
    // A store of several keys adds them in an order the layout knows only where the
    // program spells each of them (a table of names). `o[prefix + i]`, which the
    // solve meets with the first key and then with any key, and `o[k]` in a
    // `for (k in p)` reserve no slot: a key added out of layout order costs more
    // than one of no layout.
    let mut unordered: FxHashSet<SiteId> = m
        .any_writers
        .get(&tm)
        .into_iter()
        .flat_map(|w| w.post.iter().map(|&(s, _)| s))
        .collect();
    let mut keys_of: FxHashMap<SiteId, (Atom, bool)> = FxHashMap::default();
    for &a in ts.iter().filter_map(|t| m.field_keys.get(t)).flatten() {
        let spelled = m.str_literals.contains_key(&a);
        for &s in m.writers.get(&(tm, a)).iter().flat_map(|w| &w.post) {
            let (first, all_spelled) = keys_of.entry(s).or_insert((a, spelled));
            *all_spelled &= spelled;
            if *first != a && !*all_spelled {
                unordered.insert(s);
            }
        }
    }
    let mut out: Vec<(SiteId, NodeId, &str, Atom)> = Vec::new();
    for t in ts {
        let Some(fk) = m.field_keys.get(t) else {
            continue;
        };
        for &a in fk {
            if tpl.birth_keys.contains(&a) || out.iter().any(|&(.., b)| b == a) {
                continue;
            }
            let k = m.atoms[a as usize].as_str();
            if m.is_internal_atom(a)
                || m.is_private_atom(a)
                || !perry_hir::literal_layout_key(k)
                || k == "constructor"
                || k == crate::model::NUM_KEY
                || k == crate::model::ELEM
                || crate::solve::numeric_key(k)
                || (symbol_spelled(k) && !m.late_symbol_sabotage)
            {
                continue;
            }
            let first = m
                .writers
                .get(&(tm, a))
                .and_then(|w| w.post.iter().copied().find(|s| !unordered.contains(s)));
            let Some(first) = first else {
                continue;
            };
            let spelled = m.str_literals.get(&a).copied().unwrap_or(NO_NODE);
            out.push((first, spelled, k, a));
        }
    }
    out.sort();
    out.into_iter().map(|(.., a)| a).collect()
}

/// The spelling of a Symbol key: a well-known symbol, a `Symbol.for` key, the
/// Symbols of one `Symbol(desc)` site, or the any-Symbol shape. A late key is
/// a String key (R-LATE-SLOTS): the family's sibling key lists, by which the
/// runtime fills a late slot out of order, are lists of String keys, so a
/// String key added while a Symbol's slot before it is still the hole takes
/// the object off its family.
fn symbol_spelled(k: &str) -> bool {
    k == crate::model::SYM_ANY
        || k.starts_with(crate::builtins::WK_PREFIX)
        || k.starts_with(crate::model::SF_PREFIX)
        || k.starts_with(crate::model::SY_PREFIX)
}

/// An accessor defined on a key the object's layout holds leaves the layout.
/// A literal's layout holds its birth keys and every key a program store
/// writes (an optional slot, the hole until the store runs); the runtime
/// gives an object that is defined an accessor under such a key its
/// overflow, and it leaves its layout for good (class id 0:
/// `layout_desc::prepare_hole_define`, `object_ops::define_property`), so no
/// layout claim of the template survives it. (An accessor on a birth key is
/// E5 HARD at the definition already: `Cons::DefineKey`.)
///
/// A data or generic definition (`Object.defineProperty`,
/// `Reflect.defineProperty`, `Object.defineProperties`; rules D2 / D3,
/// `Model::late_defined`) of such a key leaves the layout as well when it
/// meets the key present ([[DefineOwnProperty]] of an existing property,
/// ECMA-262 10.1.6.3 step 5 on: after the key's store, a second definition,
/// the same definition run twice on one object), with any attributes, the
/// default ones included: the runtime keeps the layout only for the
/// definition that meets the slot's hole (`layout_desc::prepare_hole_define`).
/// The solve orders no definition against the key's presence, and the
/// layout is the template's (every birth site shares it), so a definition
/// of a key some program store writes may meet it present. A key no store
/// writes is no layout key (the value a definition stores is the
/// definition's own, `Model::define_site`): its definitions, the first and
/// the later ones, keep the layout.
pub(in crate::derive) fn layout_exit(m: &Model, tm: TmplId, t: Tok) -> Option<Atom> {
    accessor_exit(m, tm, t).or_else(|| {
        if m.defcls_sabotage {
            return None;
        }
        // A program store of the key: the value a definition stores is the
        // definition's own.
        let stored = |a: Atom| {
            m.writers.get(&(tm, a)).is_some_and(|w| {
                w.ctor
                    .iter()
                    .chain(w.post.iter())
                    .any(|&s| !m.define_site(s))
            })
        };
        // The solve fills the list in worklist order: the key reported is
        // the first by name.
        m.late_defined
            .get(&tm)?
            .iter()
            .copied()
            .filter(|&a| stored(a))
            .min_by_key(|&a| &m.atoms[a as usize])
    })
}

/// The accessor case of [`layout_exit`]: an accessor defined on a key the
/// layout holds. It decides alone where the claim is no layout claim: a
/// data or generic definition installs no code and leaves every other key
/// own writable data or absent (`store::value_free_layout`).
pub(in crate::derive) fn accessor_exit(m: &Model, tm: TmplId, t: Tok) -> Option<Atom> {
    // R-MAP-KEYS: an accessor of the numeric class may be under any
    // numeric name the layout holds: no layout claim survives it.
    let num = m.atom_index.get(crate::model::NUM_KEY).copied();
    m.accessor_keys.get(&t)?.iter().copied().find(|&a| {
        Some(a) == num
            || m.writers
                .get(&(tm, a))
                .is_some_and(|w| !w.ctor.is_empty() || !w.post.is_empty())
    })
}

/// No receiver of store site `s` is ⊤: each object it met is one of its
/// receivers at the end of the solve. An escaped object beside ⊤ is that ⊤
/// (R-ESCLATE, `Model::prune_late_escaped`), so a store through a set that
/// holds both meets the object itself only when it arrives before ⊤ does.
/// ⊤ reaches the store in every order.
fn known_receivers(m: &Model, s: SiteId) -> bool {
    !m.top_sites.contains(&s) || m.escrow_top_sabotage
}

/// Does the program write key `a` of the escaped template `tm` (tokens `ts`)
/// in the final solution: a store or a definition of a value at a site with
/// `known_receivers`, or an accessor installed on the object under a key
/// nothing stores or installs through ⊤ (`Model::top_stored`)?
fn program_writes(m: &Model, tm: TmplId, ts: &[Tok], a: Atom) -> bool {
    m.writers.get(&(tm, a)).is_some_and(|w| {
        w.ctor
            .iter()
            .chain(w.post.iter())
            .any(|&s| known_receivers(m, s))
    }) || (!m.top_stored.contains(&Some(a)) || m.escrow_top_sabotage)
        && ts
            .iter()
            .any(|t| m.accessor_keys.get(t).is_some_and(|ks| ks.contains(&a)))
}

fn field_bodies(m: &Model, ts: &[Tok], a: Atom) -> Vec<crate::bindings::BodyRef> {
    let mut out = Vec::new();
    for &t in ts {
        let Some(&n) = m.fields.get(&(t, a)) else {
            continue;
        };
        let nd = &m.nodes[n as usize];
        if nd.pts.is_empty() && nd.prim == 0 {
            continue;
        }
        let b = crate::bindings::bodies_of(m, n);
        if b.is_empty() {
            return Vec::new();
        }
        out.extend(b);
    }
    out.sort();
    out.dedup();
    out
}

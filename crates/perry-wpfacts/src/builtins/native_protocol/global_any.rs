//! Unknown-key reads and stores on the global object: the names a computed key may spell, the fields they share.

use super::*;

/// GLOBK G2: does a store under an unknown String key on the global object
/// (`global_any_field`) replace global binding `n`? Every string-named
/// own property of the global object, except the non-writable,
/// non-configurable `undefined`, `NaN`, `Infinity` (ECMA-262 19.1: the
/// [[Set]] returns false, a strict store throws) and the getter-only
/// `navigator` (no setter: the same).
pub fn global_any_names(m: &Model, n: &str) -> bool {
    !m.unit_mode
        && !matches!(n, "undefined" | "NaN" | "Infinity" | "navigator")
        && n != crate::STAR_KEY
}

/// G2: what a global binding read names: one global name, the names a
/// computed key's shape spells, or (a key of no shape) every name.
#[derive(Clone, Debug, PartialEq)]
pub enum GlobalAnyRead {
    Name(String),
    Shape(KeyShapeId),
    All,
}

/// GLOBS4: may a store under a String key of shape `s` (0: any String)
/// write what read `r` names? A store writes exactly the key
/// ToPropertyKey gives (ECMA-262 10.1.9.1 OrdinarySet, 7.1.19); a read of
/// name N sees the value only if that key can be N (10.1.8.1 OrdinaryGet).
fn global_any_hits(m: &Model, s: KeyShapeId, r: &GlobalAnyRead) -> bool {
    match r {
        GlobalAnyRead::All => true,
        GlobalAnyRead::Name(n) => m.key_may_name_str(Key::Any(s), n),
        GlobalAnyRead::Shape(k) => m.shapes_meet(s, *k),
    }
}

fn global_any_link(m: &mut Model, r: GlobalAnyRead, dst: NodeId) {
    if m.unit_mode {
        return;
    }
    let hits: Vec<NodeId> = m
        .global_any_fields
        .iter()
        .filter(|(s, _)| global_any_hits(m, *s, &r))
        .map(|(_, f)| *f)
        .collect();
    for f in hits {
        m.edge(f, dst);
    }
    if let Some(f) = m.global_num_field {
        if global_num_hits(m, &r) {
            m.edge(f, dst);
        }
    }
    m.global_any_reads.push((r, dst));
}

/// Rule W10-IDX: may a global read `r` name a property a Number key names
/// (ECMA-262 7.1.19: ToString of a Number, a canonical numeric String)?
fn global_num_hits(m: &Model, r: &GlobalAnyRead) -> bool {
    match r {
        GlobalAnyRead::All => true,
        GlobalAnyRead::Name(n) => global_num_name(n),
        GlobalAnyRead::Shape(k) => m.key_may_name_str(Key::Any(*k), crate::model::ELEM),
    }
}

/// Rule W10-IDX: `n` is a name a Number key can be: a canonical numeric
/// String, or the model's own names of a Number key (the element key, the
/// numeric range, a Number-or-BigInt key).
fn global_num_name(n: &str) -> bool {
    crate::solve::numeric_key(n)
        || matches!(
            n,
            crate::model::ELEM | crate::model::NUM_KEY | crate::model::DIGITS
        )
}

/// Rule W10-IDX: the global object's field under Number keys (an element
/// key, a Number-valued computed key: an Array.prototype method's index
/// [[Set]] on the global object, `globalThis[i] = v`), made by the first
/// store under such a key. The reads whose key can spell a canonical
/// numeric String read it (`global_num_hits`, a Number-key read's
/// `num_fields`; those made before it too), never a read of a global
/// binding whose name is no such String.
pub fn global_num_field(m: &mut Model) -> NodeId {
    if let Some(f) = m.global_num_field {
        return f;
    }
    let f = m.node_l("global-number-key");
    m.global_num_field = Some(f);
    // A Number-key read of the global object reads its `num_fields`.
    let nums: Vec<NodeId> = m
        .num_fields
        .iter()
        .filter(|&(&t, _)| super::global_object(m, t))
        .map(|(_, &n)| n)
        .collect();
    for n in nums {
        m.edge(f, n);
    }
    let reads: Vec<NodeId> = m
        .global_any_reads
        .iter()
        .filter(|(r, _)| global_num_hits(m, r))
        .map(|(_, d)| *d)
        .collect();
    for d in reads {
        m.edge(f, d);
    }
    let news: Vec<CallId> = m
        .global_any_news
        .iter()
        .filter(|(n, _)| global_num_name(n))
        .map(|(_, c)| *c)
        .collect();
    for call in news {
        m.cons(f, Cons::New { call });
    }
    let calls: Vec<CallId> = m
        .runtime_global_calls
        .iter()
        .filter(|(n, _)| global_num_name(n))
        .map(|(_, c)| *c)
        .collect();
    for call in calls {
        m.cons(f, Cons::Call { call });
    }
    f
}

/// G2: a read of global binding `n` (bare name, `globalThis.n`, a module
/// export equal to a global a native reads by name) also reads what the
/// program stored under unknown String keys that can spell `n` (GLOBS4).
pub fn global_any_read(m: &mut Model, n: &str, dst: NodeId) {
    global_any_link(m, GlobalAnyRead::Name(n.to_string()), dst);
}

/// G2: a read of the global object under `key`: a named key is that
/// binding's read, a shaped key reads the stores whose shape meets it, a
/// key of no shape reads them all.
pub fn global_any_read_key(m: &mut Model, key: Key, dst: NodeId) {
    let r = match key {
        Key::Named(a) => GlobalAnyRead::Name(m.atoms[a as usize].clone()),
        Key::Any(0) => GlobalAnyRead::All,
        Key::Any(s) => GlobalAnyRead::Shape(s),
    };
    global_any_link(m, r, dst);
}

/// G2: `new K(...)` of a literal global name constructs what the program
/// stored under unknown String keys that can spell `K` (13.3.5.1
/// evaluates `K`).
pub fn global_any_new(m: &mut Model, name: &str, call: CallId) {
    if m.unit_mode {
        return;
    }
    let hits: Vec<NodeId> = m
        .global_any_fields
        .iter()
        .filter(|(s, _)| m.key_may_name_str(Key::Any(*s), name))
        .map(|(_, f)| *f)
        .collect();
    for f in hits {
        m.cons(f, Cons::New { call });
    }
    if let Some(f) = m.global_num_field.filter(|_| global_num_name(name)) {
        m.cons(f, Cons::New { call });
    }
    m.global_any_news.push((name.to_string(), call));
}

/// G2: the global object's field under String keys of shape `s` (0: any
/// String), made by the first store under such a key; the reads and
/// constructs its shape can spell are linked to it, those made before it
/// too.
pub fn global_any_field(m: &mut Model, s: KeyShapeId) -> NodeId {
    if let Some(&(_, f)) = m.global_any_fields.iter().find(|(k, _)| *k == s) {
        return f;
    }
    let ga = m.node_l("global-any-key");
    m.global_any_fields.push((s, ga));
    let reads: Vec<NodeId> = m
        .global_any_reads
        .iter()
        .filter(|(r, _)| global_any_hits(m, s, r))
        .map(|(_, d)| *d)
        .collect();
    for d in reads {
        m.edge(ga, d);
    }
    let news: Vec<CallId> = m
        .global_any_news
        .iter()
        .filter(|(n, _)| m.key_may_name_str(Key::Any(s), n))
        .map(|(_, c)| *c)
        .collect();
    for call in news {
        m.cons(ga, Cons::New { call });
    }
    let calls: Vec<CallId> = m
        .runtime_global_calls
        .iter()
        .filter(|(n, _)| m.key_may_name_str(Key::Any(s), n))
        .map(|(_, c)| *c)
        .collect();
    for call in calls {
        m.cons(ga, Cons::Call { call });
    }
    global_any_navigator(m);
    ga
}

/// RTREAD14: the runtime's call `call` of what the global object holds
/// under `name`, a name it reads at run time (`Gen::runtime_global_handlers`):
/// on the name's field and on every any-key field whose key can spell it
/// (made now or later, `global_any_field`).
pub fn runtime_global_call(m: &mut Model, name: &str, call: CallId) {
    let g = m.tok(TokKind::Builtin(BuiltinNs::GlobalThis));
    let a = m.atom(name);
    let f = global_field(m, g, a);
    m.cons(f, Cons::Call { call });
    let hits: Vec<NodeId> = m
        .global_any_fields
        .iter()
        .filter(|(s, _)| m.key_may_name_str(Key::Any(*s), name))
        .map(|(_, f)| *f)
        .collect();
    for f in hits {
        m.cons(f, Cons::Call { call });
    }
    if let Some(f) = m.global_num_field.filter(|_| global_num_name(name)) {
        m.cons(f, Cons::Call { call });
    }
    m.runtime_global_calls.push((name.to_string(), call));
}

/// GLOBK3: the global object's field of what a `defineProperty` under a
/// computed key defines there (`Model::define_any_key`): every global
/// binding the any-key field reaches, and `navigator` (a configurable
/// accessor a define replaces, though a store cannot).
pub fn global_def_field(m: &mut Model) -> NodeId {
    if let Some(d) = m.global_def {
        return d;
    }
    let d = m.node_l("global-define-key");
    m.global_def = Some(d);
    let ga = global_any_field(m, 0);
    m.edge(d, ga);
    for n in std::mem::take(&mut m.global_def_navs) {
        m.edge(d, n);
    }
    d
}

/// GLOBK3: a read of `navigator` also reads what a computed-key define
/// put on the global object.
pub fn global_def_nav_read(m: &mut Model, dst: NodeId) {
    if m.unit_mode {
        return;
    }
    match m.global_def {
        Some(d) => m.edge(d, dst),
        None => m.global_def_navs.push(dst),
    }
}

/// G2: the realm's navigator object takes the live `Navigator`'s
/// `prototype` as its [[Prototype]] when the getter first runs
/// (perry-runtime navigator.rs:119 `builtin_value_core("Navigator")`,
/// `navigator_object_with_constructor`): with a value stored under an
/// unknown String key that may be what `Navigator` holds then (a store
/// whose key can spell `Navigator`, GLOBS4).
pub fn global_any_navigator(m: &mut Model) {
    let Some(nav) = m.navigator else {
        return;
    };
    if m.global_any_nav
        || !m
            .global_any_fields
            .iter()
            .any(|(s, _)| m.key_may_name_str(Key::Any(*s), "Navigator"))
    {
        return;
    }
    m.global_any_nav = true;
    let r = m.node_l("global-any-Navigator");
    let p = m.node_l("global-any-Navigator.prototype");
    let key = Key::Named(m.atom("prototype"));
    m.cons(r, Cons::Load { key, dst: p });
    m.given_prototype(nav, p);
    global_any_read(m, "Navigator", r);
}

/// G2 off: a native the model does not follow reads a global by name and
/// hands the value on (`TextEncoderStream` / `TextDecoderStream`
/// `.constructor`, perry-runtime class_meta): the stores under unknown
/// String keys take the realm's sink as before G2.
pub fn global_any_disable(m: &mut Model) {
    if m.global_any_off || m.unit_mode {
        return;
    }
    m.global_any_off = true;
    for (t, key, src, site) in std::mem::take(&mut m.global_any_stores) {
        let prev = m.store_at.take();
        m.store_into(t, key, src, site);
        m.store_at = prev;
    }
    // GLOBK3: the computed-key defines on the global object as well.
    for (d, g) in std::mem::take(&mut m.global_defs) {
        m.define_any_old(d, g);
    }
}

/// The global object's field under program-owned key `a`.
pub fn global_field(m: &mut Model, g: Tok, a: Atom) -> NodeId {
    if let Some(&(_, n)) = m.global_fields.iter().find(|(k, _)| *k == a) {
        return n;
    }
    let n = m.field(g, a);
    m.global_fields.push((a, n));
    if m.global_in_top {
        global_field_read_by_unknown(m, n);
    }
    super::loads::global_shaped_replay(m, a);
    if m.global_cells {
        m.global_late = true;
        m.global_written_own |= !m.shared_replay;
        m.add_top(n, |_| "global named after the unit boundary".into());
        m.add_prim(n, prim::ALL);
        let r = m.reason("stored into a global named after the unit boundary");
        m.sink_node(n, r);
    }
    n
}

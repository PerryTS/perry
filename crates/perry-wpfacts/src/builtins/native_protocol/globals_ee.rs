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
pub(super) fn global_any_hits(m: &Model, s: KeyShapeId, r: &GlobalAnyRead) -> bool {
    match r {
        GlobalAnyRead::All => true,
        GlobalAnyRead::Name(n) => m.key_may_name_str(Key::Any(s), n),
        GlobalAnyRead::Shape(k) => m.shapes_meet(s, *k),
    }
}

pub(super) fn global_any_link(m: &mut Model, r: GlobalAnyRead, dst: NodeId) {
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
pub(super) fn global_num_hits(m: &Model, r: &GlobalAnyRead) -> bool {
    match r {
        GlobalAnyRead::All => true,
        GlobalAnyRead::Name(n) => global_num_name(n),
        GlobalAnyRead::Shape(k) => m.key_may_name_str(Key::Any(*k), crate::model::ELEM),
    }
}

/// Rule W10-IDX: `n` is a name a Number key can be: a canonical numeric
/// String, or the model's own names of a Number key (the element key, the
/// numeric range, a Number-or-BigInt key).
pub(super) fn global_num_name(n: &str) -> bool {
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
    m.cons(
        r,
        Cons::Load {
            key,
            dst: p,
            region: m.thrown,
        },
    );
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

/// `PERRY_FACTS_FNPROTO=0`: rule FNPROTO-ABSENT off (`native_method`).
pub(super) fn fnproto_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("PERRY_FACTS_FNPROTO").as_deref() != Ok("0"))
}

/// `PERRY_FACTS_ITERPROTO=0`: rule ITERPROTO-ABSENT off (`native_method`).
pub(super) fn iterproto_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("PERRY_FACTS_ITERPROTO").as_deref() != Ok("0"))
}

/// A builtin sync iterator prototype: `%IteratorPrototype%` (ECMA-262
/// 27.1.4) and the concrete ones whose [[Prototype]] it is (23.1.5.2,
/// 24.1.5.2, 24.2.6.2, 22.1.5.1, 22.2.9.2), built and sealed together by
/// perry-runtime `build_iterator_prototypes`.
pub(super) fn iterator_proto_name(n: &str) -> bool {
    matches!(
        n,
        "%IteratorPrototype%"
            | "%ArrayIteratorPrototype%"
            | "%MapIteratorPrototype%"
            | "%SetIteratorPrototype%"
            | "%StringIteratorPrototype%"
            | "%RegExpStringIteratorPrototype%"
    )
}

/// The realm declaration of primitive prototype `native` (`String`,
/// `Number`, `Boolean`, `Symbol`, `BigInt`: its constructor's name) under
/// rule WRAP-PROTO (`PERRY_FACTS_WRAPPROTO=0`: off).
pub(super) fn prim_proto_entry(
    native: &str,
) -> Option<&'static perry_hir::realm_manifest::RealmEntry> {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if !*ON.get_or_init(|| std::env::var("PERRY_FACTS_WRAPPROTO").as_deref() != Ok("0")) {
        return None;
    }
    if !matches!(
        native,
        "String" | "Number" | "Boolean" | "Symbol" | "BigInt"
    ) {
        return None;
    }
    members::realm_entry(&format!("{native}.prototype"))
}

/// `PERRY_FACTS_PSYM=0`: rule PSYM-ABSENT off (`native_method`).
pub(super) fn psym_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("PERRY_FACTS_PSYM").as_deref() != Ok("0"))
}

pub(in super::super) fn native_method(
    m: &mut Model,
    np: Tok,
    native: &str,
    origin: Tok,
    name: &str,
    call: CallId,
) {
    let a = m.atom(name);
    if native_skips(m, np, Key::Named(a), NativeMiss::Call(origin, call)) {
        return;
    }
    let event_may_be_error = emit_event_may_be_error(m, call);
    // A summarized parent still maintains its listener/call relations. Its
    // declared member also performs the ordinary operations on the live receiver.
    let mut declared_ran = false;
    if let Some(proto) = merged_realm_proto(native) {
        if let Some(identity) = proto.own.iter().find_map(|prop| match prop.value {
            perry_hir::realm_manifest::RealmOwnValue::Reference(id)
                if !prop.symbol && prop.key == name =>
            {
                Some(id)
            }
            _ => None,
        }) {
            // A realm-born emitter (EE-BORN, `ee_born_member`) runs C5 below
            // with its events steps, not the declaration.
            if super::effects::declared_receiver_method(identity).is_some()
                && super::ee_born_member(m, identity, origin).is_none()
            {
                let function = m.tok(TokKind::BuiltinFn(Native::Member {
                    identity,
                    holder: None,
                }));
                declared_ran = m.declared_proto_call(call, function, identity, Some(origin));
            }
        }
    }
    // Rule EE-DECLARED: where the member's declared effect ran on this
    // receiver (`addListener` / `on` / `prependListener`: node's
    // `_addListener`, node_stream_readwrite_tables.rs), that effect is the
    // call's `_events` steps; EE-ADD (`program_events_add`), the same
    // algorithm without the leak check's `m > 0` and `length > m` tests,
    // does not run beside it. The listener cell (C5) is kept. Every other
    // receiver and member keeps EE-ADD.
    let events_map = !(declared_ran && ee_declared_on());
    if native == "EventEmitter"
        && event_emitter_method(
            m,
            origin,
            ThisArg::Tok(origin),
            event_may_be_error,
            events_map,
            name,
            call,
        )
    {
        return;
    }
    match (native, name) {
        // `Array.prototype` taken as a value (`Object.create(Array.prototype)`,
        // a prototype given to an array): the runtime refuses to replace its
        // image methods (DEC 250), so the method found is the intrinsic one,
        // run with the receiver as `this` (`native_receiver`), as the call of
        // that method's value is.
        ("Array", n)
            if array_image_method(n) && native_receiver(m, Family::Array, None, origin) =>
        {
            array_method_on(m, origin, n, call)
        }
        // `%IteratorPrototype%` helpers inherited by a program iterator
        // (`class MyIt extends Iterator`, `Object.create(%IteratorPrototype%)`):
        // GetIteratorDirect (ECMA-262 27.1.4) reads and calls the receiver's
        // `next` and feeds its yielded values into the helper.
        ("Iterator" | "%IteratorPrototype%", n)
            if super::super::gen_members::is_iterator_helper_or_self(n) =>
        {
            super::super::gen_members::iterator_helper_call(m, origin, n, call);
        }
        // Past `Array.prototype` taken as a value, under a key it does not own
        // in the image and no write may have added: the lookup continues on
        // `Object.prototype`, add-locked and image-locked (DEC 250), so what
        // it finds there is final. Its method runs with the receiver as
        // `this` (the models `proto_method` gives `Object.prototype`'s own
        // methods); a key absent on both is no callee (the call throws).
        // Parked: a later write of the key onto `Array.prototype` (or one that
        // may reach it) replays the call as the opaque written member.
        //
        // Rule FNPROTO-ABSENT: likewise past `Function.prototype`, whose own
        // members ECMA-262 20.2.3 lists (`members::own(Family::Function)`:
        // apply, bind, call, constructor, length, name, toString,
        // @@hasInstance, arguments, caller): a key it does not own (pino's
        // `this.emit(...)` on a redact clone whose prototype may be a
        // function's) is `Object.prototype`'s or absent.
        (f @ ("Array" | "Function"), n)
            if (f == "Array" || fnproto_on())
                && members::own(
                    if f == "Array" {
                        Family::Array
                    } else {
                        Family::Function
                    },
                    n,
                )
                .is_none()
                && !native_written(m, np, a) =>
        {
            m.native_missing
                .push((np, a, NativeMiss::Call(origin, call)));
            match members::member(Family::Object, n) {
                Some(Mem::Fn) => {
                    let op = m.tok(TokKind::ObjectProto);
                    proto_method(m, op, origin, Key::Named(a), call);
                }
                None => {}
                Some(_) => unknown_method(m, call, &format!("argument of native {native}.{name}")),
            }
        }
        // Rule PSYM-ABSENT: a key made by a `Symbol(desc)` expression of the
        // program (rule SYM-ID, `@@__perry_sy_`) is a new Symbol (ECMA-262
        // 20.4.1.1 step 4), made after the realm's intrinsics (9.3.2), whose
        // builtins own only their declared and well-known Symbol keys: no
        // intrinsic prototype owns it, and only a write may add it (DEC 250
        // refuses one; the write is still checked). Unwritten, the lookup
        // passes every intrinsic link to `Object.prototype`, which lacks it
        // too: no callee (the call throws, 7.3.14), nothing handed (pino:
        // `this[setLevelSym](lvl)` on a redact clone whose prototype may be a
        // builtin's). Parked as for `Array`: a later write replays the call.
        // A `Symbol.for` key is not one: Node's intrinsics own registered
        // Symbols (`nodejs.util.inspect.custom`).
        (_, n)
            if psym_on() && n.starts_with(crate::model::SY_PREFIX) && !native_written(m, np, a) =>
        {
            m.native_missing
                .push((np, a, NativeMiss::Call(origin, call)));
        }
        // A typed array's prototypes, under a key neither `%TypedArray%.prototype`
        // nor the kind's own prototype declares (ECMA-262 23.2.3, 23.2.7: the
        // realm's declarations list their members) and no write may have
        // added: [[Get]] continues on `Object.prototype` (as for `Array`
        // above), whose method runs with the receiver as `this`
        // (`Object.prototype.valueOf`, 20.1.3.7: ToObject(this value), no
        // program code). A well-known symbol key stays as before.
        (n0, n)
            if typed_array_proto_name(n0)
                && !n.starts_with("@@")
                && !typed_array_proto_declares(m, n0, n)
                && !native_written(m, np, a) =>
        {
            m.native_missing
                .push((np, a, NativeMiss::Call(origin, call)));
            match members::member(Family::Object, n) {
                Some(Mem::Fn) => {
                    let op = m.tok(TokKind::ObjectProto);
                    proto_method(m, op, origin, Key::Named(a), call);
                }
                None => {}
                Some(_) => unknown_method(m, call, &format!("argument of native {native}.{name}")),
            }
        }
        (_, "toString") => ret_prim(m, call, prim::STR),
        _ => super::native_parent_realm::method(m, np, native, origin, name, call),
    }
}

/// Is `name` a method `Array.prototype` owns in the image, whose read there
/// is final (`members::locked_read`)? `constructor`, a data member and an
/// absent key (`Array.prototype` takes named adds) are not.
pub(super) fn array_image_method(name: &str) -> bool {
    matches!(members::member(Family::Array, name), Some(Mem::Fn))
        && members::locked_read(Family::Array, None, name)
}

pub(crate) fn census_native_written(m: &Model, t: Tok, a: Atom) -> bool {
    native_written(m, t, a)
}
pub(crate) fn census_native_op_writes(m: &Model, np: Tok) -> bool {
    match &m.toks[np as usize] {
        TokKind::NativeProto(_, ns) => ns.is_some(),
        _ => super::global_object(m, np),
    }
}

/// `%TypedArray%.prototype` or a concrete kind's own prototype.
pub(super) fn typed_array_proto_name(n: &str) -> bool {
    matches!(
        n,
        "%TypedArray%"
            | "Int8Array"
            | "Uint8Array"
            | "Uint8ClampedArray"
            | "Int16Array"
            | "Uint16Array"
            | "Int32Array"
            | "Uint32Array"
            | "Float16Array"
            | "Float32Array"
            | "Float64Array"
            | "BigInt64Array"
            | "BigUint64Array"
    )
}

/// The realm declares `name` on `%TypedArray%.prototype` or on the kind's own
/// prototype (`constructor`, `BYTES_PER_ELEMENT`), or on `Uint8Array.prototype`
/// (base64/hex: those keep today's model on every kind).
pub(super) fn typed_array_proto_declares(m: &Model, native: &str, name: &str) -> bool {
    let declared = |holder: Option<usize>| {
        holder.is_some_and(|h| m.declarations.property(h, name, m).is_some())
    };
    declared(m.declarations.named("%TypedArray%.prototype", m))
        || declared(m.declarations.named("Uint8Array.prototype", m))
        || (native != "%TypedArray%"
            && declared(m.declarations.named(&format!("{native}.prototype"), m)))
}

/// GUARDS1 class 3: may a write the program can make reach a typed view's
/// structural metadata accessors (`length`, `byteLength`, `byteOffset`,
/// `buffer` on `%TypedArray%.prototype`, a kind's own prototype or
/// `Buffer.prototype`) or change one of those prototypes' [[Prototype]]?
/// The runtime withdraws its default-accessor proof
/// (`PERRY_TYPED_NAMED_PROPS_INVALIDATED`, perry-runtime
/// `typedarray_named::note_named_mutation` / `note_prototype_mutation`)
/// exactly on such a mutation. `None`: compiled code never makes one. Every
/// write onto a builtin prototype is a `native_writes` entry (a key of
/// `None`, `*` or a number: any of these keys), every prototype change of a
/// builtin object a `native_given` entry; `Object.prototype` is counted as
/// standing for every builtin prototype, a write onto ⊤ is recorded only
/// when foreign code exists (P-N1), and unknown code holding the realm may
/// write these keys (they are not final under the lock, `realm_replaced`).
pub(crate) fn typed_metadata_writes(m: &Model) -> Option<String> {
    let holder = |t: Tok| {
        t == TOP
            || match &m.toks[t as usize] {
                TokKind::ObjectProto => true,
                TokKind::NativeProto(n, _) => typed_array_proto_name(n) || n == "Buffer",
                _ => false,
            }
    };
    let keyed = |k: Option<Atom>| {
        k.is_none_or(|a| {
            matches!(
                m.atoms[a as usize].as_str(),
                "length" | "byteLength" | "byteOffset" | "buffer" | "__proto__"
            ) || m.atoms[a as usize] == crate::STAR_KEY
                || m.atoms[a as usize] == crate::model::NUM_KEY
        })
    };
    chain_writes(m, &holder, &keyed)
}

/// GUARDS1 class 2: may a write the program can make modify
/// `%Array.prototype%` or `%Object.prototype%` (any key, or their
/// [[Prototype]])? The runtime records exactly that in
/// `ARRAY_METHODS_MODIFIED` (perry-runtime `builtin_proto::note_write` for the
/// Array and Object families), the bit the inline `push`/`pop` admission and
/// the confined element guard test. `None`: compiled code never makes one.
pub(crate) fn array_methods_writes(m: &Model) -> Option<String> {
    let holder = |t: Tok| {
        t == TOP
            || match &m.toks[t as usize] {
                TokKind::ObjectProto => true,
                TokKind::NativeProto(n, _) => n == "Array",
                _ => false,
            }
    };
    chain_writes(m, &holder, &|_| true)
}

/// The first reason (by id, independent of hashing) of a write onto a
/// `holder` under a `keyed` key, of a prototype change of a `holder`, or
/// unknown code holding the realm.
pub(super) fn chain_writes(
    m: &Model,
    holder: &dyn Fn(Tok) -> bool,
    keyed: &dyn Fn(Option<Atom>) -> bool,
) -> Option<String> {
    if m.unseen_builtin_writer() {
        return Some("unknown code holds the realm".to_string());
    }
    // An `ObjectProto` entry counts only where the write may land on
    // `%Object.prototype%` itself (`Model::objproto_direct`); one made only
    // through another builtin prototype is recorded under that prototype.
    let op = |t: Tok| t != TOP && matches!(m.toks[t as usize], TokKind::ObjectProto);
    let op_held = m
        .tok_index
        .get(&TokKind::ObjectProto)
        .is_some_and(|&t| holder(t));
    let direct = m
        .objproto_direct
        .iter()
        .filter(|&(&k, _)| op_held && keyed(k))
        .map(|(_, &r)| r);
    let first = m
        .native_writes
        .iter()
        .filter(|&(&(t, k), _)| !op(t) && holder(t) && keyed(k))
        .map(|(_, w)| w.reason)
        .chain(direct)
        .min();
    if let Some(r) = first {
        return Some(m.reasons[r as usize].clone());
    }
    m.native_given
        .iter()
        .find(|&&(t, _)| holder(t))
        .map(|&(t, _)| format!("E6 prototype given to {}", m.tok_name(t)))
}

/// The event name of emitter call `call` when it is one string constant.
/// A spread view keeps the source event when its first argument is fixed.
/// Other solver-made calls may join arguments from multiple callers.
pub(in super::super) fn event_literal(m: &Model, call: CallId) -> Option<Atom> {
    let source = m.spread_view_source.get(&call).copied().unwrap_or(call);
    let c = &m.calls[source as usize];
    if c.spread.is_empty() || c.first_arg_fixed {
        m.call_lit.get(&source).copied()
    } else {
        None
    }
}

/// A computed registration reaches each named event. A computed dispatch
/// reaches all registrations. Edges between the cells keep both statements
/// true when a later solver step discovers another listener.
pub(super) fn event_listeners(m: &mut Model, origin: Tok, call: CallId, register: bool) -> NodeId {
    // A spread view keeps the source event when its first argument is fixed.
    // Other solver-made calls may join arguments from multiple callers.
    let event = event_literal(m, call);
    listener_cell(m, origin, event, register)
}

/// `event_listeners` for event `event` (`None`: a computed one): the cell
/// of `origin`'s listeners. A cell made here is wired to `origin`'s own
/// runtime maps (rule EE-STORE, `ee_wire`).
pub(super) fn listener_cell(
    m: &mut Model,
    origin: Tok,
    event: Option<Atom>,
    register: bool,
) -> NodeId {
    let all = effects::internal_atom(m, "EventListeners");
    let all = m.field_r(origin, all);
    let unknown = effects::internal_atom(m, "EventListenersComputed");
    let made = !m.fields.contains_key(&(origin, unknown));
    let unknown = m.field_r(origin, unknown);
    if made {
        ee_wire(m, origin, None, unknown);
    }
    match event {
        Some(a) => {
            let name = format!("EventListeners:{}", m.atoms[a as usize]);
            let key = effects::internal_atom(m, &name);
            let made = !m.fields.contains_key(&(origin, key));
            let named = m.field_r(origin, key);
            m.edge(unknown, named);
            m.edge(named, all);
            if made {
                ee_wire(m, origin, Some(a), named);
            }
            named
        }
        None if register => {
            m.edge(unknown, all);
            unknown
        }
        None => all,
    }
}

/// Rule EE-STORE's switch: `PERRY_FACTS_EESTORE=0` leaves a program's
/// writes into an emitter's runtime map out of its listener cells.
pub(crate) fn ee_store_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("PERRY_FACTS_EESTORE").as_deref() != Ok("0"))
}

/// The tokens internal field `[[name]]` of `t` holds (none: no such field).
pub(super) fn internal_toks(m: &Model, t: Tok, name: &str) -> Vec<Tok> {
    let mut v = Vec::new();
    if let Some(&a) = m.internal_atoms.get(&format!("[[{name}]]")) {
        if let Some(&n) = m.fields.get(&(t, a)) {
            m.nodes[n as usize].pts.sorted_into(&mut v);
        }
    }
    v
}

/// Rule EE-STORE, at the birth of emitter `owner` whose `_events` is the
/// runtime map `map` (a native emitter's layout `_events: fresh(..)`):
/// `map.[[EventsOwner]]` = `owner`, `owner.[[EventsMap]]` = `map`, and the
/// map's one mirror list (`[[EventsList]]`, `[[EventsListOwner]]` =
/// `owner`): what node keeps under an event with more than one listener.
/// The listener cells (`listener_cell`) are the truth; the map mirrors them
/// by key and routes the program's writes into them (`ee_wire_map`,
/// `ee_store`). A pair made after cells or stores exist wires them too.
pub(crate) fn ee_events_birth(m: &mut Model, call: CallId, owner: Tok, map: Tok) {
    let owners = internal_toks(m, map, "EventsOwner");
    if owners.contains(&owner) {
        return;
    }
    let a = effects::internal_atom(m, "EventsOwner");
    let n = m.field_r(map, a);
    m.add_tok(n, owner);
    let a = effects::internal_atom(m, "EventsMap");
    let n = m.field_r(owner, a);
    m.add_tok(n, map);
    let arr = match internal_toks(m, map, "EventsList").first() {
        Some(&arr) => arr,
        None => {
            let arr = site_tmpl_born(m, call, "EventListenerList", true, false);
            let a = effects::internal_atom(m, "EventsList");
            let n = m.field_r(map, a);
            m.add_tok(n, arr);
            arr
        }
    };
    let a = effects::internal_atom(m, "EventsListOwner");
    let n = m.field_r(arr, a);
    m.add_tok(n, owner);
    if !ee_store_on() {
        return;
    }
    // The owner's cells made before this pair.
    let all = effects::internal_atom(m, "EventListeners");
    if m.fields.contains_key(&(owner, all)) {
        let cells: Vec<(Option<String>, NodeId)> = m
            .fields
            .iter()
            .filter(|((t, _), _)| *t == owner)
            .filter_map(|(&(_, a), &n)| {
                let s = m.atoms[a as usize].as_str();
                if s == "[[EventListenersComputed]]" {
                    Some((None, n))
                } else {
                    let k = s.strip_prefix("[[EventListeners:")?.strip_suffix("]]")?;
                    Some((Some(k.to_string()), n))
                }
            })
            .collect();
        for (key, cell) in cells {
            let key = key.map(|k| m.atom(&k));
            ee_wire_map(m, owner, map, key, cell);
        }
    }
    // The keys a program stored into the map under an earlier owner.
    if !owners.is_empty() {
        let keys: Vec<Atom> = m
            .fields
            .keys()
            .filter(|(t, a)| *t == map && !m.is_internal_atom(*a))
            .map(|&(_, a)| a)
            .collect();
        for a in keys {
            listener_cell(m, owner, Some(a), false);
        }
        listener_cell(m, owner, None, true);
    }
}

/// Rule EE-STORE: wire `owner`'s new cell for `key` (`None`: the computed
/// cell) to each of its runtime maps.
pub(super) fn ee_wire(m: &mut Model, owner: Tok, key: Option<Atom>, cell: NodeId) {
    if !ee_store_on() {
        return;
    }
    for map in internal_toks(m, owner, "EventsMap") {
        ee_wire_map(m, owner, map, key, cell);
    }
}

/// Rule EE-STORE on runtime map `map` of `owner` and its cell for `key`:
/// - mirror: `map[key]` holds the kept listeners and the mirror list
///   (node keeps a function, or an Array past one listener), whose
///   elements are the kept listeners;
/// - routing: what the program stores as `map[key]` is kept under `key`:
///   a function itself, a list (`STORED_LIST`) by its elements (node's
///   `emit` runs `arrayClone(handler)`). A computed key's store
///   (`map[any]`) is the computed cell's, which every named cell joins.
///   The mirror list is no program list (its elements are every key's).
pub(super) fn ee_wire_map(m: &mut Model, owner: Tok, map: Tok, key: Option<Atom>, cell: NodeId) {
    let _ = owner;
    let f = match key {
        Some(a) => m.field(map, a),
        None => m.field_any(map),
    };
    m.edge(cell, f);
    for arr in internal_toks(m, map, "EventsList") {
        m.add_tok(f, arr);
        let ea = m.field_any(arr);
        m.edge(cell, ea);
    }
    m.cons(
        f,
        Cons::EventsPart {
            part: events_part::FN,
            dst: cell,
        },
    );
    let list = m.node_l("ee-stored-list");
    m.cons(
        f,
        Cons::EventsPart {
            part: events_part::STORED_LIST,
            dst: list,
        },
    );
    let ek = m.elem_key();
    m.cons(
        list,
        Cons::Load {
            key: ek,
            dst: cell,
            region: m.thrown,
        },
    );
}

/// Rule EE-STORE, a program [[Set]] of `src` under `key` on `t`:
/// - `t` a runtime map (`[[EventsOwner]]`): the owner's cell for `key` is
///   made, so the map's field routes into it (`ee_wire_map`); a mirror list
///   stored there brings every listener it holds (the computed cell);
/// - `t` a mirror list, under an index: the element is kept under any key
///   (the computed cell);
/// - `key` `_events`, by program code (a store site of a module or a
///   function; the runtime's own [[Set]]s, such as the EE-INIT birth, are
///   anonymous): a runtime map stored as an object's `_events` escapes
///   (only its owner's cells read it).
pub(crate) fn ee_store(m: &mut Model, t: Tok, key: Key, src: NodeId, site: SiteId) {
    if !ee_store_on() || t == TOP || m.is_marker(t) {
        return;
    }
    let program = m
        .stores
        .get(site as usize)
        .is_some_and(|s| s.module != u32::MAX || s.func != u32::MAX);
    if let Key::Named(a) = key {
        if program && m.atoms[a as usize] == "_events" {
            let n = m.node_l("ee-rehomed-map");
            m.cons(
                src,
                Cons::EventsPart {
                    part: events_part::OWNED_MAP,
                    dst: n,
                },
            );
            let reason = m.reason("EE-STORE: an emitter's runtime map stored as an `_events`");
            m.cons(n, Cons::TopSink { reason });
        }
    }
    let owners = internal_toks(m, t, "EventsOwner");
    if !owners.is_empty() {
        let event = match key {
            Key::Named(a) => Some(a),
            Key::Any(_) => None,
        };
        for o in owners {
            listener_cell(m, o, event, event.is_none());
            let c = listener_cell(m, o, None, true);
            let ml = m.node_l("ee-stored-mirror");
            m.cons(
                src,
                Cons::EventsPart {
                    part: events_part::MIRROR_LIST,
                    dst: ml,
                },
            );
            let ek = m.elem_key();
            m.cons(
                ml,
                Cons::Load {
                    key: ek,
                    dst: c,
                    region: m.thrown,
                },
            );
        }
        return;
    }
    let owners = internal_toks(m, t, "EventsListOwner");
    if owners.is_empty() {
        return;
    }
    let index = match key {
        Key::Any(_) => true,
        Key::Named(a) => {
            Key::Named(a) == m.elem_key() || m.atoms[a as usize].parse::<u32>().is_ok()
        }
    };
    if index {
        for o in owners {
            let c = listener_cell(m, o, None, true);
            m.edge(src, c);
        }
    }
}

/// `emit(e, ..)` throws an argument only for the event `"error"`: a
/// string literal event name (a `STRLIT` source, which never holds another
/// value) other than `"error"` throws none.
pub(crate) fn emit_event_may_be_error(m: &Model, call: CallId) -> bool {
    match m.calls[call as usize].args.first() {
        Some(&n) if m.labels[n as usize] == "STRLIT" => m
            .str_literals
            .iter()
            .find(|(_, v)| **v == n)
            .is_none_or(|(a, _)| m.atoms[*a as usize] == "error"),
        _ => true,
    }
}

/// Rule EE-DECLARED's switch: `PERRY_FACTS_EEDECLARED=0` runs EE-ADD
/// beside a declared `_addListener` effect.
pub(super) fn ee_declared_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("PERRY_FACTS_EEDECLARED").as_deref() != Ok("0"))
}

/// C5: the runtime's EventEmitter contract (node_stream_event_emitter.rs)
/// for method `name` run on emitter `origin`: a registration keeps the
/// listener under its event key and returns the emitter, `emit`
/// calls the kept listeners with this = `listener_this` (an EventEmitter's
/// listener runs on the emitter; the process object's with `undefined`,
/// os_process_emitter.rs `emit_process_event`: `plain_call_receiver`) and
/// the arguments after the event name, a removal or the max-listeners setter returns the
/// emitter, a count is a Number, a listener list is an Array of the kept
/// listeners (event names are property keys). `false`: no method of the contract.
/// `events_map`: the emitter keeps node's `_events` map (an EventEmitter;
/// not the process object, whose listeners are the runtime's own registry,
/// os_process_emitter.rs `PROCESS_EMITTER`): the steps on a program map
/// run (`program_events`), and `once` stores node's wrapper.
pub(crate) fn event_emitter_method(
    m: &mut Model,
    origin: Tok,
    listener_this: ThisArg,
    event_may_be_error: bool,
    events_map: bool,
    name: &str,
    call: CallId,
) -> bool {
    let c = m.calls[call as usize].clone();
    match name {
        "on" | "addListener" | "once" | "prependListener" | "prependOnceListener" => {
            if let Some(&f) = c.arg(1) {
                // Rule EE-ONCE: a once registration keeps node's wrapper.
                let stored = if events_map && name.contains("nce") {
                    program_events::once_wrapper(m, origin, call)
                } else {
                    f
                };
                let fl = event_listeners(m, origin, call, true);
                m.edge(stored, fl);
                if events_map {
                    program_events::program_events_add(
                        m,
                        origin,
                        call,
                        name.starts_with("prepend"),
                        stored,
                    );
                }
            }
            ret_tok(m, call, origin);
        }
        "emit" => {
            // `emit("error", er)` with no `error` listener throws `er` itself
            // when it is an Error (`event_emitter_error.rs`); otherwise a
            // runtime error (always in `thrown`). An event name that is a
            // string literal other than `"error"` (`event_may_be_error`
            // false) throws no argument.
            // The message of that error is the inspected value
            // (`throw_unhandled_error_event`).
            let thrown = m.calls[call as usize].region;
            if event_may_be_error {
                let unheard = m.node_l("emit-unheard-error");
                m.edge(unheard, thrown);
                if let Some(&er) = c.arg(1) {
                    m.edge(er, unheard);
                }
                for &s in &c.spread {
                    let key = m.elem_key();
                    m.cons(
                        s,
                        Cons::Load {
                            key,
                            dst: unheard,
                            region: m.thrown,
                        },
                    );
                }
                let reason = m.reason("argument of host error event nobody listens to");
                m.cons(
                    unheard,
                    Cons::Implicit {
                        reason,
                        proto: Protocol::Inspect(crate::model::InspectAt::DEFAULT_ARG),
                        region: thrown,
                    },
                );
            }
            let mut results = None;
            if events_map {
                results = Some(program_events::program_events_emit(
                    m,
                    origin,
                    call,
                    listener_this.clone(),
                    event_may_be_error,
                ));
            }
            let fl = event_listeners(m, origin, call, false);
            // Only the rejection capture reads what the listeners return.
            let ret = match results {
                Some(_) => m.node_l("emit-ret"),
                None => crate::model::NO_NODE,
            };
            let call2 = m.calls.len() as CallId;
            let _call2 = m.chain_call(
                call,
                0,
                fl,
                CallSite {
                    arg_list: c.arg_list,
                    ordered_spreads: Vec::new(),
                    first_arg_fixed: false,
                    spread_pos: None,
                    this: listener_this,
                    args: c.args_from(1).iter().copied().collect(),
                    spread: c.spread.clone(),
                    ret,
                    site: call2,
                    region: m.calls[call as usize].region,
                    fwd_of: None,
                },
                move |m, tg, call2| m.cons(tg, Cons::Call { call: call2 }),
            );
            if let Some(results) = results {
                m.edge(ret, results);
                let target = m.node_l("ee-target");
                m.add_tok(target, origin);
                program_events::capture_rejections(m, call, target, results);
            }
            ret_prim(m, call, prim::BOOL);
        }
        "off" | "removeListener" => {
            if let (true, Some(&f)) = (events_map, c.arg(1)) {
                let target = m.node_l("ee-target");
                m.add_tok(target, origin);
                let key = match event_literal(m, call) {
                    Some(a) => Key::Named(a),
                    None => Key::Any(0),
                };
                let ty = match c.arg(0) {
                    Some(&t) => t,
                    None => {
                        let t = m.node_l("ee-type");
                        m.add_prim(t, prim::UNDEF);
                        t
                    }
                };
                program_events::program_events_remove(m, origin, target, call, key, ty, f);
            }
            ret_tok(m, call, origin)
        }
        "removeAllListeners" => {
            if events_map {
                let target = m.node_l("ee-target");
                m.add_tok(target, origin);
                let key = match (c.arg(0), event_literal(m, call)) {
                    (Some(_), Some(a)) => Key::Named(a),
                    _ => Key::Any(0),
                };
                let ty = match c.arg(0) {
                    Some(&t) => t,
                    // Every key of the map: a string or a symbol.
                    None => {
                        let t = m.node_l("ee-type");
                        m.add_prim(t, prim::STR | prim::SYMBOL);
                        t
                    }
                };
                program_events::program_events_remove_all(m, target, call, key, ty);
            }
            ret_tok(m, call, origin)
        }
        "setMaxListeners" => ret_tok(m, call, origin),
        "listenerCount" => {
            if events_map {
                program_events::program_events_count(m, origin, call);
            }
            ret_prim(m, call, prim::NUM)
        }
        "getMaxListeners" => ret_prim(m, call, prim::NUM),
        "listeners" | "rawListeners" | "eventNames" => {
            let arr = site_tmpl(m, call, "Array");
            let fa = m.field_any(arr);
            if name == "eventNames" {
                let kinds = if matches!(listener_this, ThisArg::Undef) {
                    prim::STR
                } else {
                    prim::STR | prim::SYMBOL
                };
                m.add_prim(fa, kinds);
            } else {
                let fl = event_listeners(m, origin, call, false);
                m.edge(fl, fa);
                if events_map {
                    program_events::program_events_listeners(
                        m,
                        origin,
                        call,
                        name == "listeners",
                        fl,
                        fa,
                    );
                }
            }
            ret_tok(m, call, arr);
        }
        _ => return false,
    }
    true
}

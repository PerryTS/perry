//! A finished analysis as bytes, and back.
//!
//! The driver keeps [`ProgramFacts`] between builds (`perry`'s
//! `analysis_cache`). Every type is listed here field by field and variant by
//! variant: one that gains a field does not compile until it is listed. A
//! shortened or foreign byte string reads as `None`.
//!
//! Left out are the times a run took and what the program itself still says
//! ([`crate::bindings::numeric_functions`]).

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::Mutex;

use perry_hir::Module;

use crate::{Activation, ProgramFacts, model};

trait Stored: Sized {
    fn put(&self, out: &mut Vec<u8>);
    fn take(from: &mut &[u8]) -> Option<Self>;
}

impl ProgramFacts {
    /// `None` for facts that are not to be kept: a stopped analysis claims
    /// nothing, and a diagnostic run records addresses of this process.
    pub fn to_bytes(&self) -> Option<Vec<u8>> {
        if self.stats.aborted || self.bound_error.is_some() || !self.diagnostic_sites.is_empty() {
            return None;
        }
        let mut out = Vec::new();
        crate::gen_cjs::asked().put(&mut out);
        self.put(&mut out);
        Some(out)
    }

    /// The facts [`Self::to_bytes`] wrote for these `modules`.
    pub fn from_bytes(mut bytes: &[u8], modules: &[(String, &Module)]) -> Option<Self> {
        let asked = Stored::take(&mut bytes)?;
        let mut facts = Self::take(&mut bytes)?;
        if !bytes.is_empty()
            || facts.module_paths.len() != facts.bindings.len()
            || !crate::gen_cjs::take_asked(asked)
        {
            return None;
        }
        for (path, bindings) in facts.module_paths.iter().zip(&mut facts.bindings) {
            let (_, module) = modules.iter().find(|(p, _)| p == path)?;
            bindings.numeric_functions = crate::bindings::numeric_functions(module);
        }
        Some(facts)
    }
}

impl Activation {
    /// `None` for a pass that stopped before its end.
    pub fn to_bytes(&self) -> Option<Vec<u8>> {
        let Self {
            bound_error: None,
            work,
            secs: _,
            act: Some(act),
            modules,
            live: Some(live),
        } = self
        else {
            return None;
        };
        let model::Act {
            on,
            queue,
            fixed: true,
            walked,
            seen,
            sabotage,
            inert: false,
            state,
            fn_nodes,
            foreign,
            foreign_edges,
            woken,
            walked_fns,
            missed,
        } = act
        else {
            return None;
        };
        // What only a solve in progress holds.
        if !(queue.is_empty()
            && state.is_empty()
            && fn_nodes.is_empty()
            && foreign.is_empty()
            && foreign_edges.is_empty()
            && woken.is_empty()
            && walked_fns.is_empty())
        {
            return None;
        }
        let mut out = Vec::new();
        crate::gen_cjs::asked().put(&mut out);
        work.put(&mut out);
        modules.put(&mut out);
        live.put(&mut out);
        for set in [on, walked, seen] {
            set.iter().cloned().collect::<BTreeSet<_>>().put(&mut out);
        }
        sabotage.put(&mut out);
        missed.put(&mut out);
        Some(out)
    }

    /// The pass [`Self::to_bytes`] wrote.
    pub fn from_bytes(mut bytes: &[u8]) -> Option<Self> {
        let from = &mut bytes;
        let asked = Stored::take(from)?;
        let work = Stored::take(from)?;
        let modules = Stored::take(from)?;
        let live = Stored::take(from)?;
        let mut set = || Some(<BTreeSet<_> as Stored>::take(from)?.into_iter().collect());
        let (on, walked, seen) = (set()?, set()?, set()?);
        let act = model::Act {
            on,
            walked,
            seen,
            fixed: true,
            sabotage: Stored::take(from)?,
            missed: Stored::take(from)?,
            ..Default::default()
        };
        (bytes.is_empty() && crate::gen_cjs::take_asked(asked)).then_some(Self {
            bound_error: None,
            work,
            secs: 0.0,
            act: Some(act),
            modules,
            live: Some(live),
        })
    }
}

impl Stored for u64 {
    fn put(&self, out: &mut Vec<u8>) {
        let mut rest = *self;
        while rest >= 0x80 {
            out.push(rest as u8 | 0x80);
            rest >>= 7;
        }
        out.push(rest as u8);
    }
    fn take(from: &mut &[u8]) -> Option<Self> {
        let mut value = 0u64;
        for shift in (0..64).step_by(7) {
            let (&byte, rest) = from.split_first()?;
            *from = rest;
            let bits = u64::from(byte & 0x7f);
            if bits << shift >> shift != bits {
                return None;
            }
            value |= bits << shift;
            if byte < 0x80 {
                return Some(value);
            }
        }
        None
    }
}

macro_rules! integers {
    ($($ty:ty),*) => {$(
        impl Stored for $ty {
            fn put(&self, out: &mut Vec<u8>) {
                (*self as u64).put(out);
            }
            fn take(from: &mut &[u8]) -> Option<Self> {
                u64::take(from)?.try_into().ok()
            }
        }
    )*};
}
integers!(u8, u16, u32, usize);

impl Stored for i64 {
    fn put(&self, out: &mut Vec<u8>) {
        ((self << 1) ^ (self >> 63)).cast_unsigned().put(out);
    }
    fn take(from: &mut &[u8]) -> Option<Self> {
        let value = u64::take(from)?;
        Some((value >> 1).cast_signed() ^ -(value & 1).cast_signed())
    }
}

impl Stored for bool {
    fn put(&self, out: &mut Vec<u8>) {
        out.push(u8::from(*self));
    }
    fn take(from: &mut &[u8]) -> Option<Self> {
        match u8::take(from)? {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }
}

fn take_str<'a>(from: &mut &'a [u8]) -> Option<&'a str> {
    let length = usize::take(from)?;
    let (text, rest) = from.split_at_checked(length)?;
    *from = rest;
    std::str::from_utf8(text).ok()
}

impl Stored for String {
    fn put(&self, out: &mut Vec<u8>) {
        self.len().put(out);
        out.extend_from_slice(self.as_bytes());
    }
    fn take(from: &mut &[u8]) -> Option<Self> {
        take_str(from).map(str::to_owned)
    }
}

/// The names of the analysis's own tables: a small closed set, so each one is
/// made once and never freed.
impl Stored for &'static str {
    fn put(&self, out: &mut Vec<u8>) {
        self.len().put(out);
        out.extend_from_slice(self.as_bytes());
    }
    fn take(from: &mut &[u8]) -> Option<Self> {
        static NAMES: Mutex<Option<HashSet<&'static str>>> = Mutex::new(None);
        let text = take_str(from)?;
        let mut names = NAMES.lock().unwrap_or_else(|e| e.into_inner());
        let names = names.get_or_insert_default();
        if let Some(name) = names.get(text) {
            return Some(name);
        }
        let name: &'static str = Box::leak(text.into());
        names.insert(name);
        Some(name)
    }
}

impl<T: Stored> Stored for Option<T> {
    fn put(&self, out: &mut Vec<u8>) {
        self.is_some().put(out);
        if let Some(value) = self {
            value.put(out);
        }
    }
    fn take(from: &mut &[u8]) -> Option<Self> {
        Some(match bool::take(from)? {
            true => Some(T::take(from)?),
            false => None,
        })
    }
}

impl<T: Stored, E: Stored> Stored for Result<T, E> {
    fn put(&self, out: &mut Vec<u8>) {
        self.is_ok().put(out);
        match self {
            Ok(value) => value.put(out),
            Err(error) => error.put(out),
        }
    }
    fn take(from: &mut &[u8]) -> Option<Self> {
        Some(match bool::take(from)? {
            true => Ok(T::take(from)?),
            false => Err(E::take(from)?),
        })
    }
}

macro_rules! sequences {
    ($($ty:ty where $($param:ident: $bound:path),+;)*) => {$(
        impl<$($param: Stored + $bound),+> Stored for $ty {
            fn put(&self, out: &mut Vec<u8>) {
                self.len().put(out);
                for item in self {
                    item.put(out);
                }
            }
            fn take(from: &mut &[u8]) -> Option<Self> {
                (0..usize::take(from)?).map(|_| Stored::take(from)).collect()
            }
        }
    )*};
}
sequences! {
    Vec<T> where T: Sized;
    BTreeSet<T> where T: Ord;
}

impl<K: Stored + Ord, V: Stored> Stored for BTreeMap<K, V> {
    fn put(&self, out: &mut Vec<u8>) {
        self.len().put(out);
        for (key, value) in self {
            key.put(out);
            value.put(out);
        }
    }
    fn take(from: &mut &[u8]) -> Option<Self> {
        (0..usize::take(from)?)
            .map(|_| Stored::take(from))
            .collect()
    }
}

macro_rules! tuples {
    ($(($($name:ident $at:tt),*))*) => {$(
        impl<$($name: Stored),*> Stored for ($($name,)*) {
            fn put(&self, out: &mut Vec<u8>) {
                $(self.$at.put(out);)*
            }
            fn take(from: &mut &[u8]) -> Option<Self> {
                Some(($($name::take(from)?,)*))
            }
        }
    )*};
}
tuples! { (A 0, B 1) (A 0, B 1, C 2) (A 0, B 1, C 2, D 3) }

impl Stored for () {
    fn put(&self, _: &mut Vec<u8>) {}
    fn take(_: &mut &[u8]) -> Option<Self> {
        Some(())
    }
}

impl Stored for [u64; 4] {
    fn put(&self, out: &mut Vec<u8>) {
        for item in self {
            item.put(out);
        }
    }
    fn take(from: &mut &[u8]) -> Option<Self> {
        let mut items = [0; 4];
        for item in &mut items {
            *item = u64::take(from)?;
        }
        Some(items)
    }
}

/// `- { .. }` names the fields that are not stored and read as their default.
macro_rules! structs {
    ($($ty:ty { $($field:ident),* $(,)? } $(- { $($skipped:ident),* })?)*) => {$(
        impl Stored for $ty {
            fn put(&self, out: &mut Vec<u8>) {
                let Self { $($field,)* $($($skipped: _,)*)? } = self;
                $($field.put(out);)*
            }
            fn take(from: &mut &[u8]) -> Option<Self> {
                Some(Self {
                    $($field: Stored::take(from)?,)*
                    $($($skipped: Default::default(),)*)?
                })
            }
        }
    )*};
}

macro_rules! enums {
    ($($ty:ty {
        $($tag:literal $variant:ident $(($($item:ident),*))? $({$($field:ident),*})?,)*
    })*) => {$(
        impl Stored for $ty {
            fn put(&self, out: &mut Vec<u8>) {
                match self {
                    $(Self::$variant $(($($item),*))? $({$($field),*})? => {
                        out.push($tag);
                        $($($item.put(out);)*)?
                        $($($field.put(out);)*)?
                    })*
                }
            }
            fn take(from: &mut &[u8]) -> Option<Self> {
                Some(match u8::take(from)? {
                    $($tag => {
                        $($(let $item = Stored::take(from)?;)*)?
                        $($(let $field = Stored::take(from)?;)*)?
                        Self::$variant $(($($item),*))? $({$($field),*})?
                    })*
                    _ => return None,
                })
            }
        }
    )*};
}

structs! {
    crate::ProgramFacts { diagnostics, activation, escaped_inactive, activation_missed, activation_rounds, bound_error, verification_bodies, body_reach, family_reach, native_dispatch, member_ops, module_paths, templates, record_arrays, sites, elements, stats, interp, fnproto_bind_written, native_extern_sites, array_iteration_written, arrays_may_be_held, typed_metadata_written, array_methods_written, array_iterator_close_written, super_unrelinked, fnproto_borrow_written, dynamic_code_reach, sabotage, relations, rep_probe, zero_sign_tolerated, zero_sign_tolerated_elems, tok_names, bindings, indexed_metadata_unwritten, shadow_writes, shadow_lists, frame_closures, unread_methods } - { diagnostic_sites }
    crate::BodyReach { bodies, seen, complete }
    crate::Stats { modules, templates, fact_units, nodes, constraints, tokens, functions, pops, instances, shared_instances, composed, solver_calls, store_relays, store_relay_uses, load_relays, load_relay_uses, load_relay_part_uses, key_replays, contexts, num_runs, work, phase_work, aborted, widened, widened_stop, top_calls, field_truthy, field_truthy_rows, solve_counters, pts_entries, big_nodes, builtin_fields } - { gen_ms, solve_ms, derive_ms, derive_steps, profile }
    crate::FamilyReach { families, closed, every, top_holds }
    crate::NativeDispatch { open }
    crate::FamilyVerdict { family, live, reason }
    crate::MemberOpFacts { module, op, key, namespace, receiver_values, receiver_prims, stated, redispatch, form }
    crate::TemplateFacts { id, display, kind, module, class_id, escape, hard, chain, prefix_stable, fixed_layout, own_slot_chain, adds_keys, late_keys, deleted, birth_keys, fields, statics, proto_consts, sabotaged, ancestors, record, record_elems }
    crate::FieldFacts { key, private, slot, definite, declared, reserved, adds_past_hole, cedes_slot, data_field, readonly, writers_ctor, writers_post, kind, ta_stable, ta_kind, fns, rep, zero_tol, rest, absent, booleans, nullish_booleans }
    crate::KindFact { prims, objs, funcs, builtin_objs, top }
    crate::SiteFacts { diagnostic_unit, diagnostic_copies, module, byte_offset, key, is_call, access, receivers, receiver_values, receiver_prims, top, verdict, method_call, builtin_dispatch, intrinsic_callee, pure_read, known_read, map_arm, fixed_shape, targets, target_fns, target_bodies, proto_body, closed_methods, class_targets, class_absent, holder_class, bodies }
    crate::records::RecordArray { tmpl, display, elems_of, verdict }
    crate::records::RecordLayout { fields, words }
    crate::records::Rejected { why, at }
    crate::ElementFacts { module, byte_offset, op, top, receivers, prims, key }
    crate::ReceiverValue { token, kind, shape, template_kind, display }
    crate::MethodCallCertificate { module, class, function, nullable, dispatch }
    crate::ClassTarget { class, module, holder, function }
    crate::ModuleBindings { imported_consts, locals, this_of, trunc_locals, toint_locals, call_arg_ranges, new_classes, constructed, element_reads, number_calls, call_kinds, list_capacities, field_read_calls, signatures, typed_calls, record_demoted, number_element_reads, int32_element_reads, element_floors, zero_absorbs, const_numbers, switch_totals, element_keys, key_signs, wide_keys, value_kinds, quiet_reads, method_sites, quiet_elements, quiet_ta_store_keys, numeric_ta_store_keys, ta_key_miss, ta_elements, site_arr_reps, ta_view_elements, primitive_reads, primitive_elements, inbounds_stores, inbounds_reads, rest_reads, rest_writes, rest_births, rest_reserves, rest_pushes, fill_push_recvs, fill_births, rest_lane_reads, record_array_locals, record_array_reads, record_array_birth_locals, record_array_birth_stores, record_array_birth_fields } - { numeric_functions }
    crate::BodyRef { module, func_id, params, plain, closure }
    crate::BindingFacts { rep, zero_tol, int_demand, await_site, top, top_cause, class_ids, prims, other, bodies, class_object, indexed_owner, int_range, price_range, length_number, args_only, const_length, immutable_array, const_elems, booleans, nullish_booleans, unheld_arrays, stable_length, stable_front, named_length, generator_source, typeof_kinds }
    crate::ElementRead { len, key_in_bounds }
    crate::ArrRep { elem, floor, dense, fixed, im, at_rest, noptr }
    crate::RecRep { tmpl, opt }
    crate::bindings::IndexedOwner { kind, min_len, exact_len, fixed_len, birth_module, allocations, named }
    crate::ImportedConst { local, id, module, origin }
    crate::FieldReadCall { field, index_arg, default, element_offset, field_offset, array, in_floor, rest }
    crate::Signature { params, ranges, ret, this_class, zero_tol, ret_zero_tol }
    crate::frame_closures::FrameClosures { sites } - { ms }
    crate::frame_closures::FrameClosure { module, func_id, verdict, targets }
    crate::ShadowWrites { inst_names, inst_top, inst_num, inst_any, proto_names, proto_top, proto_num, proto_any, proto_relinked }
    crate::ShadowLists { top, num }
    perry_hir::dynamic_code::DynamicCodeReach { sites, globals, lexical_modules }
    crate::NativeSignature { symbol, params, result, handed }
}

enums! {
    crate::Verdict {
        0 OwnLength,
        1 NativeMember,
        2 HostMember { nullable },
        3 HostGet { nullable },
        4 HostSet { nullable },
        5 T0Mono,
        6 T0Set,
        7 E0,
        8 Dead,
        9 OwnDataOrAbsent,
        10 Throws,
        11 PerKind,
        12 IntrinsicCall,
        13 NsExport,
        14 AccessorGet,
        15 AccessorSet,
        16 AddsKey,
        17 KnownObjectStore,
        18 ProxyTrap,
        19 No(a),
    }
    crate::Access {
        0 Read,
        1 Set { strict, uint_value },
        2 UpdateGet,
    }
    crate::KnownRead {
        0 Undefined,
        1 Number(a),
    }
    crate::derive::IntrinsicCallee {
        0 Exact(a),
        1 No(a),
    }
    crate::derive::dispatch::Certificate {
        0 DirectThisMethod,
        1 ImportedInstance,
    }
    crate::ElementOp {
        0 Read,
        1 Write,
        2 Call,
    }
    crate::ElementKey {
        0 NumberOnly,
        1 Named(a),
        2 AnyString,
    }
    crate::MemberForm {
        0 Member,
        1 Construct,
        2 Internal,
    }
    crate::records::FieldRep {
        0 F64,
        1 I32,
        2 Imm,
    }
    crate::records::RecordReject {
        0 Off,
        1 R0Kind(a),
        2 R0Size(a),
        3 R0Hard(a),
        4 R0Foreign,
        5 R0Interp(a),
        6 R1Layout(a),
        7 R1Accessor(a),
        8 R2Write(a),
        9 R3Pointer(a),
        10 R4Identity(a),
        11 R5Load(a),
        12 R5Join(a),
        13 R5Escape(a),
        14 R5StoreHeap(a),
        15 R5Throw,
        16 R5Proto(a),
        17 R5Contract(a),
        18 R5Iterate(a),
        19 R5Protocol(a),
        20 R5ThroughContainer(a),
        21 R5Native { site, slot, why },
        22 R5UntypedCall(a),
        23 R5RetainingHelper { f, why },
        24 R6ArrayHolder(a),
        25 R6Join(a),
        26 R6Store(a),
        27 R6Op(a),
        28 Cascade(a),
    }
    crate::Rep {
        0 Boxed,
        1 F64,
        2 I32,
        3 I64,
        4 Arr(a),
        5 Record(a),
    }
    crate::ElemRep {
        0 Boxed,
        1 F64,
        2 I32,
    }
    crate::FieldReadDefault {
        0 Number(a),
        1 String(a),
        2 Bool(a),
        3 Null,
        4 Undefined,
    }
    model::TokKind {
        0 Top,
        1 Obj(a, b),
        2 Func(a, b),
        3 Bound(a),
        4 Proxy(a),
        5 ClassObj(a),
        6 Proto(a),
        7 ObjectProto,
        8 Builtin(a),
        9 BuiltinFn(a),
        10 ModNs(a),
        11 NativeProto(a, b),
    }
    model::TmplKind {
        0 Class { module, name, class_id, literal_shape },
        1 Lit { module, site, enum_image },
        2 FnInst { func },
        3 ObjCreate { module, site },
        4 Arr { module, site, hole_free, plain },
        5 Args { module, site },
        6 BObj { module, site, what },
    }
    model::Native {
        0 Any,
        1 StackGetter(a),
        2 StackFrameMethod(a),
        3 OnceWrapper(a),
        4 Member { identity, holder },
        5 Family(a),
    }
    model::BuiltinNs {
        0 Object,
        1 Reflect,
        2 Array,
        3 Json,
        4 Math,
        5 Promise,
        6 Console,
        7 GlobalThis,
        8 Process,
        9 Error,
        10 NativeError(a),
        11 AggregateError,
        12 Date,
        13 RegExp,
        14 TypedArray,
        15 TypedArrayKind(a),
        16 DataView,
        17 ArrayBuffer,
        18 SharedArrayBuffer,
        19 Symbol,
        20 Number,
        21 BigInt,
        22 String,
        23 Boolean,
        24 Function,
        25 Map,
        26 Set,
        27 WeakMap,
        28 WeakSet,
        29 Iterator,
        30 Require,
        31 ObjectProtoMethod,
        32 ObjectProtoOwn(a),
        33 Stdout,
        34 Stderr,
        35 Stdin,
        36 ReadlineStdinHandle,
        37 Module(a),
        38 Other,
    }
    model::ProtoOwn {
        0 HasOwnProperty,
        1 PropertyIsEnumerable,
        2 IsPrototypeOf,
    }
    perry_hir::folded_call::Site {
        0 Callee(a),
        1 Recv(a),
        2 Local(a),
    }
    crate::NativeParam {
        0 Checked,
        1 Json,
        2 Foreign,
        3 Bytes,
        4 Numbers,
    }
    crate::NativeResult {
        0 Number,
        1 String,
        2 Boolean,
        3 Undefined,
        4 Promise(a, b),
        5 Bytes,
        6 Foreign,
        7 BigInt,
    }
    crate::NativePayload {
        0 Foreign,
        1 Number,
        2 String,
        3 Boolean,
        4 Undefined,
        5 Json,
    }
    crate::NativeRejection {
        0 Foreign,
        1 Error,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::FactsConfig;

    const PROGRAM: &str = "import { readFileSync } from 'fs';\n\
        class A { n: number; constructor(n: number) { this.n = n; } get(): number { return this.n; } }\n\
        class B extends A { get(): number { return super.get() + 1; } }\n\
        function half(x: number) { return x / 2; }\n\
        const items = [new A(1), new B(2)];\n\
        const bytes = new Uint8Array(4);\n\
        for (let i = 0; i < 4; i++) bytes[i] = i;\n\
        const o: any = { a: 1, 'b c': 'x', f() { return this.a; } };\n\
        o[String(items.length)] = Math.max(1, half(items[0].get()));\n\
        delete o.a;\n\
        console.log(items.map((x) => x.get()), o, bytes[1], JSON.stringify(o), typeof readFileSync);\n\
        import('./later').catch(() => 0);\n";

    fn modules() -> Vec<(String, Module)> {
        let ast = perry_parser::parse_typescript(PROGRAM, "t.ts").expect("parse");
        let hir = perry_hir::lower_module(&ast, "t", "t.ts").expect("lower");
        vec![("t.ts".to_owned(), hir)]
    }

    #[test]
    fn facts_read_back_as_they_were_and_never_from_a_part() {
        let modules = modules();
        let list: Vec<_> = modules.iter().map(|(p, m)| (p.clone(), m)).collect();
        let facts = crate::compute(&list, &FactsConfig::default());
        let bytes = facts.to_bytes().expect("finished");
        assert_eq!(
            bytes,
            crate::compute(&list, &FactsConfig::default())
                .to_bytes()
                .unwrap(),
            "the analysis gives one result"
        );
        let back = ProgramFacts::from_bytes(&bytes, &list).expect("reads back");
        assert_eq!(back.to_bytes().unwrap(), bytes);
        assert!(!facts.bindings[0].numeric_functions.is_empty());
        for (a, b) in [
            (
                format!("{:?}", facts.bindings),
                format!("{:?}", back.bindings),
            ),
            (format!("{:?}", facts.sites), format!("{:?}", back.sites)),
            (
                format!("{:?}", facts.templates),
                format!("{:?}", back.templates),
            ),
        ] {
            assert_eq!(a, b);
        }
        assert_eq!(facts.digest_for("t.ts"), back.digest_for("t.ts"));
        for end in 0..bytes.len() {
            assert!(
                ProgramFacts::from_bytes(&bytes[..end], &list).is_none(),
                "{end}"
            );
        }
        assert!(ProgramFacts::from_bytes(&bytes, &[]).is_none());
    }

    #[test]
    fn an_activation_reads_back_and_gives_the_same_facts() {
        let modules = modules();
        let list: Vec<_> = modules.iter().map(|(p, m)| (p.clone(), m)).collect();
        let cfg = FactsConfig::default();
        let pass = crate::activation(&list, &cfg);
        let bytes = pass.to_bytes().expect("finished");
        let back = Activation::from_bytes(&bytes).expect("reads back");
        assert_eq!(back.to_bytes().unwrap(), bytes);
        assert_eq!(back.live_dynamic_imports(), pass.live_dynamic_imports());
        assert_eq!(back.work(), pass.work());
        assert!(Activation::from_bytes(&bytes[..bytes.len() - 1]).is_none());
        let facts = |given| crate::compute_with(&list, &cfg, Some(given)).to_bytes();
        assert_eq!(facts(pass), facts(back));
    }

    #[test]
    fn a_path_the_disk_answers_otherwise_analyses_again() {
        let folder = std::env::temp_dir().join(format!("perry-stored-{}", std::process::id()));
        let path = folder.to_str().unwrap();
        let _ = std::fs::remove_dir(&folder);
        assert!(!crate::gen_cjs::on_disk(path).1);
        let modules = modules();
        let list: Vec<_> = modules.iter().map(|(p, m)| (p.clone(), m)).collect();
        let cfg = FactsConfig::default();
        let facts = crate::compute(&list, &cfg).to_bytes().unwrap();
        let pass = crate::activation(&list, &cfg).to_bytes().unwrap();
        let reads = || {
            let facts = ProgramFacts::from_bytes(&facts, &list).is_some();
            (facts, Activation::from_bytes(&pass).is_some())
        };
        assert_eq!(reads(), (true, true));
        std::fs::create_dir(&folder).unwrap();
        let changed = reads();
        let within_the_build = crate::gen_cjs::on_disk(path).1;
        crate::forget_disk();
        let next_build = crate::gen_cjs::on_disk(path).1;
        std::fs::remove_dir(&folder).unwrap();
        assert_eq!(changed, (false, false));
        assert_eq!((within_the_build, next_build), (false, true));
        assert_eq!(reads(), (true, true));
    }

    #[test]
    fn numbers_read_back_at_their_limits() {
        fn same<T: Stored + PartialEq + std::fmt::Debug>(value: T) {
            let mut bytes = Vec::new();
            value.put(&mut bytes);
            let mut from = &bytes[..];
            assert_eq!(T::take(&mut from), Some(value));
            assert!(from.is_empty());
        }
        for n in [0, 1, -1, 63, -64, 64, i64::MAX, i64::MIN] {
            same(n);
            same(n as u64);
        }
        assert_eq!(u64::take(&mut &[0xff; 11][..]), None);
        assert_eq!(u8::take(&mut &[0x80, 0x02][..]), None);
    }

    #[test]
    fn a_stopped_analysis_is_not_stored() {
        let mut facts = ProgramFacts::default();
        assert!(facts.to_bytes().is_some());
        facts.stats.aborted = true;
        assert!(facts.to_bytes().is_none());
    }
}

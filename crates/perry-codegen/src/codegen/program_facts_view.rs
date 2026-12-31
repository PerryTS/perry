//! wpfacts (whole-program invariance facts, slice 1): the part of the
//! program's facts one module's codegen can observe.
//!
//! Slice 1 removed no check; codegen consumed only two things:
//! - `digest`, which goes into the module's object-cache key (an edit that
//!   changes a fact this module could use recompiles it);
//! - `contract_section`, the claims about the class templates this module
//!   defines. It is non-empty only in a contract build
//!   (`PERRY_CHECK_CONTRACTS=1`) and becomes a read-only `.perry_facts`
//!   section the runtime checks its dynamic operations against. Release
//!   builds carry no section.

use std::collections::BTreeMap;

use crate::module::LlModule;
use crate::read_log::{Fact, KeySet, Query, SiteSet, SiteTable, Table, hash_of, note};

/// The module's view. Slice 2 adds `elision`: the receiver facts of this
/// module's bindings and the layout facts of the classes they can hold,
/// which the zero-guard tier (`expr/wpfacts_access.rs`) consumes. The driver
/// folds a hash of it into `digest`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProgramFactsView {
    /// Observational diagnostics; excluded from every emitted-code digest.
    pub fallback: std::sync::Arc<crate::fallback_diag::Facts>,
    /// Known body classifications; absent without the verification mode.
    pub verification_bodies:
        Option<std::sync::Arc<std::collections::BTreeMap<(u32, String), bool>>>,
    pub verification_native:
        std::sync::Arc<std::collections::BTreeMap<u32, perry_api_manifest::NativeSignature>>,
    pub verification_module: Option<String>,
    pub verification_sites: Option<std::sync::Arc<Vec<crate::verify_facts::SiteClaim>>>,
    pub dynamic_code_reach: perry_hir::dynamic_code::DynamicCodeReach,
    /// The program's realm reach R, on the entry module only: its `main`
    /// emits the runtime layouts R reaches (DESIGN §3.2 item 9). Other
    /// modules emit no realm data.
    pub realm_reach: Option<std::sync::Arc<perry_hir::realm_reach::RealmReach>>,
    pub contract_section: std::sync::Arc<Vec<u8>>,
    pub elision: std::sync::Arc<ElisionFacts>,
}

impl ProgramFactsView {
    /// The facts' answer to a question a module noted ([`crate::read_log`]);
    /// `None`: not a question to them.
    pub(crate) fn answer(
        &self,
        query: &Query,
        places: &perry_hir::stable_hash::Places,
    ) -> Option<u64> {
        if let Query::InactiveBody(id, name) = query {
            let module = self.verification_module.as_deref().unwrap_or_default();
            return Some(hash_of(&self.verification_bodies.as_ref().is_some_and(
                |bodies| crate::verify_facts::is_inactive(module, bodies, *id, name),
            )));
        }
        self.elision.answer(query, places)
    }
}

/// What a binding (a local, or a function's `this`) can hold: instances of
/// these prefix-stable classes (F3 + F4), plus null/undefined when
/// `nullable`, plus anything else when `checked` (⊤ from interpreted or
/// unmodeled code, other objects, primitives). A `checked` binding's sites
/// compare the receiver's class id against `class_ids` and take their
/// complete generic operation on a miss (decision 150, 5b case 2); the
/// others need no receiver test beyond the nullish one. Bindings with no
/// prefix-stable class have no entry.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct FactsRecv {
    pub class_ids: Vec<u32>,
    pub nullable: bool,
    pub checked: bool,
}

/// A definite data birth field of a prefix-stable class (F1, F1', F2, F6).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FactsField {
    pub key: String,
    /// The birth slot (F3: the value lives there for the object's life).
    pub slot: u32,
    pub readonly: bool,
    /// F2 kind mask (`perry_wpfacts::KindFact::mask` layout: prims, bit 7
    /// object).
    pub kind_mask: u16,
    /// F6: readonly, holds only typed arrays that are never exposed,
    /// detached, transferred or resized.
    pub ta_stable: bool,
    /// F6 element kind (`perry_hir::TYPED_ARRAY_KIND_*`) when every typed
    /// array the field holds is an owner of that one kind.
    pub ta_kind: Option<u8>,
    /// A declared key (`perry_hir::ClassFieldOrigin::Declared`): the slot is
    /// known, presence is not. A read pairs the load with the hole compare;
    /// stores stay on the checked route (an add orders the key).
    pub declared: bool,
    /// A constructor-store reservation code can observe before the
    /// constructor stores it: the slot is the class's own (codegen's layout),
    /// presence is not. A read pairs the load with the hole compare; stores
    /// stay on the checked route (filling the hole adds the key).
    pub reserved: bool,
    /// R-HOLES-TRAIL (wpfacts `FieldFacts::adds_past_hole`): an earlier
    /// birth key may be absent when this key is added, so a store keeps the
    /// checked route, which orders the add. A read keeps the slot of a family.
    pub adds_past_hole: bool,
    /// The key may be absent when a later one is added, which then takes the
    /// slot in an object without a family layout (wpfacts `FieldFacts::cedes_slot`).
    pub cedes_slot: bool,
    /// The field holds only these bodies of this module (FVA): a call
    /// through it is a call of them. Empty when it may hold anything else.
    pub fns: Vec<FactsBody>,
    /// Holder facts: every value any write of any unit stores into the field
    /// is an instance of one of these prefix-stable classes, or (when
    /// `nullable`) null/undefined. A read of the field is then a receiver the
    /// facts prove (`wpfacts_access::receiver`): the field's proof travels
    /// with its holder. Empty when the field can hold anything else (⊤, a
    /// function, a builtin, another primitive, an instance of a class that
    /// is not prefix-stable), when its presence is not known (`declared`),
    /// or when interpreted code can run.
    pub classes: Vec<u32>,
    pub nullable: bool,
    /// The field's representation (wpfacts `FieldFacts::rep`, DESIGN-p4l1
    /// §3): `Arr` when the field, on every object of the class, holds only
    /// plain program Arrays for the object's whole life. A read of the
    /// field is a value of this representation (`FieldProof::array`).
    pub rep: FactsRep,
    /// I32 at rest, PR C (wpfacts `FieldFacts::rest`): the field is an I32
    /// lane of its class (`expr::rest_fields`), stored as an I32 word.
    pub rest: bool,
}

/// A plain compiled body of this module that a binding or a field holds
/// (FVA): a closure expression (`perry_closure_<prefix>__<id>`) or a
/// function declaration, with no rest parameter and no `arguments`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FactsBody {
    pub func_id: u32,
    /// Declared parameters: a call passing fewer pads with `undefined`.
    pub params: u32,
    pub closure: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct FactsClass {
    pub display: String,
    pub fixed_layout: bool,
    pub fields: Vec<FactsField>,
    /// RAYBOX15 (wpfacts `FieldFacts::absent`): keys no instance of the
    /// class holds and no object on its prototype chain holds, for the
    /// program's life: `[[Get]]` of one gives `undefined` (10.1.8.1).
    pub absent: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct FactsIndexedOwner {
    pub kind: u8,
    pub min_len: u32,
    pub exact_len: Option<u32>,
    /// R-TA-INBOUNDS (wpfacts `IndexedOwner::fixed_len`, rule TA-LEN): every
    /// value of the binding keeps at least this length for its whole life.
    pub fixed_len: Option<u32>,
    /// With `fixed_len`: every value is born by the code of the program's
    /// entry module (wpfacts `IndexedOwner::birth_module`), and no module
    /// imports the entry, so that code runs at run time only. Another
    /// module's may run while the program is compiled (`codegen::cteval`),
    /// and its values then come from an image.
    pub entry_born: bool,
    pub allocations: Vec<String>,
    /// R-SEAL-NAME (wpfacts `IndexedOwner::named`): a value was written under
    /// a name its chain does not declare; a store under a primitive key may
    /// run a setter of that name (`quiet::native_view` refuses it).
    pub named: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FactsNumericExpr {
    Integer(i64),
    Number(u64),
    Param(u32),
    Binary(perry_hir::BinaryOp, Box<Self>, Box<Self>),
    Unary(perry_hir::UnaryOp, Box<Self>),
    Sqrt(Box<Self>),
}
impl std::hash::Hash for FactsNumericExpr {
    fn hash<H: std::hash::Hasher>(&self, h: &mut H) {
        std::mem::discriminant(self).hash(h);
        match self {
            Self::Integer(n) => n.hash(h),
            Self::Number(n) => n.hash(h),
            Self::Param(n) => n.hash(h),
            Self::Binary(op, l, r) => {
                std::mem::discriminant(op).hash(h);
                l.hash(h);
                r.hash(h);
            }
            Self::Unary(op, v) => {
                std::mem::discriminant(op).hash(h);
                v.hash(h);
            }
            Self::Sqrt(v) => v.hash(h),
        }
    }
}
impl FactsNumericExpr {
    pub fn from_hir(e: &perry_hir::Expr) -> Option<Self> {
        use perry_hir::Expr;
        Some(match e {
            Expr::Integer(n) => Self::Integer(*n),
            Expr::Number(n) => Self::Number(n.to_bits()),
            Expr::LocalGet(id) => Self::Param(*id),
            Expr::Binary {
                op, left, right, ..
            } => Self::Binary(
                *op,
                Box::new(Self::from_hir(left)?),
                Box::new(Self::from_hir(right)?),
            ),
            Expr::Unary { op, operand } => Self::Unary(*op, Box::new(Self::from_hir(operand)?)),
            Expr::MathSqrt(e) => Self::Sqrt(Box::new(Self::from_hir(e)?)),
            _ => return None,
        })
    }
    pub(crate) fn to_hir(&self) -> perry_hir::Expr {
        use perry_hir::Expr;
        match self {
            Self::Integer(n) => Expr::Integer(*n),
            Self::Number(n) => Expr::Number(f64::from_bits(*n)),
            Self::Param(id) => Expr::LocalGet(*id),
            Self::Binary(op, l, r) => Expr::Binary {
                byte_offset: 0, /*HPOS*/
                op: *op,
                left: Box::new(l.to_hir()),
                right: Box::new(r.to_hir()),
            },
            Self::Unary(op, v) => Expr::Unary {
                op: *op,
                operand: Box::new(v.to_hir()),
            },
            Self::Sqrt(v) => Expr::MathSqrt(Box::new(v.to_hir())),
        }
    }
}
/// A value's one representation (wpfacts `Rep`). It has no order (the
/// derived one is not the lattice); every encoding decision goes through
/// `FactsRep::encoding`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FactsRep {
    Boxed,
    F64,
    I32,
    /// wpfacts `Rep::I64`: a local of integers inside ±(2^53 - 1) that its
    /// body holds as an i64 (`expr::int64_local`). Its encoding is `F64`.
    I64,
    /// Only plain program Arrays (wpfacts `Rep::Arr`, DESIGN-p4l1 §2.1):
    /// the slot holds the NaN-boxed pointer word, as a Boxed one does.
    Arr(FactsArrRep),
}

/// wpfacts `ArrRep`: what every Array the value may hold has for its whole
/// life (`length >= floor` and `capacity >= floor`; `dense`: no hole below
/// `floor`; `fixed`: never grows, so never forwarded; `im`: never written
/// after its birth, which `ElisionFacts::immutable_arrays` turns into a
/// fact about a local), and the representation of its elements.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FactsArrRep {
    pub elem: FactsElemRep,
    pub floor: u32,
    pub dense: bool,
    pub fixed: bool,
    pub im: bool,
    /// wpfacts `ArrRep::at_rest` (I32 at rest, PR B): every Array the value
    /// may hold stores its elements as I32 words (`expr::rest_elems`), so a
    /// rep-keyed load decodes the word through that accessor (B2).
    pub at_rest: bool,
    /// wpfacts `ArrRep::noptr` (R-NOPTR-ELEM): no element word of any Array
    /// the value may hold is ever a pointer (a double, an INT32 box, a
    /// singleton special or the hole), so a Boxed store retires none.
    pub noptr: bool,
}

/// wpfacts `ElemRep`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FactsElemRep {
    Boxed,
    F64,
    I32,
}

/// wpfacts `RecRep`: the admitted template, and whether
/// `undefined` is among the values (`opt`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FactsRecRep {
    pub tmpl: u32,
    pub opt: bool,
}

/// An admitted value record's layout (wpfacts `RecordLayout`): its keys in
/// birth order, and the class its literal lowers to (`new __AnonShape_*`),
/// `None` for a literal that stays an `Expr::Object`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FactsRecordLayout {
    pub class_id: Option<u32>,
    pub keys: Vec<String>,
    /// Per key: the field holds only Numbers (wpfacts `FieldRep::F64` or
    /// `I32`), so its lane is a plain double; the other lanes hold a
    /// NaN-boxed immediate.
    pub numeric: Vec<bool>,
    /// Per key: the field holds only int32 Numbers, never `-0` (wpfacts
    /// `FieldRep::I32`); implies `numeric`. Empty when unknown.
    pub int32: Vec<bool>,
}

/// VR-3b: the locals that hold a record's lanes (`value_records`):
/// the presence local when the record may be absent, and one local per
/// layout key.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FactsRecordLanes {
    pub tmpl: u32,
    pub present: Option<u32>,
    pub fields: Vec<u32>,
}

/// A function the `value_records` rewrite gave record parameters or a
/// record result: `F$sig` drops the entry prologue (`prologue_len`
/// statements at `prologue_at`) and receives each such parameter as its
/// lanes; `ret`: it returns its result lanes.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FactsRecordFn {
    pub prologue_at: usize,
    pub prologue_len: usize,
    pub params: Vec<Option<FactsRecordLanes>>,
    pub ret: bool,
}

/// How a template's copy is written (`value_records::Shape`): `new <class>`
/// whose argument `j` is layout key `order[j]`, or an object literal of the
/// layout keys.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FactsRecordBirth {
    pub class: Option<String>,
    pub order: Vec<usize>,
}

/// wpfacts `Enc`: how a slot's word is stored and passed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FactsEnc {
    Boxed,
    F64,
    I32,
}

impl FactsArrRep {
    /// The storage never moves: no growth reallocates it, so its header is
    /// never forwarded. A fixed length, or an at-rest Array, whose length
    /// is fixed or moves only inside the capacity its birth reserved
    /// (wpfacts `rest_elems::reserve`).
    pub fn unmoved(self) -> bool {
        self.fixed || self.at_rest
    }

    /// The join (says less) of two array reps, wpfacts `ArrRep::join`.
    pub fn join(a: FactsArrRep, b: FactsArrRep) -> FactsArrRep {
        use FactsElemRep::{Boxed, F64, I32};
        FactsArrRep {
            elem: match (a.elem, b.elem) {
                (Boxed, _) | (_, Boxed) => Boxed,
                (F64, _) | (_, F64) => F64,
                (I32, I32) => I32,
            },
            floor: a.floor.min(b.floor),
            dense: a.dense && b.dense,
            fixed: a.fixed && b.fixed,
            im: a.im && b.im,
            at_rest: a.at_rest && b.at_rest,
            noptr: a.noptr && b.noptr,
        }
    }
}

impl FactsRep {
    /// The slot encoding: an `Arr` slot holds the Boxed word.
    pub fn encoding(self) -> FactsEnc {
        match self {
            FactsRep::Boxed | FactsRep::Arr(_) => FactsEnc::Boxed,
            FactsRep::F64 | FactsRep::I64 => FactsEnc::F64,
            FactsRep::I32 => FactsEnc::I32,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FactsNumericFunction {
    pub params: Vec<u32>,
    pub expression: FactsNumericExpr,
}

/// ONCHANGE3: what a direct call of a method body's public entry
/// `perry_method_<prefix>__<Class>__<m>` passes, read from the body's own
/// parameters exactly as the defining module registers them
/// (`codegen/mod.rs` `method_param_counts` / `method_has_rest` /
/// `method_has_synthetic_arguments`): the entry is `double (double this,
/// double x params)`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct DirectAbi {
    pub params: u32,
    pub rest: bool,
    pub synthetic_arguments: bool,
    /// A user-written rest parameter (not the synthetic `arguments` one).
    pub user_rest: bool,
}

/// The kind of a named accessor site (`ElisionFacts::accessors`).
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum AccessorKind {
    /// An ordinary `o.k` read.
    Get,
    /// A compound's GetValue (13.15.3 step 2, `Expr::compound_get`).
    UpdateGet,
    /// A named store `o.k = v`, or a compound's PutValue.
    Set,
}

/// Verification projection of a binding at a normal async resume.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct FactsResume {
    pub primitives: u16,
    pub classes: Vec<u32>,
    pub other: bool,
    pub interval: Option<(i64, i64)>,
    pub zero_tol: bool,
}

/// A call whose every receiver class names its method body, or lacks the method
/// (`ElisionFacts::class_method_calls`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct ClassMethodCall {
    /// What else may reach the receiver beside those instances:
    /// `Some(false)` nothing, `Some(true)` `null` or `undefined`, `None`
    /// another value (the record then answers per class only).
    pub nullish: Option<bool>,
    /// Class id -> the holder's method symbol and its ABI, by class id.
    pub targets: Vec<(u32, String, DirectAbi)>,
    /// R-ABSENT-ARM: the receiver classes whose instances never have the
    /// method (`SiteFacts::class_absent`), sorted: the call throws a TypeError
    /// there once its arguments ran.
    pub absent: Vec<u32>,
}

/// The facts store: each field is a [`Table`], [`KeySet`] or [`Fact`] that
/// notes what it is asked (`crate::read_log`) under the field's own number.
/// A field whose keys hold source positions is a [`SiteTable`] or a
/// [`SiteSet`].
/// `own` fields hold what the module's lowering derived itself; the store
/// never fills them.
macro_rules! facts_store {
    (
        $(#[$meta:meta])*
        pub struct $name:ident {
            $( $(#[$doc:meta])* pub $field:ident: $kind:ident<$($arg:ty),+>, )*
        }
        own {
            $( $(#[$own_doc:meta])* pub $own:ident: $own_ty:ty, )*
        }
    ) => {
        /// The number of each field in the log, after the class layout tables'.
        #[allow(non_camel_case_types)]
        #[derive(Clone, Copy)]
        #[repr(u8)]
        pub enum FactsTable {
            LayoutTables = 31,
            $( $field, )*
        }

        $(#[$meta])*
        pub struct $name {
            $( $(#[$doc])* pub $field: $kind<$($arg,)+ { FactsTable::$field as u8 }>, )*
            $( $(#[$own_doc])* pub $own: $own_ty, )*
        }

        impl $name {
            /// The answer to a question a module noted; `None`: not a question
            /// to these facts.
            fn answer_field(
                &self,
                table: u8,
                query: &Query,
                places: &perry_hir::stable_hash::Places,
            ) -> Option<u64> {
                $( if table == FactsTable::$field as u8 {
                    return self.$field.answer_noted(query, places);
                } )*
                None
            }
        }
    };
}

facts_store! {
/// The slice-2 elision inputs of one module.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct ElisionFacts {
    /// Verification only. A missing entry makes no claim, an empty set
    /// claims the continuation never receives a value.
    pub resume_inputs: Table<u32, FactsResume>,
    /// Local id → receiver facts.
    pub locals: Table<u32, FactsRecv>,
    /// HIR function id → receiver facts of its `this`.
    pub this_of: Table<u32, FactsRecv>,
    /// Local id → the bodies it holds, when it holds nothing else (FVA): a
    /// call through it is a call of them.
    pub local_bodies: Table<u32, Vec<FactsBody>>,
    /// Local id → the class id of the one class object it holds, when it
    /// holds nothing else (FVA 3.4): `x.k(...)` is `C.k(...)`.
    pub local_classes: Table<u32, u32>,
    /// R-NEW-CLASS: `new f(..)` byte offset -> the class id of the one class
    /// object its callee holds at every copy, nothing else (wpfacts
    /// `ModuleBindings::new_classes`): the construct is that class's.
    pub new_classes: SiteTable<u32, u32>,
    /// HIR function ids of this module some `new f(..)` of the program, in
    /// any module, may construct (wpfacts `ModuleBindings::constructed`). It
    /// chooses which bodies arm a function constructor's run
    /// (`layout_desc::function_families`), whose run-time check is the proof.
    pub constructed: KeySet<u32>,
    pub indexed_owners: Table<u32, FactsIndexedOwner>,
    pub number_inputs: KeySet<u32>,
    /// Locals that hold only Numbers and `undefined` (at least a Number):
    /// their ToInt32 runs no user code (`expr::int32_shadow`).
    pub undef_number_inputs: KeySet<u32>,
    /// The interval of such a binding that also holds `undefined`: every
    /// Number it holds is an integer in it, never `-0` (`BindingFacts::int_range`).
    pub undef_integer_ranges: Table<u32, (i64, i64)>,
    /// Number bindings whose every value is an int32 (the wpfacts interval
    /// proof, `BindingFacts::int_range`), never an observable `-0`.
    pub int32_inputs: KeySet<u32>,
    /// R-TOINT-USES (wpfacts `toint_uses`): bindings that hold integer
    /// Numbers inside the int32 range, `undefined` or `null`, and whose every
    /// read is a use ToInt32 of the value answers alike (a bitwise operand, a
    /// truthiness test, `==`/`===` against a nonzero int32 literal).
    pub toint32_inputs: KeySet<u32>,
    /// −0 tolerance (wpfacts PR D): the `int32_inputs` whose values may hold
    /// a `-0` no use observes (`BindingFacts::zero_tol`). Check mode admits
    /// `-0` entering their slot, and a sign-observing operation reading one
    /// is a false proof (`verify_facts::zero_sign`).
    pub zero_tolerant_locals: KeySet<u32>,
    /// Some Array element node keeps its interval by −0 tolerance
    /// (`ProgramFacts::zero_sign_tolerated_elems`): check mode's I32
    /// element witness admits `-0` (the element rep carries no bit).
    pub zero_tolerant_elems: Fact<bool>,
    /// Check mode (VFZERO1, wpfacts `zero_absorbs`): the `+`/`-`/`*` sites,
    /// `(byte offset, operator, nest)`, whose result the zero-sign solve
    /// claimed never `-0` over a tolerated operand, with the side mask of
    /// those operands (1 left, 2 right). `verify_facts::zero_sign::absorb`
    /// tests the claim where the operation runs.
    pub zero_absorbs: SiteTable<(u32, u8, u8), u8>,
    /// The families `family_reach` says are never created or observed
    /// (`FamilyReach::never`, a bit per family in table order); 0 without
    /// the fact. Check mode's family claim only: no lowering reads it.
    pub family_never: Fact<u64>,
    /// (class id, key) of the fields whose nodes keep an int32 interval by
    /// −0 tolerance (wpfacts `FieldFacts::zero_tol`): the field-rep witness
    /// admits `-0` for them only.
    pub zero_tolerant_fields: KeySet<(u32, String)>,
    /// Local id → the representation the whole-program facts give it
    /// (`internals/representation.md` §3, wpfacts `BindingFacts::rep`). A local the
    /// facts cover takes exactly this one; codegen does not choose.
    pub local_reps: Table<u32, FactsRep>,
    /// The `int32_inputs` whose interval is non-negative.
    pub nonneg_int32_inputs: KeySet<u32>,
    /// Each of the `int32_inputs` with its interval (wpfacts
    /// `BindingFacts::int_range`): every value the binding ever holds lies
    /// in it. Codegen's range proofs read it for a proven int32 `let`
    /// (`expr::range_facts::facts_local_range`).
    pub int32_ranges: Table<u32, (i64, i64)>,
    /// The interval of each local the facts give `I64` (wpfacts
    /// `BindingFacts::int_range`, inside ±(2^53 - 1)).
    pub int64_ranges: Table<u32, (i64, i64)>,
    /// The interval of each `number_inputs` binding with an interval proof
    /// (wpfacts `BindingFacts::int_range`): every value it holds is an
    /// integer Number in it (`collectors::bigint64_locals`).
    pub integer_ranges: Table<u32, (i64, i64)>,
    /// R-KEY-INTEGRAL: Number bindings with an interval proof that reaches
    /// past ±2^53 (wpfacts `BindingFacts::int_range`, a bound is ±`BIG`): every
    /// value is an integer Number, finite; never NaN or an infinity. A
    /// typed-array key of one converts once (`expr::typed_element`
    /// `integral_key`).
    pub integral_inputs: KeySet<u32>,
    /// Local id → it holds only strings and ordinary Arrays: `x.length` is a
    /// Number.
    pub length_number_inputs: KeySet<u32>,
    /// Locals whose every value is an `arguments` object (wpfacts
    /// `BindingFacts::args_only`): their `x.length` and `x[i]` reads take
    /// the arm the birth word guards (`expr::index_get::arguments_rep`).
    pub arguments_locals: KeySet<u32>,
    /// Local id → the one constant `length` of every value it holds: each
    /// is a program Array literal whose birth length never moves (wpfacts
    /// `BindingFacts::const_length`).
    pub const_length_inputs: Table<u32, i64>,
    /// Locals that are a rooted `const` holding only immutable program
    /// Arrays (wpfacts `BindingFacts::immutable_array`): every read that
    /// yields a value yields an Array nothing writes after its birth.
    pub immutable_arrays: KeySet<u32>,
    /// Locals whose every value is `true` or `false` (wpfacts
    /// `BindingFacts::booleans`): the truthiness of a read is one compare
    /// (`expr::booleans`).
    pub boolean_locals: KeySet<u32>,
    /// Locals whose every value is `true`, `false`, `undefined` or `null`
    /// (wpfacts `BindingFacts::nullish_booleans`): the truthiness of a read
    /// is one compare (`expr::booleans`).
    pub nullish_boolean_locals: KeySet<u32>,
    /// Locals that hold no Array unknown code can reach (wpfacts
    /// `BindingFacts::unheld_arrays`); filled only with `arrays_may_be_held`.
    pub unheld_array_locals: KeySet<u32>,
    /// Rule R-TYPEOF-SET (wpfacts `BindingFacts::typeof_kinds`): locals
    /// whose every object is a plain program object (a `POINTER_TAG` word
    /// without [[Call]]), with their primitive kinds (wpfacts `model::prim`
    /// bits): `typeof` of a read is a tag test (`expr::typeof_set`).
    pub typeof_locals: Table<u32, u16>,
    /// Rule R-SITE-ARR-NULLISH (wpfacts `site_reps`): by `element_offset`,
    /// the `Arr` rep of an element read's receiver at the site, and whether
    /// it may also be `undefined`/`null` (`index_get::proven_array`).
    pub site_arr_reps: SiteTable<u32, (FactsArrRep, bool)>,
    /// Locals whose Arrays keep their length while the function that
    /// declares them runs (wpfacts `BindingFacts::stable_length`), with
    /// `stable_front` (`expr::held_len`).
    pub stable_length_locals: Table<u32, bool>,
    /// Locals whose Arrays change their length, in the functions that can
    /// name them, only through that name (wpfacts
    /// `BindingFacts::named_length`; `stmt::loops::named_len`).
    pub named_length_locals: KeySet<u32>,
    /// For-of record sources that hold only sync generator objects whose
    /// iteration protocol is the intrinsic one (wpfacts
    /// `BindingFacts::generator_source`): the loop steps resume the
    /// generator body directly (`array_record_stack`).
    pub generator_sources: KeySet<u32>,
    /// What each located read or call may evaluate to (wpfacts
    /// `value_kinds`, `perry_hir::ValueKinds`), by position and site key. Only
    /// `PERRY_VERIFY_FACTS=1` reads it (`verify_facts::value_kinds`).
    pub value_kinds: SiteTable<(u32, String), u16>,
    /// Quiet sites (wpfacts `quiet_sites`; `crate::quiet`): the named reads
    /// (byte offset, key) and element sites (`element_offset`) that run no
    /// program code, the named reads and element reads whose value is a
    /// primitive, and the locals that hold a primitive and no object.
    pub quiet_reads: SiteSet<(u32, String)>,
    /// Method sites (wpfacts `method_sites`; `crate::method_site`): what the
    /// solve proves of a by-name method call's receiver values, by the
    /// site's key and the method name (`perry_hir::folded_call::SITE_*` bits).
    pub method_sites: SiteTable<(perry_hir::folded_call::Site, String), u16>,
    pub quiet_elements: SiteSet<u32>,
    /// Primitive keys that cannot intercept a typed-array store.
    pub quiet_ta_store_keys: SiteSet<u32>,
    pub numeric_ta_store_keys: SiteSet<u32>,
    /// Rule R-TA-KEY-MISS (wpfacts `ModuleBindings::ta_key_miss`): element
    /// reads whose key may be `undefined` and then misses, running no code.
    pub ta_key_miss: SiteSet<u32>,
    /// Typed-array element sites (wpfacts `ta_elements`, R-TA-SITE): by
    /// `element_offset`, the owner kind every receiver value of the site
    /// has, with bit 0x80 when it may also be `null` or `undefined`
    /// (R-TA-SITE-NULLISH; `expr::typed_element::site_proof`).
    pub ta_elements: SiteTable<u32, u8>,
    /// R-TA-VIEW: the `ta_elements` sites whose receiver may be a
    /// `subarray` view of an owner of the site's kind
    /// (`expr::typed_element::site_view`).
    pub ta_view_elements: SiteSet<u32>,
    pub primitive_reads: SiteSet<(u32, String)>,
    pub primitive_elements: SiteSet<u32>,
    pub primitive_locals: KeySet<u32>,
    /// Class fields (class id, key) every store of the program puts only
    /// Booleans into (wpfacts `FieldFacts::booleans`,
    /// `FieldProof::booleans`).
    pub boolean_fields: KeySet<(u32, String)>,
    /// Class fields (class id, key) every store puts only `true`, `false`,
    /// `undefined` or `null` into (wpfacts `FieldFacts::nullish_booleans`).
    pub nullish_boolean_fields: KeySet<(u32, String)>,
    /// (class id, storage key) of a private instance field every instance of
    /// the class gets at one slot. The program's public keys are strings, so
    /// a row of `classes` would also answer for a public key spelled like the
    /// storage key; these rows answer for a private access alone
    /// (`expr::private_facts`).
    pub private_fields: Table<(u32, String), FactsField>,
    /// Class ids of the literal-shape classes whose template the facts admit
    /// as a value record (VR-2, `PERRY_FACTS_VALUE_RECORDS=1`):
    /// check mode claims their instances at birth and witnesses every
    /// compiled identity comparison (`expr/record_witness.rs`). Empty with
    /// the switch off.
    pub record_classes: KeySet<u32>,
    /// Local id → the value record it holds (wpfacts `Rep::Record` of the
    /// binding, VR-3a): its fields by value (`value_records`).
    /// Empty with `PERRY_FACTS_VALUE_RECORDS` off.
    pub record_locals: Table<u32, FactsRecRep>,
    /// Template id → the layout of an admitted value record that some
    /// `record_locals` entry names.
    pub record_layouts: Table<u32, FactsRecordLayout>,
    /// Value records VR-4b (wpfacts `records::export`): what holds a record
    /// array, a `GC_TYPE_RECORD_ARRAY` whose elements are records of the
    /// named template (its layout is in `record_layouts`), inline. A binding
    /// (local id); a named read (byte offset and key); an empty array
    /// literal that is the whole value of a `let` or a local assignment
    /// (local id), of a named store (its element offset), of a class field
    /// initializer (class id, field): the births. Only the record-array
    /// intrinsics touch such an array (`value_records`).
    pub record_array_locals: Table<u32, u32>,
    pub record_array_reads: SiteTable<(u32, String), u32>,
    pub record_array_birth_locals: Table<u32, u32>,
    pub record_array_birth_stores: SiteTable<u32, u32>,
    pub record_array_birth_fields: Table<(u32, String), u32>,
    /// Local id → the constant contents of every value it holds: such a
    /// local whose Arrays are all born from literals of these constant
    /// Numbers, as bit patterns (wpfacts `BindingFacts::const_elems`).
    pub const_arrays: Table<u32, Vec<u64>>,
    /// Method call byte offset → each argument's integer interval at the
    /// call (wpfacts `ModuleBindings::call_arg_ranges`).
    pub call_arg_ranges: SiteTable<u32, Vec<Option<(i64, i64)>>>,
    /// Method call byte offsets whose result is a Number at every copy
    /// (wpfacts `ModuleBindings::number_calls`, `facts_rep::number_call`).
    pub number_calls: SiteSet<u32>,
    /// Call span (`Expr::Call::byte_offset`, `byte_end`) → the primitive
    /// kinds (a wpfacts `prim` mask) its result holds at every copy, and
    /// nothing else (wpfacts `ModuleBindings::call_kinds`,
    /// `expr::facts_string`).
    pub call_kinds: SiteTable<(u32, u32), u16>,
    /// `IndexGet::element_offset` → the read's receivers are program Arrays
    /// whose storage never moves (wpfacts `ModuleBindings::element_reads`,
    /// `expr::index_get::proven_array`).
    pub element_reads: SiteTable<u32, FactsElementRead>,
    /// Method call byte offset → the call is a field element read of its
    /// receiver (wpfacts `ModuleBindings::field_read_calls`, b1).
    pub field_read_calls: SiteTable<u32, FactsFieldReadCall>,
    /// P2: typed signatures by HIR function id (wpfacts
    /// `ModuleBindings::signatures`).
    pub signatures: Table<u32, FactsSignature>,
    /// P2: call byte offset -> the one same-module body (HIR function id) a
    /// typed entry serves (wpfacts `typed_calls`).
    pub typed_calls: SiteTable<u32, u32>,
    /// Element reads (by `element_offset`) whose value the facts prove a
    /// plain Number; `true` when it may also be `undefined` (wpfacts
    /// `canonical_numbers`, P3 B1).
    pub number_element_reads: SiteTable<u32, bool>,
    /// The `number_element_reads` whose Numbers are all int32s (wpfacts
    /// `int32_element_reads`): `expr::int32_operand` converts such a value
    /// with one truncation.
    pub int32_element_reads: SiteSet<u32>,
    /// Check mode: element reads (by `element_offset`) whose past-the-end
    /// `undefined` the facts withheld, with the least length lower bound of
    /// their receivers (wpfacts `ModuleBindings::element_floors`, PR-C1;
    /// `expr::index_get::elem_floor`).
    pub element_floors: SiteTable<u32, u32>,
    /// Module binding (local id) → the one integer Number it holds for the
    /// whole program (wpfacts `ModuleBindings::const_numbers`, N6): a read
    /// of its module global is that constant (`expr::literals_vars::facts_const_number`).
    pub const_numbers: Table<u32, i64>,
    /// Element reads (by `element_offset`) whose key is an integer Number at
    /// every copy, with its interval (wpfacts `ModuleBindings::element_keys`,
    /// PR-C2; `expr::index_get::proven_array`).
    pub element_keys: SiteTable<u32, (i64, i64)>,
    /// Element sites (reads and stores, by `element_offset`) whose key is an
    /// integer Number inside the int32 range at every copy, with its
    /// interval (wpfacts `ModuleBindings::key_signs`;
    /// `expr::index_key::key_fact`).
    pub key_signs: SiteTable<u32, (i64, i64)>,
    /// Element sites (reads and stores, by `element_offset`) whose key is a
    /// non-negative integer Number at every copy and may lie past the int32
    /// range, with its interval (wpfacts `ModuleBindings::wide_keys`;
    /// `expr::index_key::split_key_fact`).
    pub wide_keys: SiteTable<u32, (i64, i64)>,
    /// Index stores (by `element_offset`) whose key the facts took to be at
    /// most the Array's length when the store runs (wpfacts
    /// `ModuleBindings::inbounds_stores`): no lowering reads it; check mode
    /// tests the claim (`array_rep::witness_in_bounds_store`).
    pub inbounds_stores: SiteSet<u32>,
    /// In-bounds reads (by `element_offset`; wpfacts
    /// `ModuleBindings::inbounds_reads`): the key is an integer in
    /// `[0, length)` of the Array read; `true` when the slot is a present
    /// element too (`index_get::proven_array::RepRead::kept`).
    pub inbounds_reads: SiteTable<u32, bool>,
    /// The read and call sites the solve judges dead (wpfacts
    /// `Verdict::Dead`: no value reaches the receiver, so the site never
    /// runs), as (SWC 1-based start, key). Only `PERRY_VERIFY_FACTS=1` reads
    /// it: each such site reports and exits when reached
    /// (`verify_facts::dead_site`).
    pub dead_sites: SiteSet<(u32, String)>,
    /// I32 at rest, PR B (wpfacts `ModuleBindings::rest_reads` /
    /// `rest_writes` / `rest_births`; `expr::rest_elems`): element reads and
    /// stores (by `element_offset`) whose every receiver is an at-rest
    /// Array, with the least floor of those Arrays, and the `fill` call
    /// offsets of at-rest births. `rest_reserves`: the births that reserve
    /// a capacity (wpfacts `rest_elems::reserve`), with it.
    pub rest_reads: SiteTable<u32, u32>,
    pub rest_writes: SiteTable<u32, u32>,
    pub rest_births: SiteSet<u32>,
    pub rest_reserves: SiteTable<u32, u32>,
    /// Local id of a `let x = []` → the slots its birth reserves (wpfacts
    /// `list_caps`: a list a repeated push reaches, or one with a static
    /// push bound). Empty with `PERRY_LIST_BIRTH_CAPACITY=0`.
    pub list_capacities: Table<u32, u32>,
    /// The fill pushes of at-rest push-filled births (wpfacts
    /// `ModuleBindings::rest_pushes`; `expr::rest_elems::push_len`): the
    /// byte offset of a push's receiver `this.k`, with the Array's final
    /// length.
    pub rest_pushes: SiteTable<u32, u32>,
    /// The receiver `this.k` of every fill push (wpfacts
    /// `ModuleBindings::fill_push_recvs`), by its byte offset: a read of the
    /// Array while it is being born.
    pub fill_push_recvs: SiteSet<u32>,
    /// The fill births (wpfacts `ModuleBindings::fill_births`;
    /// `expr::fill_birth`): the `fill` call offset of a fused fill `new
    /// Array(k).fill(v)` that is one birth, with its length `k`.
    pub fill_births: SiteTable<u32, u32>,
    /// I32 at rest, PR C: every key some class stores in an I32 lane
    /// (`FactsField::rest`): each site of such a key is lowered by
    /// `expr::rest_fields`, before every other tier.
    pub rest_keys: KeySet<String>,
    /// The named reads (by byte offset, this module's) whose receiver may
    /// hold an instance with an I32 lane at the read's key, with the lane's
    /// slot when every receiver value is such an instance at that slot or
    /// nullish (`u32::MAX` otherwise; wpfacts `ModuleBindings::
    /// rest_lane_reads`): every other read of a lane key that has an offset
    /// sees no lane and keeps its ordinary tiers.
    pub rest_lane_reads: SiteTable<u32, u32>,
    pub indexed_metadata_pristine: Fact<bool>,
    /// GUARDS1 class 3: compiled code never writes a typed view's metadata
    /// accessors on a typed-array or Buffer prototype nor relinks one
    /// (wpfacts `typed_metadata_written`), and no interpreted code runs: the
    /// runtime's `PERRY_TYPED_NAMED_PROPS_INVALIDATED` is never set, so the
    /// typed metadata fast paths test nothing
    /// (`property_get::typed_named::emit_named_props_pristine`).
    pub typed_metadata_unwritten: Fact<bool>,
    pub numeric_functions: Table<u32, FactsNumericFunction>,
    /// Class id → its own statics that hold their definition for the
    /// program's life (FVA 3.4): a call of one is its declaration, unguarded.
    pub class_statics: Table<u32, Vec<String>>,
    /// Class id → layout facts (prefix-stable classes only).
    pub classes: Table<u32, FactsClass>,
    /// Class id → the class ids of its parent chain as the facts see it
    /// (wpfacts `TemplateFacts::ancestors`, the leaf's parent first), for a
    /// prefix-stable class with a class parent; no entry: no class parent.
    /// When the class's templates disagree the chain ends in `u32::MAX`,
    /// which no family chain holds. A family class's direct field access
    /// (D-CG1) requires its family parent chain to be this chain
    /// (`wpfacts_access::family_slot`).
    pub class_ancestors: Table<u32, Vec<u32>>,
    /// Contract build: every elided site asserts its facts at run time.
    pub contracts: Fact<bool>,
    /// MATHC1 (`PatchedBuiltins::namespace_pairs_by_verdict`): each
    /// namespace pair `NamespacePatched(ns) ? generic : intrinsic` is lowered
    /// as one arm, the intrinsic when `native_member_calls` proves the
    /// generic call reads the original builtin, else the generic call.
    pub namespace_pair_arms: Fact<bool>,
    /// Compiled code never writes `%Function.prototype%.bind`, `.name` or
    /// `.length` (wpfacts `fnproto_bind_written`): a `bind` site on a
    /// base-shape function needs no `Pristine(Function)` test (`expr/function_bind.rs`).
    pub fnproto_bind_unwritten: Fact<bool>,
    /// #13645: compiled code never changes which `@@iterator` an array
    /// finds (wpfacts `array_iteration_written`); interpreted code writes
    /// none (owner rule 2026-11-29): array iteration needs no iteration-member read
    /// (`expr::array_iteration_facts`).
    pub array_iteration_unwritten: Fact<bool>,
    /// Unknown code may run and hold arrays (wpfacts `arrays_may_be_held`): a
    /// walk whose source is not one of `unheld_array_locals` asks its array.
    pub arrays_may_be_held: Fact<bool>,
    /// #13645: `%ArrayIteratorPrototype%` and its chain never gain or change
    /// `next` or `return` (wpfacts `array_iterator_close_written`); interpreted
    /// code writes none: an array record never checks `next`, and its
    /// IteratorClose finds no `return` (the closing of an array record is
    /// unobservable and emitted as nothing).
    pub array_iterator_close_unwritten: Fact<bool>,
    /// Whole-program constructor heritage proofs, keyed by class identity:
    /// the class the evaluated `extends` value is (`None`: no class parent).
    pub super_unrelinked: Table<u32, Option<u32>>,
    /// Compiled code cannot replace Function.prototype.call/apply.
    pub fnproto_borrow_unwritten: Fact<bool>,
    /// The source offsets (the callee read's, as the solver records a call
    /// site) of this module's method calls whose verdict is
    /// `Verdict::NativeMember`: the member they read is proven to be the
    /// intrinsic. A host-object call (`console.log(...)`) binds to the
    /// intrinsic only here; every other one reads the property and calls it.
    pub native_member_calls: SiteSet<u32>,
    /// The `X.call(..)` / `X.apply(..)` sites of `native_member_calls` whose
    /// intrinsic is `Function.prototype`'s own `call` / `apply` (wpfacts
    /// `function_member_calls_of`), not another builtin's member of that
    /// name (`Reflect.apply`).
    pub function_member_calls: SiteSet<u32>,
    /// HASOWN6: the source offsets (the `call` read's) of this module's
    /// `X.call(a0, a1, ..)` calls whose receiver is proven to be exactly the
    /// realm's `Object.prototype.hasOwnProperty` and whose `call` is the
    /// intrinsic `Function.prototype.call` (wpfacts `has_own_calls_of`):
    /// the call is hasOwnProperty with `this = a0`
    /// (`expr::method_site::try_lower_proven_has_own_call`).
    pub has_own_calls: SiteSet<u32>,
    /// OHOP: the source offsets (the `hasOwnProperty` read's) of this
    /// module's `o.hasOwnProperty(k)` calls proven to read the realm's
    /// `Object.prototype.hasOwnProperty` on every object receiver, the others
    /// nullish (wpfacts `has_own_methods_of`): the call is hasOwnProperty
    /// with `this = o` (`expr::method_site::try_lower_proven_has_own_method`).
    pub has_own_methods: SiteSet<u32>,
    /// HASOWN7: the named reads (source offset, key) whose evaluation runs
    /// no code and completes normally (wpfacts `pure_reads_of`): an own data
    /// property of the realm's global object, a builtin namespace or
    /// `Object.prototype` no store reaches. A read whose value is unused may
    /// be left out (`expr::method_site::pure_member_path`).
    pub pure_reads: SiteSet<(u32, String)>,
    /// R-KNOWN-READ: the named reads (source offset, key) that give one value
    /// at every receiver (wpfacts `known_reads_of`): the integer Number or
    /// `None` for `undefined`, and whether the receiver may be nullish.
    pub known_reads: SiteTable<(u32, String), (Option<i64>, bool)>,
    /// The named reads (source offset, key) proven to call a `URL.prototype`
    /// attribute getter (wpfacts `url_getter_reads_of`: every receiver a URL,
    /// no store reaches the getter). Codegen calls the getter's body
    /// (`expr::wpfacts_access::try_lower_url_getter`). Interpreted code
    /// writes no builtin member (INTERP PREMISE, owner 2026-11-29).
    pub url_getter_reads: SiteSet<(u32, String)>,
    /// The source offsets (the member's, as the solver records the site) of
    /// this module's named accessor sites, keyed by the site's kind: a store
    /// whose verdict is `Verdict::AccessorSet`, a read (or a compound's
    /// GetValue) whose verdict is `Verdict::AccessorGet`. Value: the program
    /// class id whose prototype holds the one setter the store calls
    /// (10.1.9.2 OrdinarySet step 3) or the one getter the read calls
    /// (10.1.8.1), and that accessor's symbol, named from the holder's own
    /// module and class (the module that defines the class emits it; any
    /// other module declares it), not from this module's class table.
    /// The flag is `nullable` (COVER3): the receiver can also be
    /// `undefined` / `null` (never another primitive), so the site keeps its
    /// one receiver test, whose nullish edge is the complete operation (the
    /// [[Set]] throws the TypeError after the value was evaluated, 13.15.2;
    /// the [[Get]]'s ToObject throws, 6.2.5.5, 7.1.18).
    /// A site is (module, start, kind): an ordinary read and a compound's
    /// GetValue can stand at one offset with one key (`o.k.k += 1`).
    pub accessors: SiteTable<(u32, String, AccessorKind), (u32, String, bool)>,
    /// ONCHANGE2: this module's named method calls whose verdict is
    /// `Verdict::T0Mono` / `T0Set` with one callee body and a holder class: every receiver is an object
    /// (never a primitive, never ⊤) and the key's value at every receiver is
    /// one class method body. Value: (holder class id, the body's HIR
    /// function id). Codegen calls the body with the receiver as `this`.
    /// ONCHANGE3: with the body's public entry symbol named from the
    /// holder's own module and class (as `accessors`), and the body's
    /// direct-call ABI read from its own parameters (`DirectAbi`).
    /// NULLCALL1: the first boolean says the receiver may also be `undefined` /
    /// `null` (never another primitive): the call tests it first, and the
    /// nullish edge is the complete member read, which throws. The final boolean
    /// selects the defining module's certified public entry for an imported instance.
    pub method_calls: SiteTable<(u32, String), (u32, u32, String, DirectAbi, bool, bool)>,
    /// ONCHG2: this module's named method calls `o.k(args)` whose callee set
    /// is proven to be these compiled closures / declarations of this module
    /// (wpfacts `SiteFacts::target_bodies` of `T0Mono` / `T0Set`), every
    /// receiver an object. Codegen calls the loaded value's body directly
    /// (`proven_call::emit_proven_call`) where it has loaded the value.
    pub late_call_bodies: SiteTable<(u32, String), Vec<FactsBody>>,
    /// R-PROTO-CALL: this module's named method calls whose every receiver is
    /// an object that finds the key on its prototype chain, always as a
    /// function object of this one function expression of the module (wpfacts
    /// `SiteFacts::proto_body`). Codegen calls the body, without the lookup,
    /// where the body needs no function object (`codegen::env_free`). The
    /// boolean: the receiver may also be `undefined` / `null` (never another
    /// primitive), whose member read throws, as in `method_calls`.
    pub proto_calls: SiteTable<(u32, String), (FactsBody, bool)>,
    /// This module's named method calls whose every receiver resolves the key
    /// to the method its class declares (`SiteFacts::closed_methods`): a
    /// dispatch on the receiver's class alone needs no shadow test.
    pub closed_methods: SiteSet<(u32, String)>,
    /// POLYCALL2: the `closed_methods` calls whose every receiver is a class
    /// instance, with the body each receiver class resolves the key to
    /// (`SiteFacts::class_targets`): class id -> the holder's method symbol,
    /// sorted by class id. A proven class-id switch calls these directly.
    /// Also the calls where some receiver classes lack the method
    /// (`ClassMethodCall::absent`), which are not in `closed_methods`.
    pub class_method_calls: SiteTable<(u32, String), ClassMethodCall>,
    /// FRAMECL: this module's closure literals passed as a call argument,
    /// by HIR id: `frame` (every target drops the argument, the literal has
    /// none of the exclusions) or `heap:<why>`, and the call's targets
    /// (wpfacts `frame_closures`). The closure birth reads it (S1,
    /// `expr::closure::frame_s1`), the check builds claim its death, the
    /// census reports it.
    pub frame_closures: Table<u32, (String, String)>,
    /// This module's capture-free literal methods whose function object the
    /// program never reads, by HIR id (wpfacts `method_identity`): their
    /// evaluations share one (`expr::closure`).
    pub unread_methods: KeySet<u32>,
}
own {
    /// VR-3b, filled by the `value_records` rewrite of this module (not by
    /// the driver): function id → its record parameters and result; the
    /// aggregate temporary of a record-returning typed call → the lanes its
    /// result is written to; template → how its copy is written.
    pub record_fns: BTreeMap<u32, FactsRecordFn>,
    pub record_aggs: BTreeMap<u32, FactsRecordLanes>,
    pub record_births: BTreeMap<u32, FactsRecordBirth>,
}
}

impl ElisionFacts {
    pub fn is_empty(&self) -> bool {
        self.indexed_owners.is_empty()
            && self.ta_elements.is_empty()
            && self.number_inputs.is_empty()
            && self.int32_inputs.is_empty()
            && self.toint32_inputs.is_empty()
            && self.local_reps.is_empty()
            && self.length_number_inputs.is_empty()
            && self.arguments_locals.is_empty()
            && self.const_length_inputs.is_empty()
            && self.immutable_arrays.is_empty()
            && self.boolean_locals.is_empty()
            && self.nullish_boolean_locals.is_empty()
            && self.unheld_array_locals.is_empty()
            && !self.arrays_may_be_held.get()
            && self.typeof_locals.is_empty()
            && self.site_arr_reps.is_empty()
            && self.stable_length_locals.is_empty()
            && self.named_length_locals.is_empty()
            && self.generator_sources.is_empty()
            && self.const_arrays.is_empty()
            && self.call_arg_ranges.is_empty()
            && self.number_calls.is_empty()
            && self.call_kinds.is_empty()
            && self.element_reads.is_empty()
            && self.field_read_calls.is_empty()
            && self.signatures.is_empty()
            && self.typed_calls.is_empty()
            && self.number_element_reads.is_empty()
            && self.const_numbers.is_empty()
            && self.locals.is_empty()
            && self.this_of.is_empty()
            && self.local_bodies.is_empty()
            && self.local_classes.is_empty()
            && self.new_classes.is_empty()
            && self.constructed.is_empty()
            && self.class_statics.is_empty()
            && self.native_member_calls.is_empty()
            && self.function_member_calls.is_empty()
            && self.has_own_calls.is_empty()
            && self.has_own_methods.is_empty()
            && self.pure_reads.is_empty()
            && self.known_reads.is_empty()
            && self.url_getter_reads.is_empty()
            && self.accessors.is_empty()
            && self.method_calls.is_empty()
            && self.late_call_bodies.is_empty()
            && self.proto_calls.is_empty()
            && self.closed_methods.is_empty()
            && self.class_method_calls.is_empty()
            && self.frame_closures.is_empty()
            && self.unread_methods.is_empty()
            && self.record_locals.is_empty()
            && !self.has_record_arrays()
    }

    /// Some binding, read or birth of this module is a record array.
    pub fn has_record_arrays(&self) -> bool {
        !(self.record_array_locals.is_empty()
            && self.record_array_reads.is_empty()
            && self.record_array_birth_locals.is_empty()
            && self.record_array_birth_stores.is_empty()
            && self.record_array_birth_fields.is_empty())
    }

    /// `(class id, slot)` of each field `key` the facts keep in an I32 lane.
    pub(crate) fn rest_lanes(&self, key: &str) -> Vec<(u32, u32)> {
        let lanes = self.find_rest_lanes(key);
        note(|| Query::RestLanes(key.to_string()), || hash_of(&lanes));
        lanes
    }

    fn find_rest_lanes(&self, key: &str) -> Vec<(u32, u32)> {
        let classes = self.classes.unnoted().iter();
        classes
            .flat_map(|(&cid, class)| class.fields.iter().map(move |f| (cid, f)))
            .filter(|(_, f)| f.key == key && f.rest)
            .map(|(cid, f)| (cid, f.slot))
            .collect()
    }

    fn answer(&self, query: &Query, places: &perry_hir::stable_hash::Places) -> Option<u64> {
        match query {
            Query::RestLanes(key) => Some(hash_of(&self.find_rest_lanes(key))),
            Query::Row(table, _)
            | Query::Holds(table, _)
            | Query::AllRows(table)
            | Query::Empty(table)
            | Query::Value(table) => self.answer_field(*table, query, places),
            _ => None,
        }
    }

    pub fn field(&self, class_id: u32, key: &str) -> Option<&FactsField> {
        self.classes
            .get(&class_id)?
            .fields
            .iter()
            .find(|f| f.key == key)
    }

    /// RAYBOX15: `key` is absent from every instance of `class_id` and from
    /// its whole prototype chain (`FactsClass::absent`).
    pub fn key_absent(&self, class_id: u32, key: &str) -> bool {
        self.classes
            .get(&class_id)
            .is_some_and(|c| c.absent.iter().any(|k| k == key))
    }
}

/// Defined by `perry-runtime`'s `contracts` module (feature `contract-checks`).
pub(crate) const CONTRACT_RUNTIME_SYMBOL: &str =
    "perry_contract_build_needs_runtime_feature_contract_checks";

/// Emit `bytes` as this module's `.perry_facts` blob, kept alive through
/// `@llvm.used` (no code references it; the runtime finds it by section).
///
/// The blob also references `CONTRACT_RUNTIME_SYMBOL`, which only a runtime
/// built with `contract-checks` defines: linking a contract build against a
/// runtime without the checks fails at link time naming the feature, instead
/// of producing a binary that checks nothing.
pub(crate) fn emit_contract_section(llmod: &mut LlModule, module_prefix: &str, bytes: &[u8]) {
    if bytes.is_empty() {
        return;
    }
    let section = if llmod.target_triple.contains("apple") {
        "__DATA,__perry_facts"
    } else {
        ".perry_facts"
    };
    let mut lit = String::with_capacity(bytes.len() * 3 + 3);
    lit.push_str("c\"");
    for &b in bytes {
        if (32..127).contains(&b) && b != b'"' && b != b'\\' {
            lit.push(b as char);
        } else {
            lit.push_str(&format!("\\{b:02X}"));
        }
    }
    lit.push('"');
    let name = format!("{module_prefix}__perry_facts");
    llmod.add_raw_global(format!(
        "@{name} = internal constant [{} x i8] {lit}, section \"{section}\", align 8",
        bytes.len()
    ));
    // A real relocation (not just an `@llvm.used` entry): the reference must
    // reach the linker.
    let ref_section = if llmod.target_triple.contains("apple") {
        "__DATA,__perry_fref"
    } else {
        ".perry_facts_ref"
    };
    llmod.add_raw_global(format!("@{CONTRACT_RUNTIME_SYMBOL} = external global i8"));
    llmod.add_raw_global(format!(
        "@{name}_ref = internal constant ptr @{CONTRACT_RUNTIME_SYMBOL}, section \"{ref_section}\", align 8"
    ));
    llmod.add_used_global(&name);
    llmod.add_used_global(&format!("{name}_ref"));
}

/// wpfacts `ElementRead`: every receiver of the read is a program Array of
/// exactly `len` elements whose length, storage and element descriptors no
/// operation of the program ever changes.
/// b1: a method call proven to be `this.field[arg] ?? default` on its
/// receiver, which can neither throw nor run user code (wpfacts
/// P2: a function's typed signature (wpfacts `Signature`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FactsSignature {
    pub params: Vec<FactsRep>,
    /// Each parameter's int interval (T1).
    pub ranges: Vec<Option<(i64, i64)>>,
    pub ret: FactsRep,
    /// The class id of the one class every `this` holds (E2).
    pub this_class: Option<u32>,
    /// −0 tolerance (wpfacts PR D), check mode only (VFZERO1): per
    /// parameter, its I32 slot may receive `-0` (no use observes it), so
    /// the slot witness admits it there; empty in a normal build.
    pub zero_tol: Vec<bool>,
    /// Check mode: the I32 result may be a `-0` no use observes.
    pub ret_zero_tol: bool,
    /// VR-3b: per parameter, the value record it is (wpfacts
    /// `Rep::Record`, its layout in `ElisionFacts::record_layouts`); such a
    /// slot's `params` entry is Boxed. Empty when no parameter is one.
    pub record_params: Vec<Option<FactsRecRep>>,
    /// The value record the function returns (`ret` is then Boxed).
    pub record_ret: Option<FactsRecRep>,
}

impl FactsSignature {
    /// Check mode: parameter slot `i` admits a tolerated `-0` (`zero_tol`).
    pub fn zero_ok(&self, i: usize) -> bool {
        self.zero_tol.get(i).copied().unwrap_or(false)
    }
}

/// `field_read_calls`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FactsFieldReadCall {
    pub field: String,
    /// The argument that is the index.
    pub index_arg: u32,
    /// The Number default of `?? L`, as f64 bits.
    pub default: Option<u64>,
    /// The method body's `IndexGet::element_offset` and `this.f` offset.
    pub element_offset: u32,
    pub field_offset: u32,
    /// `Some(floor)`: this call's index is an integer in `[0, floor)`, and
    /// every Array the method's read may read from has at least `floor`
    /// elements with no hole below it (wpfacts `FieldReadCall::in_floor`,
    /// DESIGN-p4l1 §2.8): the slot is a present own element.
    pub in_floor: Option<u32>,
    /// `Some(floor)`: the method's element read is at rest (wpfacts
    /// `FieldReadCall::rest`, I32 at rest PR B): an I32 word, read through
    /// `expr::rest_elems`, whatever module the call is in.
    pub rest: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FactsElementRead {
    pub len: u32,
    /// The key is an integer in `[0, len)`: the read needs no bound.
    pub key_in_bounds: bool,
}

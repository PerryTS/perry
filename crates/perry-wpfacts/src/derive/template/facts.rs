use super::*;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct KindFact {
    pub prims: u16,
    /// Object templates the field can hold (display names), sorted.
    pub objs: Vec<String>,
    pub funcs: usize,
    pub builtin_objs: usize,
    pub top: bool,
}

impl KindFact {
    /// A single representation the consumer can rely on: one primitive
    /// kind, or objects (optionally nullable), never ⊤.
    pub fn fixed(&self) -> bool {
        if self.top {
            return false;
        }
        let has_obj = !self.objs.is_empty() || self.funcs > 0 || self.builtin_objs > 0;
        let p = self.prims;
        if !has_obj {
            return matches!(
                p,
                prim::NUM | prim::STR | prim::BOOL | prim::BIGINT | prim::SYMBOL
            );
        }
        p & !(prim::NULL | prim::UNDEF) == 0
    }

    pub fn desc(&self) -> String {
        if self.top {
            return "top".into();
        }
        let mut parts = Vec::new();
        if self.prims != 0 {
            parts.push(prim::name(self.prims));
        }
        if !self.objs.is_empty() {
            parts.push(format!("obj{{{}}}", self.objs.join(",")));
        }
        if self.funcs > 0 {
            parts.push(format!("fn*{}", self.funcs));
        }
        if self.builtin_objs > 0 {
            parts.push(format!("builtin*{}", self.builtin_objs));
        }
        if parts.is_empty() {
            "none".into()
        } else {
            parts.join("|")
        }
    }

    /// Kind bits for the contract section: prims plus bit 7 = object.
    pub fn mask(&self) -> u16 {
        if self.top {
            return 0xffff;
        }
        // The section has one Boolean bit, the `true` one's.
        let mut m = self.prims & !prim::FALSE;
        if self.prims & prim::BOOL != 0 {
            m |= prim::TRUE;
        }
        if !self.objs.is_empty() || self.funcs > 0 || self.builtin_objs > 0 {
            m |= 1 << 7;
        }
        m
    }
}

#[derive(Clone, Debug, PartialEq, Hash)]
pub struct FieldFacts {
    pub key: String,
    /// `key` is a class private field's storage key (`Model::private_atom`):
    /// a key apart from the public key of its spelling. A row is named by
    /// both (`FieldFacts::is`).
    pub private: bool,
    pub slot: Option<u32>,
    pub definite: bool,
    /// A declared key (`Template::declared`): `slot` is known, presence is
    /// not, so a read is the load plus the hole compare.
    pub declared: bool,
    /// A constructor-store reservation that is not `definite`
    /// (`Template::reserved`): `slot` is known, presence is not (the slot
    /// holds the hole until the constructor stores the key), so a read is
    /// the load plus the hole compare, and a store adds the key.
    pub reserved: bool,
    /// R-HOLES-TRAIL (object model §3.2): an earlier birth key of the
    /// template may be absent when this key is added (construction does not
    /// always add it first). `slot` stays the key's slot, but a store keeps
    /// the checked route: a plain slot store would leave that hole before a
    /// present key, and the runtime's in-order fill test
    /// (`fill_out_of_order`) reads the present keys as a prefix.
    pub adds_past_hole: bool,
    /// A birth key that may be absent when a later key is added. On an object
    /// without a family layout, which appends each key when it is stored, the
    /// later key then takes `slot`.
    pub cedes_slot: bool,
    pub data_field: bool,
    pub readonly: bool,
    pub writers_ctor: usize,
    pub writers_post: usize,
    pub kind: KindFact,
    /// F6: readonly, holds only typed arrays nobody can expose, detach,
    /// transfer or resize (B1–B4).
    pub ta_stable: bool,
    /// The one element kind (`perry_hir::TYPED_ARRAY_KIND_*`) of every
    /// typed array the field can hold, when all are `TypedArrayNew` owners
    /// of that kind.
    pub ta_kind: Option<u8>,
    /// A definite data field holding only these compiled bodies
    /// (`bindings::bodies_of` over every token of the layout); empty when
    /// it may hold anything else.
    pub fns: Vec<crate::bindings::BodyRef>,
    /// The field's representation (DESIGN-p4l1 §3.1, finding 8): `Arr` of
    /// what the field holds over every token of the template
    /// (`bindings::arr_rep`) when it is definite, a data field, and the
    /// template is neither escaped nor hard (a `delete` or a
    /// `setPrototypeOf` on an instance can make the read `undefined`
    /// without the field node holding it); Boxed otherwise, and with
    /// `PERRY_FACTS_ARRAY_FIELDS=0`. A read of the field is a value of this
    /// representation (PR-C3: codegen's `FieldProof::array`).
    pub rep: crate::bindings::Rep,
    /// −0 tolerance (PR D): one of the field's nodes keeps its int32 interval
    /// although it may hold `-0`, which no use observes (`Node::zs_tol`).
    pub zero_tol: bool,
    /// I32 at rest, PR C (`rest_fields::admit`): the field is an I32 lane of
    /// its class, stored as an I32 word in every instance for its life.
    pub rest: bool,
    /// RAYBOX15: the key is absent from every token of the template and
    /// from its whole prototype chain for the program's life: no birth key,
    /// no store names it (no `any` store may name it either), no accessor,
    /// no `[[Prototype]]` write, and the `absent_key` walk ends at
    /// `%Object.prototype%` without a holder, on a template with a fixed
    /// layout. OrdinaryGet (ECMA-262 10.1.8.1) of the key on an instance
    /// gives `undefined`: the outcome the read arm's `slots.push(None)`
    /// proves for a site, as a fact of the class.
    pub absent: bool,
    /// Every value any store of any unit puts in the field is `true` or
    /// `false` (`booleans`, over every token of the template): never with
    /// an escaped template, a ⊤ kind or an accessor.
    pub booleans: bool,
    /// Every value any store puts in the field is `true`, `false`,
    /// `undefined` or `null` (`booleans::holds_or_nullish`), under the
    /// conditions of `booleans`.
    pub nullish_booleans: bool,
}

#[derive(Clone, Debug, PartialEq, Hash)]
pub struct TemplateFacts {
    pub id: TmplId,
    pub display: String,
    pub kind: &'static str,
    pub module: Option<u32>,
    pub class_id: Option<u32>,
    pub escape: Option<String>,
    pub hard: Option<String>,
    pub chain: Option<String>,
    pub prefix_stable: bool,
    pub fixed_layout: bool,
    /// Nothing on the template's instances or their prototype chain keeps a
    /// private instance from reading its own slots (`own_slot_chain`).
    pub(crate) own_slot_chain: bool,
    pub adds_keys: u32,
    /// R-LATE-SLOTS: the keys after the birth keys in the literal's layout,
    /// in slot order (codegen's literal family takes this list).
    pub late_keys: Vec<String>,
    /// R-DEL-HOLE: the layout keys a named delete removes, in key text
    /// order. The template keeps its layout (codegen keeps the literal's
    /// family: `FactsLate::deleted`); each listed key is present-unknown.
    pub deleted: Vec<String>,
    pub birth_keys: Vec<String>,
    pub fields: Vec<FieldFacts>,
    /// A class's own statics that hold their definition for the program's
    /// life (FVA 3.4, `constant_statics`), sorted.
    pub statics: Vec<String>,
    /// The class prototype's own members that are one data property for
    /// the program's life (ECMA-262 15.7.14, `constant_proto_members`),
    /// sorted.
    pub proto_consts: Vec<String>,
    pub sabotaged: bool,
    /// Class ids of the parent chain (leaf's parent first).
    pub ancestors: Vec<u32>,
    /// Value records (`records`): the template's instances
    /// are their fields by value, or the reason they are heap objects.
    /// `Off` unless `PERRY_FACTS_VALUE_RECORDS=1`.
    pub record: Result<crate::records::RecordLayout, crate::records::Rejected>,
    /// The Arr templates born as record arrays of this template (§1.4, R6):
    /// every holder of their tokens holds them as `Arr{Record}`. The
    /// design's `record_elems` per Arr template, kept on the element
    /// template because an Arr template has no `TemplateFacts`.
    pub record_elems: Vec<TmplId>,
}

/// `Some` (a reason a claim fails) absorbs `None`; of two reasons the
/// smaller is kept, so the join is commutative and only descends among
/// the finitely many reasons.
fn join_reason(a: &mut Option<String>, b: &Option<String>) {
    match (a.as_mut(), b) {
        (_, None) => {}
        (None, Some(y)) => *a = Some(y.clone()),
        (Some(x), Some(y)) => {
            if y < x {
                *x = y.clone();
            }
        }
    }
}

/// The common prefix of two lists.
fn common_prefix<T: PartialEq>(a: &mut Vec<T>, b: &[T]) {
    let n = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    a.truncate(n);
}

impl KindFact {
    /// The join: what a field may hold, in either.
    pub(crate) fn join(&mut self, o: &KindFact) {
        self.prims |= o.prims;
        for x in &o.objs {
            if !self.objs.contains(x) {
                self.objs.push(x.clone());
            }
        }
        self.objs.sort();
        self.funcs = self.funcs.max(o.funcs);
        self.builtin_objs = self.builtin_objs.max(o.builtin_objs);
        self.top |= o.top;
    }
}

impl FieldFacts {
    /// This row describes key `key`, private (`Model::private_atom`) or
    /// not: a public key spelled like a private storage key is another key.
    pub fn is(&self, key: &str, private: bool) -> bool {
        self.key == key && self.private == private
    }

    /// The join of two descriptions of one field (by `key`): a claim holds
    /// only if both make it; a slot or element kind they disagree on is
    /// none; the writers and the kind grow.
    pub(crate) fn join(&mut self, o: &FieldFacts) {
        if self.slot != o.slot {
            self.slot = None;
        }
        self.definite &= o.definite;
        self.declared &= o.declared;
        // A known slot whose presence one of them does not know.
        self.reserved = (self.definite || self.reserved)
            && (o.definite || o.reserved)
            && !(self.definite && o.definite);
        self.definite &= o.definite;
        self.adds_past_hole |= o.adds_past_hole;
        self.cedes_slot |= o.cedes_slot;
        self.data_field &= o.data_field;
        self.readonly &= o.readonly;
        self.writers_ctor = self.writers_ctor.max(o.writers_ctor);
        self.writers_post = self.writers_post.max(o.writers_post);
        self.kind.join(&o.kind);
        self.booleans &= o.booleans;
        self.nullish_booleans &= o.nullish_booleans;
        self.ta_stable &= o.ta_stable;
        // The join, not the meet: the row must hold for either class.
        self.rep = crate::bindings::Rep::join(self.rep, o.rep);
        if self.ta_kind != o.ta_kind {
            self.ta_kind = None;
        }
        // Each says the field holds only its bodies: both, their union.
        if self.fns.is_empty() || o.fns.is_empty() {
            self.fns.clear();
        } else {
            self.fns.extend(o.fns.iter().cloned());
            self.fns.sort();
            self.fns.dedup();
        }
    }
}

impl TemplateFacts {
    /// The join of two descriptions of one template (by `display`; its id,
    /// kind, module and class id are its identity): a claim holds only if
    /// both make it. Escape, HARD and chain problems absorb; stability and
    /// a fixed layout need both; birth keys and ancestors keep their common
    /// prefix; a field only one has is not definite in the join.
    pub(crate) fn join(&mut self, o: &TemplateFacts) {
        join_reason(&mut self.escape, &o.escape);
        join_reason(&mut self.hard, &o.hard);
        join_reason(&mut self.chain, &o.chain);
        self.prefix_stable &= o.prefix_stable;
        self.fixed_layout &= o.fixed_layout;
        self.adds_keys = self.adds_keys.max(o.adds_keys);
        common_prefix(&mut self.birth_keys, &o.birth_keys);
        // One layout per literal class: the late keys both describe, in
        // first-seen order (a key only one has is not definite or reserved
        // in the join below, so no read relies on it).
        for k in &o.late_keys {
            if !self.late_keys.contains(k) {
                self.late_keys.push(k.clone());
            }
        }
        for k in &o.deleted {
            if !self.deleted.contains(k) {
                self.deleted.push(k.clone());
            }
        }
        common_prefix(&mut self.ancestors, &o.ancestors);
        self.statics.retain(|k| o.statics.contains(k));
        self.proto_consts.retain(|k| o.proto_consts.contains(k));
        self.sabotaged |= o.sabotaged;
        for f in self.fields.iter_mut() {
            match o.fields.iter().find(|g| g.is(&f.key, f.private)) {
                Some(g) => f.join(g),
                None => {
                    f.definite = false;
                    f.reserved = false;
                }
            }
        }
        for g in &o.fields {
            if !self.fields.iter().any(|f| f.is(&g.key, g.private)) {
                let mut g = g.clone();
                g.definite = false;
                g.reserved = false;
                self.fields.push(g);
            }
        }
    }
}

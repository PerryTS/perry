//! Representation-selection Phase 3b, **#7034 §3: array-element shape facts**.
//!
//! ## The escape this opens, and why it is not the return escape
//!
//! `collectors/ptr_shape.rs` rule 2 disqualifies a local at any escape.
//! #7034 §4 opened the `return` position; this file opens
//! `array/object element` for the array half — `rows.push(row)` /
//! `for (const r of rows) r.field`. Arrays of records are the data model of
//! real code, and #7139 measured the cost of not having it: of the ~103
//! `Ptr<Shape>` candidates its CommonJS barrier exemption freed in real
//! dependency modules, **100 were immediately re-denied by rule 2**.
//!
//! `return` was easy because a return is a **terminator**: no use of the local
//! can follow it, so every access the pass licenses already ran while the
//! object was still unaliased. An element escape is not a terminator — the
//! object stays reachable through the array for the rest of its life, and a
//! write through `arr[i]` to a non-declared field would invalidate the shape
//! proof after the fact. So the containment region has to be widened from
//! *one local* to *one local array and everything derived from it*, and the
//! array's own uses have to be bounded exactly as an object local's are.
//!
//! ## The rule
//!
//! A region-local binding `A` is an **element-shape-proven array** of class
//! `C` when every one of these holds. Each is an independent conjunct with its
//! own red test in `ptr_shape_elements_tests.rs`.
//!
//! * **E1 — array provenance.** Exactly one `Stmt::Let { mutable: false,
//!   init: Some(Expr::Array([])) }` binds `A`, and `A` is neither boxed nor a
//!   module global. The literal must be **empty**: a non-empty literal can
//!   carry elisions (`[,,]` — holes that read back as `undefined`), and
//!   admitting one buys nothing that the pushes below do not.
//! * **E2 — element provenance.** Every write into `A` is
//!   `Expr::ArrayPush { array_id: A, ..  }` whose value is `new C(...)` — inline,
//!   or a local bound by exactly one `Let { init: New { C } }` and pushed
//!   exactly once. `Expr::New` covers closed object literals too
//!   (`__AnonShape_…`), so records qualify. Perry class constructors cannot
//!   return an override object, so the dynamic class is *exactly* `C`. No
//!   other mutator is admitted at all — not `pop`/`shift`/`splice`/`unshift`/
//!   `copyWithin`, not `IndexSet`, not a `length` write — which is what makes
//!   `A` **dense** and monomorphic for its whole lifetime.
//! * **E3 — array containment.** Every *other* use of `A` is an in-bounds
//!   element read (E5), a direct declared-field read from such an element, a
//!   `.length` read, or `return A`. The return exemption is #7034 §4's,
//!   unchanged and for the same reason. The one conditional escape is the
//!   compiler-generated `ArrayIterationPatched` guard described below.
//!   Anything else — call argument, closure capture, reassignment, `IndexSet`,
//!   an unrecognised array method, being an element of another container —
//!   disqualifies `A`.
//! * **E4 — class admissibility.** `C` passes the same `chain_admissible`
//!   gate rule 1 applies to a `new C(...)` local, and the module-wide rule-5
//!   barrier scan is clear.
//! * **E5 — in-bounds reads.** An element read is licensed only at
//!   `A[i]` where `i` is the induction variable of an enclosing
//!   `for (let i = 0; i < A.length; i++)` — literally that shape: zero init,
//!   `Lt` against `A.length`, `++` update, and `i` written nowhere else in
//!   the region. Because E3 admits no mutator that can *shrink* `A`, and
//!   because `A` is dense by E2, `0 <= i < A.length` at the read means
//!   `A[i]` is an own element, hence an instance of `C`. **This conjunct is
//!   the whole difference between this pass and a wrong one**: without it
//!   `A[i]` can be `undefined`, and a guard-free fixed-offset load masks a
//!   NaN-boxed `undefined` into a wild pointer. A direct `A[i].field` read is
//!   licensed under the same bound only when `field` is a declared instance
//!   data field on `C`'s admissible, accessor-free chain. It does not hand out
//!   the element reference, so it contributes array exactness without creating
//!   a promoted element local.
//!
//! `for (const r of A)` has an E5 index arm
//! (`lower/stmt_loops.rs::lazy_or_index_elem` — a `__idx` local, `__idx <
//! __arr.length`, `Let r = IndexGet(__arr, __idx)`) behind the
//! `ArrayIterationPatched` runtime guard. Its lazy arm passes `A` to
//! `GetIterator`, which is ordinarily an E3 escape: a custom iterator can
//! reshape an element before returning. The index-arm facts remain sound only
//! when that top-level guard is the last use of both the array and every
//! element-group member. Then the mutating lazy arm and the proven index arm
//! are mutually exclusive, and no fact crosses their join. A nested guard is
//! refused because a loop backedge could bring the mutated array to an
//! earlier proven access on the next iteration.
//!
//! A proven array's `for…of` now lowers to the compiler-owned IteratorRecord
//! (`perry-hir/src/iterator_record.rs`): ONE counted loop whose body is shared
//! by the iterator mode and the indexed mode (`r = __iterator_value` in both).
//! The terminal-escape argument above does not transfer to it: a patched
//! iterator would hand the shared body an arbitrary object. The record is
//! admitted only when the iterator mode is statically unreachable for an
//! Array — the program's array-iteration facts are 0 and
//! `%ArrayIteratorPrototype%` never gains `return`
//! ([`ModuleDispatchFacts::array_record_protocol_dead`]) — so the record over
//! an E1 root is exactly the indexed walk: payload = source = `A`, bound =
//! live `A.length`, update = `++`, value = `A[__idx]`. Under that fact the
//! walk reads only the indexed arm of every mode-selected expression, and the
//! value local is licensed as an E5 read at the record's exact binding prefix
//! (`__value = ForValue(mode, __value, A[__idx]); state = n; const r =
//! __value`), provided the private value local has no other read.
//!
//! ## What the facts are used for
//!
//! Two halves, both consumed in `ptr_shape.rs`:
//!
//! 1. **Producer side.** `rows.push(row)` stops disqualifying `row`
//!    ([`ElementShapeFacts::push_is_contained`]).
//! 2. **Reader side.** `const r = A[i]` at a licensed site is rule-1
//!    provenance of `new C(...)` strength
//!    ([`ElementShapeFacts::element_read_class`]), so `r` becomes an ordinary
//!    Phase 3b candidate and every `r.field` in the loop body lowers
//!    guard-free through the machinery that already exists.
//!
//! ## Group integrity — why one failure voids the whole array
//!
//! Every member of an element group (the pushed producers plus the
//! element-read locals) is a reference to an object that the *other* members
//! also reach. If any one of them fails rule 2 — `r.extra = 1` adds a
//! property, a closure captures it, it is passed to an opaque call — the
//! objects in `A` can transition shape, and every other member's guard-free
//! access is then wrong. `ptr_shape.rs` therefore drops the **entire group**
//! when any member fails, rather than dropping the member. See
//! [`ElementShapeFacts::group_members`].
//!
//! ## `numeric_fields` is claimed at GROUP scope (#7770)
//!
//! Phase 3b's numeric-field proof is an *exhaustive reachable store* proof.
//! A single member cannot discharge it — a sibling's `r.score = "s"` (a
//! declared field, so rule 2 permits it) takes the store-side boxed-setter
//! exit and downgrades that slot's raw-f64 layout, and this member's
//! `load double` claiming `JsNumber` would then read NaN-boxed string bits
//! as a number. But the GROUP can: E1–E5 containment bounds every reference
//! to the group's objects to the group's own members and the provenance
//! `new`s at the push sites, so the union of the members' stores plus every
//! push's constructor arguments IS the reachable-store set.
//! `ptr_shape.rs` therefore computes one numeric-field set per array root
//! (`ptr_shape_numeric.rs::prove_group_numeric_fields`) — the constructor
//! parameter environment resolved as the meet over ALL provenance `new`
//! argument lists — and every member carries that same set. Group integrity
//! keeps the claim honest: a claim only survives if every member survives,
//! because dropping any member drops them all. (`proven_this.rs` and
//! `ptr_shape_returns.rs` still stand down entirely: their receivers are
//! caller-aliased, so no bounded store universe exists to union over.)
//!
//! ## GC contract
//!
//! **No new site holds an object pointer at rest.** An element-read local is
//! an ordinary NaN-boxed slot, shadow-bound by `collect_pointer_typed_locals`
//! / `js_shadow_slot_bind` like any other object local, and every access
//! re-derives the raw pointer from that slot inside one region. `TaPtr`'s
//! callee-side no-bind shortcut is NOT copied — it is sound only for
//! non-movable typed-array storage, and `GC_TYPE_OBJECT` is movable (#6990,
//! #7019).
//!
//! That rooting is a **proof obligation, not an assumption**:
//! `collect_pointer_typed_locals` decides a local's slot from its init
//! expression's inferred type, and `IndexGet` on a local typed
//! `Array(Number)` infers `Number` — no slot. A lying annotation would leave a
//! promoted `Ptr<Shape>` element in an unrooted alloca and an evacuating minor
//! would move the object without rewriting it. Both the array's declared
//! element type and the element local's own declared type are therefore
//! checked against `pointer_locals::is_definitely_non_pointer_type` before any
//! fact is issued.
//!
//! Write barriers on the `push` are untouched: a proven shape says nothing
//! about whether the stored value is a pointer, and this pass changes no store
//! lowering at all.
//!
//! Gated by `PERRY_PTR_SHAPE_LOCALS` along with the rest of Phase 3b — no new
//! env knob, so there is no new unexercised off-state (CLAUDE.md's GC knob
//! kill-policy).

use std::collections::{HashMap, HashSet};

use perry_hir::types::Type;
use perry_hir::{Class, Expr, Stmt};

use super::ModuleDispatchFacts;
use super::pointer_locals::is_definitely_non_pointer_type;
use super::ptr_shape::{chain_admissible, ptr_shape_locals_enabled};

/// Element-shape facts for one lowered region.
#[derive(Debug, Default, Clone)]
pub(crate) struct ElementShapeFacts {
    /// Array ROOT id -> proven element class.
    arrays: HashMap<u32, String>,
    /// Array alias id (including the root itself) -> root id.
    array_roots: HashMap<u32, u32>,
    /// Producer local -> (array root it is pushed into, element class).
    pushed: HashMap<u32, (u32, String)>,
    /// Element-read local -> (array root it was read from, element class).
    element_reads: HashMap<u32, (u32, String)>,
    /// Inline array-callback element parameter -> (array root, element class,
    /// callback FuncId). The closure expression is used directly at the
    /// admitted iterator site, so this records its sole argument route.
    callback_params: HashMap<u32, (u32, String, u32)>,
}

impl ElementShapeFacts {
    pub(crate) fn is_empty(&self) -> bool {
        self.arrays.is_empty()
    }

    /// Is `value_local`'s push into `array_local` covered by a proven array,
    /// so rule 2 may treat that element position as contained?
    pub(crate) fn push_is_contained(&self, value_local: u32, array_local: u32) -> bool {
        let Some(root) = self.array_roots.get(&array_local) else {
            return false;
        };
        matches!(self.pushed.get(&value_local), Some((r, _)) if r == root)
    }

    /// The proven element class of a licensed `const r = A[i]` binding.
    pub(crate) fn element_read_class(&self, local: u32) -> Option<&str> {
        self.element_reads.get(&local).map(|(_, c)| c.as_str())
    }

    /// Every local that references an object stored in `root`'s array.
    ///
    /// Group integrity: `ptr_shape.rs` promotes all of these or none of them.
    pub(crate) fn group_members(&self) -> HashMap<u32, Vec<u32>> {
        // Keep roots whose elements are used only through direct `A[i].field`
        // reads. They have no element locals, but the group-wide reachable-
        // store proof still needs to inspect their inline `new` push sites.
        let mut out: HashMap<u32, Vec<u32>> = self
            .arrays
            .keys()
            .copied()
            .map(|root| (root, Vec::new()))
            .collect();
        for (id, root) in self
            .pushed
            .iter()
            .chain(self.element_reads.iter())
            .map(|(id, (root, _))| (id, root))
            .chain(
                self.callback_params
                    .iter()
                    .map(|(id, (root, _, _))| (id, root)),
            )
        {
            out.entry(*root).or_default().push(*id);
        }
        out
    }

    /// Locals whose object is reachable from an array (either group half).
    pub(crate) fn is_group_member(&self, local: u32) -> bool {
        self.member_group_root(local).is_some()
    }

    /// The array root whose group `local` belongs to, if any. A member's
    /// object is reachable through the array, so its numeric-field claim is
    /// the GROUP's claim (module doc, #7770), never its own.
    pub(crate) fn member_group_root(&self, local: u32) -> Option<u32> {
        self.pushed
            .get(&local)
            .or_else(|| self.element_reads.get(&local))
            .map(|(root, _)| *root)
            .or_else(|| self.callback_params.get(&local).map(|(root, _, _)| *root))
    }

    /// The proven element class of array root `root`.
    pub(crate) fn root_class(&self, root: u32) -> Option<&str> {
        self.arrays.get(&root).map(String::as_str)
    }

    /// The proven root for an ARRAY local or alias id — `Some` only when the
    /// array it references actually carries element-shape facts.
    pub(crate) fn proven_array_root(&self, id: u32) -> Option<u32> {
        let root = self.array_roots.get(&id)?;
        self.arrays.contains_key(root).then_some(*root)
    }

    /// Exact element classes for every proven array binding, aliases included.
    ///
    /// This exports the E1--E5 verdict into the native-region fact graph so
    /// later lowering does not have to reconstruct the same whole-region
    /// proof. The class is exact, not merely declared: E2 admits only
    /// same-class `new C(...)` pushes, while E3 rejects every other write,
    /// escape, and mutator.
    pub(crate) fn proven_array_classes(&self) -> HashMap<u32, String> {
        self.array_roots
            .iter()
            .filter_map(|(id, root)| {
                self.arrays
                    .get(root)
                    .map(|class_name| (*id, class_name.clone()))
            })
            .collect()
    }

    /// Expand root-keyed numeric-field verdicts to every proven array alias.
    pub(crate) fn proven_array_numeric_fields(
        &self,
        root_fields: &HashMap<u32, HashSet<String>>,
    ) -> HashMap<u32, HashSet<String>> {
        self.array_roots
            .iter()
            .filter_map(|(id, root)| root_fields.get(root).map(|fields| (*id, fields.clone())))
            .collect()
    }

    /// Callback element parameters licensed by this region, paired with the
    /// closure body that owns them. Callers still intersect these sites with
    /// the full Ptr<Shape> containment/use proof.
    pub(crate) fn callback_param_sites(&self) -> impl Iterator<Item = (u32, u32)> + '_ {
        self.callback_params
            .iter()
            .map(|(param, (_, _, func_id))| (*func_id, *param))
    }

    /// Callback element-parameter seeds for the enclosing region's complete
    /// Ptr<Shape> proof. These are not independently sufficient facts: the
    /// caller must still validate the parameter's complete use graph.
    pub(crate) fn callback_param_seeds(&self) -> impl Iterator<Item = (u32, &str)> + '_ {
        self.callback_params
            .iter()
            .map(|(param, (_, class_name, _))| (*param, class_name.as_str()))
    }
}

/// Entry point: prove the element-shape-proven local arrays of one region.
///
/// Purely syntactic — it never re-enters
/// [`super::ptr_shape::collect_shape_proven_ptr_locals`], so there is no
/// recursion between the two passes and no fixpoint to converge. Rule 2
/// containment of the resulting group members is enforced by that pass
/// afterwards, via the group-integrity filter.
pub(crate) fn collect_element_shape_facts(
    stmts: &[Stmt],
    boxed_vars: &HashSet<u32>,
    module_globals: &HashMap<u32, String>,
    classes: &HashMap<String, &Class>,
    module_dispatch: &ModuleDispatchFacts,
) -> ElementShapeFacts {
    let out = ElementShapeFacts::default();
    if !ptr_shape_locals_enabled() || module_dispatch.has_shape_barrier_sites() {
        return out;
    }

    // E1: array provenance.
    let mut let_counts: HashMap<u32, u32> = HashMap::new();
    let mut array_seeds: HashMap<u32, Type> = HashMap::new();
    let mut new_lets: HashMap<u32, Option<String>> = HashMap::new();
    let mut elem_let_ty: HashMap<u32, Type> = HashMap::new();
    walk_stmts(stmts, &mut |s| {
        let Stmt::Let {
            id,
            ty,
            mutable,
            init,
            ..
        } = s
        else {
            return;
        };
        *let_counts.entry(*id).or_insert(0) += 1;
        elem_let_ty.insert(*id, ty.clone());
        match init.as_ref() {
            Some(Expr::Array(items, _)) if !*mutable && items.is_empty() => {
                if !boxed_vars.contains(id) && !module_globals.contains_key(id) {
                    array_seeds.insert(*id, ty.clone());
                }
            }
            Some(Expr::New { class_name, .. }) => {
                // Producer-local provenance for E2's `LocalGet` form. A second
                // `Let` for the same id poisons it via `let_counts`.
                if !boxed_vars.contains(id) && !module_globals.contains_key(id) {
                    new_lets.insert(*id, Some(class_name.clone()));
                }
            }
            _ => {}
        }
    });
    array_seeds.retain(|id, _| let_counts.get(id).copied().unwrap_or(0) == 1);
    new_lets.retain(|id, _| let_counts.get(id).copied().unwrap_or(0) == 1);
    if array_seeds.is_empty() {
        return out;
    }

    // Array aliases: `const b = a` tracks the same array object. Same shape
    // (and same reason) as `ptr_shape.rs`'s alias pre-pass — the `for…of`
    // desugar binds `const __arr_N = <the iterable>` before the loop.
    let mut array_roots: HashMap<u32, u32> = array_seeds.keys().map(|id| (*id, *id)).collect();
    let mut alias_edges: Vec<(u32, u32)> = Vec::new();
    super::ptr_shape::collect_alias_edges(stmts, &mut alias_edges);
    let record_dead = module_dispatch.array_record_protocol_dead();
    if record_dead {
        collect_record_payload_edges(stmts, &mut alias_edges);
    }
    loop {
        let mut changed = false;
        for (alias, src) in &alias_edges {
            if array_roots.contains_key(alias)
                || boxed_vars.contains(alias)
                || module_globals.contains_key(alias)
                || let_counts.get(alias).copied().unwrap_or(0) != 1
            {
                continue;
            }
            if let Some(&root) = array_roots.get(src) {
                array_roots.insert(*alias, root);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }

    // E3/E5: the array use walk.
    let mut walk = ArrayWalk {
        roots: &array_roots,
        alias_edges: &alias_edges,
        disqualified: HashSet::new(),
        pushes: HashMap::new(),
        reads: Vec::new(),
        direct_reads: Vec::new(),
        callbacks: Vec::new(),
        idx_writes: HashMap::new(),
        bounded: Vec::new(),
        in_closure: false,
        record_dead,
        record_modes: HashSet::new(),
        record_locals: HashSet::new(),
        index_resets: HashMap::new(),
        escaped_locals: HashSet::new(),
        overwritten_locals: HashSet::new(),
    };
    walk.walk_region_stmts(stmts);
    let ArrayWalk {
        mut disqualified,
        pushes,
        reads,
        direct_reads,
        callbacks,
        idx_writes,
        index_resets,
        escaped_locals,
        overwritten_locals,
        ..
    } = walk;

    // E2: one element class per array, from the push sites.
    let mut arrays: HashMap<u32, String> = HashMap::new();
    let mut pushed: HashMap<u32, (u32, String)> = HashMap::new();
    // A producer local pushed more than once is not exempted: two element
    // groups would both claim it and the single-group soundness argument
    // ("every reference to this object is a member of this group") no longer
    // holds. Cheap to count, and it keeps the argument one sentence long.
    let mut push_value_counts: HashMap<u32, u32> = HashMap::new();
    for sites in pushes.values() {
        for site in sites {
            if let PushValue::Local(v) = site {
                *push_value_counts.entry(*v).or_insert(0) += 1;
            }
        }
    }
    for (root, sites) in &pushes {
        if disqualified.contains(root) || sites.is_empty() {
            continue;
        }
        let mut class_name: Option<&str> = None;
        let mut ok = true;
        let mut members: Vec<u32> = Vec::new();
        for site in sites {
            let name = match site {
                PushValue::Fresh(c) => c.as_str(),
                PushValue::Local(v) => {
                    if push_value_counts.get(v).copied().unwrap_or(0) != 1 {
                        ok = false;
                        break;
                    }
                    match new_lets.get(v) {
                        Some(Some(c)) => {
                            members.push(*v);
                            c.as_str()
                        }
                        _ => {
                            ok = false;
                            break;
                        }
                    }
                }
                PushValue::Other => {
                    ok = false;
                    break;
                }
            };
            match class_name {
                None => class_name = Some(name),
                Some(prev) if prev == name => {}
                Some(_) => {
                    ok = false;
                    break;
                }
            }
        }
        let Some(class_name) = class_name.filter(|_| ok) else {
            disqualified.insert(*root);
            continue;
        };
        // E4 + the GC rooting obligation on the array's declared element type.
        if !classes.contains_key(class_name)
            || !chain_admissible(classes, class_name)
            || !array_type_keeps_element_slot(array_seeds.get(root))
        {
            disqualified.insert(*root);
            continue;
        }
        arrays.insert(*root, class_name.to_string());
        for m in members {
            pushed.insert(m, (*root, class_name.to_string()));
        }
    }
    if arrays.is_empty() {
        return ElementShapeFacts::default();
    }

    // E5's direct `A[i].field` form does not create an element local, but it
    // still has to discharge the identical in-bounds obligation and must name
    // a plain field on the exact class. `chain_admissible` above has already
    // rejected accessors and computed members, so a declared chain field is a
    // side-effect-free value read and cannot leak the element reference.
    for read in &direct_reads {
        let valid_index = idx_writes.get(&read.index).copied().unwrap_or(0) == 2
            && !boxed_vars.contains(&read.index)
            && !module_globals.contains_key(&read.index);
        let valid_field = arrays.get(&read.root).is_some_and(|class_name| {
            let chain = super::ptr_shape::chain_classes(classes, class_name);
            super::ptr_shape::chain_field_names(&chain).contains(&read.property)
        });
        if !valid_index || !valid_field {
            disqualified.insert(read.root);
        }
    }
    arrays.retain(|root, _| !disqualified.contains(root));
    if arrays.is_empty() {
        return ElementShapeFacts::default();
    }
    pushed.retain(|_, (root, _)| arrays.contains_key(root));

    // E5: element-read seeds at licensed sites.
    let mut element_reads: HashMap<u32, (u32, String)> = HashMap::new();
    for read in &reads {
        let Some(class_name) = arrays.get(&read.root) else {
            continue;
        };
        // The induction variable must be written exactly twice in the whole
        // region — its `Let` and its `++` — and by the loop that bounds it.
        // A record index also has the record's pre-loop `= 0` reset: every
        // write but the one `++` is a reset to zero.
        let writes = idx_writes.get(&read.index).copied().unwrap_or(0);
        let index_ok = match read.carrier {
            None => writes == 2,
            Some(carrier) => {
                let resets = index_resets.get(&read.index).copied().unwrap_or(0);
                resets >= 1
                    && writes == resets + 1
                    && !escaped_locals.contains(&carrier)
                    && !overwritten_locals.contains(&carrier)
                    && !boxed_vars.contains(&carrier)
                    && !module_globals.contains_key(&carrier)
            }
        };
        if !index_ok || boxed_vars.contains(&read.index) || module_globals.contains_key(&read.index)
        {
            continue;
        }
        if boxed_vars.contains(&read.local) || module_globals.contains_key(&read.local) {
            continue;
        }
        if let_counts.get(&read.local).copied().unwrap_or(0) != 1 {
            continue;
        }
        // GC: the binding must keep a shadow slot (module doc).
        if elem_let_ty
            .get(&read.local)
            .is_some_and(is_definitely_non_pointer_type)
        {
            continue;
        }
        element_reads.insert(read.local, (read.root, class_name.clone()));
    }

    // The callback parameter has the same provenance as an admitted indexed
    // read, but its binding is a closure parameter rather than a `Let` in this
    // region. Preserve the identical precise-root requirement: a declared
    // scalar parameter would not receive a shadow slot while a moving minor
    // can relocate the object during the callback.
    let mut callback_params: HashMap<u32, (u32, String, u32)> = HashMap::new();
    for callback in callbacks {
        let Some(class_name) = arrays.get(&callback.root) else {
            continue;
        };
        if boxed_vars.contains(&callback.param)
            || module_globals.contains_key(&callback.param)
            || is_definitely_non_pointer_type(&callback.param_ty)
        {
            continue;
        }
        callback_params.insert(
            callback.param,
            (callback.root, class_name.clone(), callback.func_id),
        );
    }

    ElementShapeFacts {
        arrays,
        array_roots,
        pushed,
        element_reads,
        callback_params,
    }
}

/// Would an `A[i]` binding keep its shadow-stack root slot?
///
/// `collect_pointer_typed_locals` infers an `IndexGet`'s value type from the
/// object's type: `Array(elem)` yields `elem`, and a `Number`/`Boolean`/…
/// element type means "definitely not a pointer", which drops the slot. A
/// declared `number[]` that this pass proved holds `C` instances (Perry does
/// not validate annotations) would then leave a promoted element unrooted —
/// #7019 ships an evacuating minor by default, so that is a live wrong answer,
/// not a theoretical one. Refuse the fact instead of trusting the annotation.
fn array_type_keeps_element_slot(ty: Option<&Type>) -> bool {
    match ty {
        Some(Type::Array(elem)) => !is_definitely_non_pointer_type(elem),
        // Any other declared type either yields no `IndexGet` inference (so
        // the binding's own declared type decides, checked separately at the
        // read site) or is not an array type at all.
        _ => true,
    }
}

// ── The array use walk ─────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq)]
enum PushValue {
    /// `A.push(new C(…))` — inline allocation.
    Fresh(String),
    /// `A.push(v)` — a local.
    Local(u32),
    /// Anything else; disqualifies the array.
    Other,
}

struct ReadSite {
    /// The array root read from.
    root: u32,
    /// The induction variable local.
    index: u32,
    /// The local the element was bound to.
    local: u32,
    /// The IteratorRecord's private value local the element passed through
    /// (`None` for a direct `const r = A[i]`).
    carrier: Option<u32>,
}

struct DirectReadSite {
    /// The array root read from.
    root: u32,
    /// The proven-bounded induction variable.
    index: u32,
    /// The data field read directly from the element.
    property: String,
}

struct CallbackReadSite {
    root: u32,
    func_id: u32,
    param: u32,
    param_ty: Type,
}

struct ArrayWalk<'a> {
    roots: &'a HashMap<u32, u32>,
    alias_edges: &'a [(u32, u32)],
    disqualified: HashSet<u32>,
    pushes: HashMap<u32, Vec<PushValue>>,
    reads: Vec<ReadSite>,
    direct_reads: Vec<DirectReadSite>,
    callbacks: Vec<CallbackReadSite>,
    /// local id -> number of writes (`Let` / `LocalSet` / `Update`) anywhere
    /// in the region, closures included.
    idx_writes: HashMap<u32, u32>,
    /// Induction variables currently proven `0 <= i < root.length`, innermost
    /// last.
    bounded: Vec<(u32, u32)>,
    in_closure: bool,
    /// [`ModuleDispatchFacts::array_record_protocol_dead`].
    record_dead: bool,
    /// IteratorRecord mode locals whose source is a tracked array: always
    /// false under `record_dead`.
    record_modes: HashSet<u32>,
    /// IteratorRecord private source/payload locals of a tracked array; their
    /// `= undefined` releases are not escapes.
    record_locals: HashSet<u32>,
    /// `Let i = arrayRecordIndex(0)` resets per index local.
    index_resets: HashMap<u32, u32>,
    /// Locals read (or captured, or pushed) anywhere the walk did not admit.
    escaped_locals: HashSet<u32>,
    /// Locals assigned a value other than `undefined` by a plain `LocalSet`.
    overwritten_locals: HashSet<u32>,
}

fn runtime_call<'e>(e: &'e Expr, name: &str) -> Option<&'e [Expr]> {
    match e {
        Expr::NativeMethodCall {
            module,
            object: None,
            method,
            args,
            ..
        } if module == "__perry_runtime" && method == name => Some(args.as_slice()),
        _ => None,
    }
}

fn is_record_index_zero(e: &Expr) -> bool {
    matches!(
        runtime_call(e, "arrayRecordIndex"),
        Some([Expr::Integer(0)])
    )
}

/// `arrayRecordPayload(s, p := mode ? GetIterator(s) : s, s := undefined)`
/// bound to `p`: returns `(s, mode)`.
fn record_payload_source(id: u32, init: &Expr) -> Option<(u32, &Expr)> {
    let [
        Expr::LocalGet(source),
        Expr::LocalSet(payload, value),
        Expr::LocalSet(released, undef),
    ] = runtime_call(init, "arrayRecordPayload")?
    else {
        return None;
    };
    if *payload != id || released != source || !matches!(undef.as_ref(), Expr::Undefined) {
        return None;
    }
    let Expr::Conditional {
        condition,
        then_expr,
        else_expr,
        ..
    } = value.as_ref()
    else {
        return None;
    };
    let Expr::GetIterator(iterated) = then_expr.as_ref() else {
        return None;
    };
    if !matches!(iterated.as_ref(), Expr::LocalGet(i) if i == source)
        || !matches!(else_expr.as_ref(), Expr::LocalGet(e) if e == source)
    {
        return None;
    }
    Some((*source, condition.as_ref()))
}

/// The record payload edges `p -> s`, added to the alias pre-pass only when
/// the iterator mode is unreachable (then `p` holds exactly `s`).
fn collect_record_payload_edges(stmts: &[Stmt], out: &mut Vec<(u32, u32)>) {
    walk_stmts(stmts, &mut |s| {
        if let Stmt::Let {
            id,
            mutable: false,
            init: Some(init),
            ..
        } = s
        {
            if let Some((source, _)) = record_payload_source(*id, init) {
                out.push((*id, source));
            }
        }
    });
}

impl<'a> ArrayWalk<'a> {
    fn root_of(&self, id: u32) -> Option<u32> {
        self.roots.get(&id).copied()
    }

    fn disq(&mut self, id: u32) {
        if let Some(root) = self.root_of(id) {
            self.disqualified.insert(root);
        }
    }

    fn note_write(&mut self, id: u32) {
        *self.idx_writes.entry(id).or_insert(0) += 1;
    }

    /// `mode == true` for a record mode local over a tracked array, which is
    /// false whenever the walk admits records at all.
    fn record_mode(&self, e: &Expr) -> bool {
        self.record_dead
            && matches!(e, Expr::Compare {
                op: perry_hir::CompareOp::Eq,
                left,
                right, ..
            } if matches!(right.as_ref(), Expr::Bool(true))
                && matches!(left.as_ref(), Expr::LocalGet(m) if self.record_modes.contains(m)))
    }

    /// The record loop's exact binding prefix for an indexed-mode element:
    /// `v = ForValue(mode, v, A[arrayRecordIndex(i)]); state = n; const r = v`.
    /// On a match the read is licensed (with `v` as its carrier) and the rest
    /// of the body is returned for the ordinary walk.
    fn record_binding_prefix<'b>(
        &mut self,
        body: &'b [Stmt],
        bound: (u32, u32),
    ) -> Option<&'b [Stmt]> {
        let (index, root) = bound;
        let [
            Stmt::Expr(Expr::LocalSet(value, read)),
            Stmt::Expr(Expr::LocalSet(state, state_value)),
            Stmt::Let {
                id: local,
                init: Some(Expr::LocalGet(bound_value)),
                ..
            },
            rest @ ..,
        ] = body
        else {
            return None;
        };
        let [
            mode,
            Expr::LocalGet(previous),
            Expr::IndexGet {
                object, index: key, ..
            }
            | Expr::RegionOut {
                object, index: key, ..
            },
        ] = runtime_call(read, "arrayRecordForValue")?
        else {
            return None;
        };
        let Expr::LocalGet(array) = object.as_ref() else {
            return None;
        };
        if self.in_closure
            || !self.record_mode(mode)
            || previous != value
            || bound_value != value
            || self.root_of(*array) != Some(root)
            || !matches!(runtime_call(key, "arrayRecordIndex"), Some([Expr::LocalGet(i)]) if *i == index)
            || !matches!(state_value.as_ref(), Expr::Number(_))
            || self.root_of(*state).is_some()
            || state == value
        {
            return None;
        }
        self.note_write(*value);
        self.note_write(*state);
        self.note_write(*local);
        self.reads.push(ReadSite {
            root,
            index,
            local: *local,
            carrier: Some(*value),
        });
        Some(rest)
    }

    fn walk_stmts(&mut self, stmts: &[Stmt]) {
        for s in stmts {
            self.walk_stmt(s);
        }
    }

    /// Walk the region's outer statement list, where a one-shot temporal
    /// boundary can be proved. Nested statement lists deliberately use
    /// `walk_stmts`: admitting a guarded escape inside a loop would let its
    /// lazy arm reshape the array before a backedge reaches an earlier fact.
    fn walk_region_stmts(&mut self, stmts: &[Stmt]) {
        for (index, stmt) in stmts.iter().enumerate() {
            if self.walk_terminal_array_iteration_guard(stmt, &stmts[index + 1..]) {
                continue;
            }
            self.walk_stmt(stmt);
        }
    }

    /// Admit the compiler-generated guarded `for…of` shape without treating
    /// its one `GetIterator(A)` as an unconditional E3 escape.
    ///
    /// A patched iterator is arbitrary code and may transition any element's
    /// shape. Consequently the exception is temporal, not semantic: the lazy
    /// and index arms must be the final use of the array and of every producer
    /// or licensed reader in its element group. Otherwise the whole root is
    /// disqualified exactly as a normal bare escape would be.
    fn walk_terminal_array_iteration_guard(&mut self, stmt: &Stmt, following: &[Stmt]) -> bool {
        let Stmt::If {
            condition: Expr::ArrayIterationPatched,
            then_branch,
            else_branch: Some(index_branch),
        } = stmt
        else {
            return false;
        };
        let Some(Stmt::Let {
            id: iterator_id,
            init: Some(Expr::GetIterator(source)),
            ..
        }) = then_branch.first()
        else {
            return false;
        };
        let Expr::LocalGet(source_id) = source.as_ref() else {
            return false;
        };
        let Some(root) = self.root_of(*source_id) else {
            return false;
        };

        // Preserve the Let write, but exempt exactly its GetIterator source.
        // Every later lazy-arm statement is walked normally, so a second use
        // of the array still disqualifies it through the ordinary E3 rules.
        self.note_write(*iterator_id);
        self.walk_stmts(&then_branch[1..]);
        self.walk_stmts(index_branch);

        let array_aliases: HashSet<u32> = self
            .roots
            .iter()
            .filter_map(|(id, candidate_root)| (*candidate_root == root).then_some(*id))
            .collect();
        let mut group_members: HashSet<u32> = self
            .pushes
            .get(&root)
            .into_iter()
            .flatten()
            .filter_map(|push| match push {
                PushValue::Local(id) => Some(*id),
                PushValue::Fresh(_) | PushValue::Other => None,
            })
            .chain(
                self.reads
                    .iter()
                    .filter_map(|read| (read.root == root).then_some(read.local)),
            )
            .collect();
        // `ptr_shape` promotes immutable aliases with their root. A use of an
        // alias after the iterator escape is therefore a use of the same
        // potentially-reshaped object and must participate in this boundary.
        loop {
            let mut changed = false;
            for (alias, source) in self.alias_edges {
                if group_members.contains(source) {
                    changed |= group_members.insert(*alias);
                }
            }
            if !changed {
                break;
            }
        }

        let lazy_refs = local_refs(then_branch);
        let following_refs = local_refs(following);
        let lazy_array_uses = lazy_refs
            .iter()
            .filter(|id| array_aliases.contains(id))
            .count();
        let unsafe_after_escape = lazy_array_uses != 1
            || lazy_refs.iter().any(|id| group_members.contains(id))
            || following_refs
                .iter()
                .any(|id| array_aliases.contains(id) || group_members.contains(id));
        if unsafe_after_escape {
            self.disqualified.insert(root);
        }
        true
    }

    /// The guard of a for-of source walk (`perry_hir::lower::for_of_guard::
    /// source_for_of`): `arrayRecordNeedsIterator(A) == false` over a proven
    /// array. The call reads the array's iteration facts and flags and runs no
    /// program code, so it is no escape. Its arms are walked as they are: the
    /// counted loop under E5, the IteratorRecord arm under the dead record.
    fn source_walk_guard(&self, condition: &Expr) -> bool {
        let Expr::Compare {
            op: perry_hir::CompareOp::Eq,
            left,
            right,
            ..
        } = condition
        else {
            return false;
        };
        let Some(args) = runtime_call(left, "arrayRecordNeedsIterator") else {
            return false;
        };
        self.record_dead
            && matches!(right.as_ref(), Expr::Bool(false))
            && matches!(args, [Expr::LocalGet(s)] | [Expr::LocalGet(s), Expr::Bool(_)] if self.root_of(*s).is_some())
    }

    fn walk_stmt(&mut self, s: &Stmt) {
        match s {
            Stmt::Let { id, init, .. } => {
                self.note_write(*id);
                if let Some(e) = init {
                    // An array alias binding is the tracked edge itself.
                    if let Expr::LocalGet(src) = e {
                        if self.root_of(*src).is_some() && self.root_of(*id).is_some() {
                            return;
                        }
                    }
                    if self.record_dead {
                        if is_record_index_zero(e) {
                            *self.index_resets.entry(*id).or_insert(0) += 1;
                            return;
                        }
                        // The record entry re-binds its private source to the
                        // same array (the runtime only strips the pointer's
                        // tag); the result is the record's mode.
                        if let Some(args) = runtime_call(e, "arrayRecordNeedsIterator") {
                            if let Some(Expr::LocalSet(source, rebound)) = args.first() {
                                if self.root_of(*source).is_some()
                                    && matches!(rebound.as_ref(), Expr::LocalGet(s) if s == source)
                                {
                                    self.record_modes.insert(*id);
                                    self.record_locals.insert(*source);
                                    for arg in &args[1..] {
                                        self.walk_expr(arg);
                                    }
                                    return;
                                }
                            }
                        }
                        // The payload alias edge itself, admitted only when its
                        // mode is a dead record mode over the same array.
                        if let Some((source, mode)) = record_payload_source(*id, e) {
                            if self.root_of(*id).is_some() {
                                if self.record_mode(mode)
                                    && self.root_of(source) == self.root_of(*id)
                                    && self.record_locals.contains(&source)
                                {
                                    self.record_locals.insert(*id);
                                    return;
                                }
                                self.disq(*id);
                            }
                        }
                    }
                    // E5: `const r = A[i]` at a licensed site. This is the
                    // ONLY position an element read is admitted in — see the
                    // `Expr::IndexGet` arm for why every other one is an
                    // escape of the ELEMENT (as opposed to the array).
                    if let Expr::IndexGet { object, index, .. }
                    | Expr::RegionOut { object, index, .. } = e
                    {
                        if let (Expr::LocalGet(a), Expr::LocalGet(i)) =
                            (object.as_ref(), index.as_ref())
                        {
                            if let Some(root) = self.root_of(*a) {
                                if !self.in_closure
                                    && self.bounded.iter().any(|(bi, br)| bi == i && *br == root)
                                {
                                    self.reads.push(ReadSite {
                                        root,
                                        index: *i,
                                        local: *id,
                                        carrier: None,
                                    });
                                    return;
                                }
                            }
                        }
                    }
                    self.walk_expr(e);
                }
            }
            Stmt::Return(Some(e), _) => {
                // #7034 §4's terminator exemption, applied to the array.
                if !self.in_closure {
                    if let Expr::LocalGet(id) = e {
                        if self.root_of(*id).is_some() {
                            return;
                        }
                    }
                }
                self.walk_expr(e);
            }
            Stmt::Return(None, _) => {}
            Stmt::Expr(e) => self.walk_expr(e),
            Stmt::Throw(e) => self.walk_expr(e),
            Stmt::If {
                condition,
                then_branch,
                else_branch,
            } => {
                if !self.source_walk_guard(condition) {
                    self.walk_expr(condition);
                }
                self.walk_stmts(then_branch);
                if let Some(eb) = else_branch {
                    self.walk_stmts(eb);
                }
            }
            Stmt::While { condition, body } | Stmt::DoWhile { body, condition } => {
                self.walk_expr(condition);
                self.walk_stmts(body);
            }
            Stmt::For {
                init,
                condition,
                update,
                body,
            } => {
                let bound = self.bounded_induction(init.as_deref(), condition, update);
                if let Some(init) = init {
                    self.walk_stmt(init.as_ref());
                }
                if let Some(c) = condition {
                    self.walk_expr(c);
                }
                if let Some(u) = update {
                    self.walk_expr(u);
                }
                let pushed_bound = bound.is_some();
                if let Some(b) = bound {
                    self.bounded.push(b);
                }
                match bound.and_then(|b| self.record_binding_prefix(body, b)) {
                    Some(rest) => self.walk_stmts(rest),
                    None => self.walk_stmts(body),
                }
                if pushed_bound {
                    self.bounded.pop();
                }
            }
            Stmt::Try {
                body,
                catch,
                finally,
                ..
            } => {
                self.walk_stmts(body);
                if let Some(c) = catch {
                    self.walk_stmts(&c.body);
                }
                if let Some(f) = finally {
                    self.walk_stmts(f);
                }
            }
            Stmt::Switch {
                discriminant,
                cases,
                ..
            } => {
                self.walk_expr(discriminant);
                for case in cases {
                    if let Some(t) = &case.test {
                        self.walk_expr(t);
                    }
                    self.walk_stmts(&case.body);
                }
            }
            Stmt::Labeled { body, .. } => self.walk_stmt(body.as_ref()),
            Stmt::Break
            | Stmt::Continue
            | Stmt::LabeledBreak(_)
            | Stmt::LabeledContinue(_)
            | Stmt::PreallocateBoxes(_)
            | Stmt::PreallocateTdzBoxes(_)
            | Stmt::ReleaseBoxes(_) => {}
        }
    }

    /// E5: recognise `for (let i = 0; i < A.length; i++)` and return
    /// `(i, root)`.
    fn bounded_induction(
        &self,
        init: Option<&Stmt>,
        condition: &Option<Expr>,
        update: &Option<Expr>,
    ) -> Option<(u32, u32)> {
        if self.in_closure {
            return None;
        }
        let Some(Stmt::Let {
            id: idx,
            mutable: true,
            init: Some(zero),
            ..
        }) = init
        else {
            return None;
        };
        match zero {
            Expr::Number(n) if *n == 0.0 => {}
            Expr::Integer(0) => {}
            e if self.record_dead && is_record_index_zero(e) => {}
            _ => return None,
        }
        let Some(Expr::Compare {
            op: perry_hir::CompareOp::Lt,
            left,
            right,
            ..
        }) = condition
        else {
            return None;
        };
        if !matches!(left.as_ref(), Expr::LocalGet(l) if l == idx) {
            return None;
        }
        // The record's bound is the live length in the indexed mode, the
        // only mode a dead record has.
        let array = match right.as_ref() {
            Expr::PropertyGet {
                object, property, ..
            } if property == "length" => object.as_ref(),
            bound => match runtime_call(bound, "arrayRecordForBound") {
                Some([mode, length, ..]) if self.record_mode(mode) => {
                    match runtime_call(length, "arrayRecordLength") {
                        Some([array]) => array,
                        _ => return None,
                    }
                }
                _ => return None,
            },
        };
        let Expr::LocalGet(a) = array else {
            return None;
        };
        let root = self.root_of(*a)?;
        let update = match update {
            Some(e) => match runtime_call(e, "arrayRecordForUpdate") {
                Some([mode, step]) if self.record_mode(mode) => Some(step),
                Some(_) => return None,
                None => Some(e),
            },
            None => None,
        };
        match update {
            Some(Expr::Update {
                id,
                op: perry_hir::UpdateOp::Increment,
                ..
            }) if id == idx => {}
            _ => return None,
        }
        Some((*idx, root))
    }

    fn walk_expr(&mut self, e: &Expr) {
        if self.record_dead && self.walk_record_expr(e) {
            return;
        }
        match e {
            // An inline callback is a closed, single-use argument route: the
            // runtime passes the element at parameter 0 (or parameter 1 for
            // reduce). Record that parameter as an element-read candidate and
            // audit the closure body with the same escape walk as every other
            // candidate. Non-inline callbacks remain opaque escapes.
            Expr::ArrayForEach { array, callback } | Expr::ArrayMap { array, callback } => {
                if !self.walk_inline_array_callback(array, callback, 0) {
                    self.walk_expr(array);
                    self.walk_expr(callback);
                }
            }
            Expr::ArrayReduce {
                array,
                callback,
                initial,
            }
            | Expr::ArrayReduceRight {
                array,
                callback,
                initial,
            } => {
                let admitted = self.walk_inline_array_callback(array, callback, 1);
                if let Some(initial) = initial {
                    self.walk_expr(initial);
                }
                if !admitted {
                    self.walk_expr(array);
                    self.walk_expr(callback);
                }
            }
            // E5, direct spelling: `A[i].field`. Unlike a bare `A[i]`, this
            // does not hand the element reference to an untracked consumer.
            // Defer the declared-field check until E2 has resolved the exact
            // element class; the bound itself is known here.
            Expr::PropertyGet {
                object, property, ..
            } => {
                if let Expr::IndexGet {
                    object: array,
                    index,
                    ..
                }
                | Expr::RegionOut {
                    object: array,
                    index,
                    ..
                } = object.as_ref()
                {
                    if let (Expr::LocalGet(array_id), Expr::LocalGet(index_id)) =
                        (array.as_ref(), index.as_ref())
                    {
                        if let Some(root) = self.root_of(*array_id) {
                            if !self.in_closure
                                && self.bounded.iter().any(|(bounded_id, bounded_root)| {
                                    bounded_id == index_id && *bounded_root == root
                                })
                            {
                                self.direct_reads.push(DirectReadSite {
                                    root,
                                    index: *index_id,
                                    property: property.clone(),
                                });
                                return;
                            }
                        }
                    }
                }
                // `A.length` — the only property read admitted on the array.
                if let Expr::LocalGet(id) = object.as_ref() {
                    if self.root_of(*id).is_some() {
                        if property != "length" {
                            self.disq(*id);
                        }
                        return;
                    }
                }
                self.walk_expr(object);
            }
            Expr::PropertySet {
                object,
                property,
                value,
                ..
            } => {
                if let Expr::LocalGet(id) = object.as_ref() {
                    if self.root_of(*id).is_some() {
                        // Any property write on the array itself — including
                        // `A.length = 0`, which would punch holes.
                        self.disq(*id);
                        self.walk_expr(value);
                        return;
                    }
                }
                let _ = property;
                self.walk_expr(object);
                self.walk_expr(value);
            }
            Expr::PropertyUpdate { object, .. } => {
                if let Expr::LocalGet(id) = object.as_ref() {
                    if self.root_of(*id).is_some() {
                        self.disq(*id);
                        return;
                    }
                }
                self.walk_expr(object);
            }
            // E2: the one admitted write.
            Expr::ArrayPush {
                array_id, value, ..
            } => {
                if let Some(root) = self.root_of(*array_id) {
                    let site = match value.as_ref() {
                        Expr::New { class_name, .. } => PushValue::Fresh(class_name.clone()),
                        Expr::LocalGet(v) if self.root_of(*v).is_none() => PushValue::Local(*v),
                        _ => PushValue::Other,
                    };
                    self.pushes.entry(root).or_default().push(site);
                    // A tracked array stored as an ELEMENT of another array is
                    // reachable and mutable through that array —
                    // `outer[0][0] = x` is an `IndexSet` on an `IndexGet`,
                    // which neither walk tracks. Making the outer array
                    // `PushValue::Other` disqualifies the OUTER one only, and
                    // the arm below deliberately skips `walk_expr` for a
                    // `LocalGet` value, so the inner one would never reach the
                    // bare-reference arm. Disqualify it here. A producer local
                    // is not a tracked root, so the admitted `PushValue::Local`
                    // case is unaffected. (CodeRabbit, PR #7149.)
                    if let Expr::LocalGet(v) = value.as_ref() {
                        self.escaped_locals.insert(*v);
                        self.disq(*v);
                        return;
                    }
                    // Still walk for OTHER arrays nested in the value.
                    self.walk_expr(value);
                    return;
                }
                self.walk_expr(value);
            }
            // Every other id-keyed container mutator is a hard disqualifier.
            Expr::ArrayPushSpread { array_id, .. }
            | Expr::ArrayUnshift { array_id, .. }
            | Expr::ArraySplice { array_id, .. }
            | Expr::ArrayCopyWithin { array_id, .. } => {
                self.disq(*array_id);
                perry_hir::walker::walk_expr_children(e, &mut |c| self.walk_expr(c));
            }
            Expr::ArrayPop(id) | Expr::ArrayShift(id) => self.disq(*id),
            Expr::IndexSet {
                object,
                index,
                value,
                ..
            } => {
                if let Expr::LocalGet(id) = object.as_ref() {
                    self.disq(*id);
                }
                self.walk_expr(object);
                self.walk_expr(index);
                self.walk_expr(value);
            }
            Expr::IndexUpdate { object, index, .. } => {
                if let Expr::LocalGet(id) = object.as_ref() {
                    self.disq(*id);
                }
                self.walk_expr(object);
                self.walk_expr(index);
            }
            // ★ An element read the `Stmt::Let` arm did not license.
            //
            // It is tempting to treat this as harmless — a read cannot
            // transition a shape — but it hands out a REFERENCE to an element
            // that this walk then stops tracking. `f(A[i])` lets an opaque
            // callee add a property to an object that a licensed
            // `const s = A[k]` reads guard-free; `A[i].m()` runs a method
            // whose `this`-flow nothing vetted; `const r = A[0]` (a literal
            // index, so unlicensed) binds an element to a local that rule 2
            // never sees, and `r.extra = 1` reshapes it. All three would make
            // the OTHER members' fixed-offset loads wrong.
            //
            // So every unlicensed element read disqualifies the array. The
            // direct bounded declared-field form was consumed by the
            // `PropertyGet` arm above; every other form still reaches here.
            Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. } => {
                if let Expr::LocalGet(id) = object.as_ref() {
                    self.disq(*id);
                }
                self.walk_expr(object);
                self.walk_expr(index);
            }
            Expr::LocalSet(id, v) => {
                self.note_write(*id);
                self.disq(*id);
                if !matches!(v.as_ref(), Expr::Undefined) {
                    self.overwritten_locals.insert(*id);
                }
                self.walk_expr(v);
            }
            Expr::Update { id, .. } => {
                self.note_write(*id);
                self.disq(*id);
            }
            // Any bare reference to the array in a position the arms above did
            // not admit — a call argument, a `new` argument, an element of
            // another container, a spread, an untracked `Let` init (mutable,
            // boxed, or module-global, so the alias pre-pass skipped it) —
            // creates an alias this walk cannot follow.
            Expr::LocalGet(id) => {
                self.escaped_locals.insert(*id);
                self.disq(*id)
            }
            Expr::Closure {
                body,
                captures,
                mutable_captures,
                ..
            } => {
                for c in captures.iter().chain(mutable_captures.iter()) {
                    self.escaped_locals.insert(*c);
                    self.disq(*c);
                }
                let outer = self.in_closure;
                self.in_closure = true;
                self.walk_stmts(body);
                self.in_closure = outer;
            }
            _ => {
                perry_hir::walker::walk_expr_children(e, &mut |c| self.walk_expr(c));
            }
        }
    }

    /// Mode-selected record expressions under a dead iterator mode: only the
    /// indexed arm runs. Returns true when `e` was consumed.
    fn walk_record_expr(&mut self, e: &Expr) -> bool {
        if let Expr::Conditional {
            condition,
            else_expr,
            ..
        } = e
        {
            if self.record_mode(condition) {
                self.walk_expr(else_expr);
                return true;
            }
            return false;
        }
        if let Some([mode, length, index, _protocol, completion]) =
            runtime_call(e, "arrayRecordForBound")
        {
            if self.record_mode(mode) {
                self.walk_expr(length);
                self.walk_expr(index);
                self.walk_expr(completion);
                return true;
            }
        }
        if let Some([mode, step]) = runtime_call(e, "arrayRecordForUpdate") {
            if self.record_mode(mode) {
                self.walk_expr(step);
                return true;
            }
        }
        if let Some([mode, _previous, element]) = runtime_call(e, "arrayRecordForValue") {
            if self.record_mode(mode) {
                self.walk_expr(element);
                return true;
            }
        }
        // The record's `A.length`.
        if let Some([Expr::LocalGet(array)]) = runtime_call(e, "arrayRecordLength") {
            if self.root_of(*array).is_some() {
                return true;
            }
        }
        // The array arm of IteratorClose lowers to nothing when `return` is
        // never reachable; the receiver is not handed anywhere.
        if let Some([Expr::LocalGet(array), rest @ ..]) = runtime_call(e, "arrayRecordClose") {
            if self.record_locals.contains(array) {
                for arg in rest {
                    self.walk_expr(arg);
                }
                return true;
            }
        }
        // A record's private source/payload released after the loop.
        if let Expr::LocalSet(id, value) = e {
            if self.record_locals.contains(id) && matches!(value.as_ref(), Expr::Undefined) {
                self.note_write(*id);
                return true;
            }
        }
        false
    }

    fn walk_inline_array_callback(
        &mut self,
        array: &Expr,
        callback: &Expr,
        element_param_index: usize,
    ) -> bool {
        let Expr::LocalGet(array_id) = array else {
            return false;
        };
        let Some(root) = self.root_of(*array_id) else {
            return false;
        };
        let Expr::Closure {
            func_id,
            params,
            is_arrow,
            is_async,
            is_generator,
            ..
        } = callback
        else {
            self.disqualified.insert(root);
            return false;
        };
        let Some(param) = params.get(element_param_index) else {
            self.disqualified.insert(root);
            return false;
        };
        // Array callbacks also receive the source array as their final
        // argument: `(element, index, array)` or
        // `(accumulator, element, index, array)`. Until that alias is tracked,
        // admitting a declared source-array parameter would let the callback
        // mutate the array behind this proof's back.
        let max_params_without_array_alias = element_param_index + 2;
        if !*is_arrow
            || *is_async
            || *is_generator
            || param.is_rest
            || params.len() > max_params_without_array_alias
            || params.iter().any(|p| p.arguments_object.is_some())
        {
            self.disqualified.insert(root);
            return false;
        }

        self.callbacks.push(CallbackReadSite {
            root,
            func_id: *func_id,
            param: param.id,
            param_ty: param.ty.clone(),
        });
        self.walk_expr(callback);
        true
    }
}

/// Every local referenced from `stmts`, including id-keyed array operations
/// and nested closure bodies. Reuse HIR's exhaustive local-id walker rather
/// than maintaining another list of expression variants in this proof pass.
fn local_refs(stmts: &[Stmt]) -> Vec<u32> {
    let mut refs = Vec::new();
    let mut visited_closures = HashSet::new();
    for stmt in stmts {
        perry_hir::collect_local_refs_stmt(stmt, &mut refs, &mut visited_closures);
    }
    refs
}

/// Statement walker over one region's statement tree.
///
/// It does NOT descend into closure bodies — those live inside `Expr`s, not
/// `Stmt`s. That is correct for both callers and deliberately so:
/// `collect_element_shape_facts` uses it for the E1 seed scan, where a closure
/// body's locals are its own ids and an outer array referenced from one is
/// disqualified by `ArrayWalk` (which does descend, through its own
/// `Expr::Closure` arm); and `element_read_seeds` uses it for the read seeds,
/// where `bounded_induction` already refuses to license anything under
/// `in_closure`, so a closure-body read is never a seed to find.
pub(super) fn walk_stmts<'a>(stmts: &'a [Stmt], f: &mut impl FnMut(&'a Stmt)) {
    for s in stmts {
        f(s);
        match s {
            Stmt::If {
                then_branch,
                else_branch,
                ..
            } => {
                walk_stmts(then_branch, f);
                if let Some(eb) = else_branch {
                    walk_stmts(eb, f);
                }
            }
            Stmt::While { body, .. } | Stmt::DoWhile { body, .. } => walk_stmts(body, f),
            Stmt::For { init, body, .. } => {
                if let Some(init) = init {
                    walk_stmts(std::slice::from_ref(init.as_ref()), f);
                }
                walk_stmts(body, f);
            }
            Stmt::Try {
                body,
                catch,
                finally,
                ..
            } => {
                walk_stmts(body, f);
                if let Some(c) = catch {
                    walk_stmts(&c.body, f);
                }
                if let Some(fin) = finally {
                    walk_stmts(fin, f);
                }
            }
            Stmt::Switch { cases, .. } => {
                for c in cases {
                    walk_stmts(&c.body, f);
                }
            }
            Stmt::Labeled { body, .. } => walk_stmts(std::slice::from_ref(body.as_ref()), f),
            _ => {}
        }
    }
}

/// The `const r = A[i]` bindings this region may seed as rule-1 provenance.
///
/// The site test is [`collect_element_shape_facts`] above; this only pairs the
/// ids it licensed with the `Stmt::Let` that binds them, so `ptr_shape.rs`
/// never seeds a candidate for an id with no binding in the region it is
/// analysing.
pub(super) fn element_read_seeds(
    stmts: &[Stmt],
    element_facts: &ElementShapeFacts,
) -> Vec<(u32, String)> {
    let mut out = Vec::new();
    if element_facts.is_empty() {
        return out;
    }
    // Reuses this module's one statement walker rather than carrying a second
    // copy of the traversal. Two traversals that have to agree, drifting by
    // one `Stmt` variant, is a bug class this file cannot afford: a missed
    // variant here silently withholds a SEED, and a missed variant in
    // `ArrayWalk` silently withholds a DISQUALIFICATION.
    walk_stmts(stmts, &mut |s| {
        if let Stmt::Let {
            id,
            init: Some(Expr::IndexGet { .. } | Expr::RegionOut { .. } | Expr::LocalGet(_)),
            ..
        } = s
        {
            if let Some(class_name) = element_facts.element_read_class(*id) {
                out.push((*id, class_name.to_string()));
            }
        }
    });
    out
}
#[cfg(test)]
#[path = "ptr_shape_elements_tests.rs"]
mod tests;

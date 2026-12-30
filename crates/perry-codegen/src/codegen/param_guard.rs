//! Runtime type descriptors for guarded ordinary-parameter specialization.
//!
//! TypeScript annotations are candidates, never proofs. This module turns the
//! guardable subset into a compact, immutable graph consumed by
//! `js_param_type_guard`. Graph edges (rather than recursively nested bytes)
//! let recursive aliases such as `Node` and `Env` terminate, and deterministic
//! field ordering keeps object-cache inputs stable.

use std::collections::{HashMap, HashSet};

use perry_hir::types::Type;

#[derive(Debug, Clone)]
pub(crate) struct SpecParamGuard {
    /// The exact HIR fact made available only inside the successful clone.
    pub proof: Type,
    /// Module-unique rodata symbol containing `descriptor`.
    pub descriptor_name: String,
    pub descriptor: Vec<u8>,
}

#[derive(Debug, Clone)]
struct GuardField {
    name: String,
    optional: bool,
    ty: u32,
}

#[derive(Debug, Clone)]
enum GuardNode {
    Any,
    Number,
    Int32,
    Boolean,
    String,
    StringLiteral(String),
    Null,
    Undefined,
    BigInt,
    Symbol,
    Array(u32),
    Tuple(Vec<u32>),
    Object {
        class_id: Option<u32>,
        fields: Vec<GuardField>,
    },
    /// A class proved by identity + its shape, with no field walk: the
    /// receiver's shape must carry an `F64` lane on each of the chain's
    /// `field_count` slots. Only for a chain whose every field is declared
    /// `number` — see `OP_CLASS_NOMINAL` in the runtime validator.
    ClassNominal {
        class_id: u32,
        field_count: u32,
    },
    Union(Vec<u32>),
    RecursiveRef(u32),
    Map {
        key: u32,
        value: u32,
    },
    Set(u32),
}

struct GuardGraphBuilder<'a> {
    nodes: Vec<GuardNode>,
    named: HashMap<String, u32>,
    building_named: HashSet<String>,
    type_aliases: &'a crate::TypeAliases,
    interfaces: &'a HashMap<String, perry_hir::Interface>,
    classes: &'a HashMap<String, &'a perry_hir::Class>,
    class_ids: &'a HashMap<String, u32>,
}

impl<'a> GuardGraphBuilder<'a> {
    fn reserve(&mut self) -> u32 {
        let id = self.nodes.len() as u32;
        self.nodes.push(GuardNode::Any);
        id
    }

    fn push(&mut self, node: GuardNode) -> u32 {
        let id = self.nodes.len() as u32;
        self.nodes.push(node);
        id
    }

    fn build_fields(
        &mut self,
        fields: impl IntoIterator<Item = (String, Type, bool)>,
    ) -> Option<Vec<GuardField>> {
        fields
            .into_iter()
            .map(|(name, ty, optional)| {
                // The proof consumers currently expose a property's declared
                // type, not `T | undefined`. Do not admit optional fields
                // until that fact propagation models absence explicitly.
                if optional {
                    return None;
                }
                Some(GuardField {
                    name,
                    optional,
                    ty: self.build_type(&ty, true)?,
                })
            })
            .collect()
    }

    /// Every declared instance field on `name`'s inheritance chain, in
    /// root-to-leaf declaration order, with the most-derived declaration
    /// winning a shadowed name.
    ///
    /// Returns `None` — keeping the parameter generic — for any class whose
    /// declared field set is not the whole truth about its instances:
    ///
    /// * generic (unsubstituted `T`-typed fields),
    /// * a native, dynamic, or unresolvable base, whose fields HIR cannot see,
    /// * a computed-key field, whose `name` is a synthetic placeholder rather
    ///   than the runtime key,
    /// * a private field, which is not an ordinary own key,
    /// * an accessor anywhere on the chain that shares a field's name, since
    ///   the read the proof licenses would then run user code.
    ///
    /// Cycle-guarded like every other chain walk in this crate: same-named
    /// classes pulled across modules into one name-keyed table can form a
    /// parent cycle (`type_analysis_class_fields.rs` carries the same note).
    fn class_chain_fields(&mut self, name: &str) -> Option<(Vec<GuardField>, bool)> {
        let mut chain: Vec<&perry_hir::Class> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        let mut current = Some(name.to_string());
        while let Some(class_name) = current {
            if chain.len() > 64 || !seen.insert(class_name.clone()) {
                return None;
            }
            let class = self.classes.get(class_name.as_str()).copied()?;
            if !class.type_params.is_empty()
                || class.native_extends.is_some()
                || class.extends_expr.is_some()
            {
                return None;
            }
            chain.push(class);
            current = class.extends_name.clone();
        }
        // Root first, so a subclass's redeclaration overwrites its parent's.
        chain.reverse();
        let mut order: Vec<String> = Vec::new();
        let mut declared: HashMap<String, Type> = HashMap::new();
        let mut accessors: HashSet<&str> = HashSet::new();
        for class in &chain {
            for (accessor, _) in class.getters.iter().chain(class.setters.iter()) {
                accessors.insert(accessor.as_str());
            }
            for field in &class.fields {
                if field.key_expr.is_some() || field.is_private {
                    return None;
                }
                if declared
                    .insert(field.name.clone(), field.ty.clone())
                    .is_none()
                {
                    order.push(field.name.clone());
                }
            }
        }
        if order.iter().any(|field| accessors.contains(field.as_str())) {
            return None;
        }
        let fields: Vec<(String, Type, bool)> = order
            .into_iter()
            .map(|field| {
                let ty = declared.get(&field).cloned()?;
                Some((field, ty, false))
            })
            .collect::<Option<Vec<_>>>()?;
        // A chain whose every field is a raw-f64 candidate needs no walk: the
        // shape's `F64` lanes over the chain's slots state the same value fact
        // for all of them at once. An EMPTY chain is deliberately excluded — it
        // has no value fact to carry, so requiring lanes there could only
        // reject receivers the by-name walk accepts, buying nothing. A chain
        // with more fields than the shape has lanes keeps the walk.
        let nominal = !fields.is_empty()
            && fields.len() <= crate::typed_shape::BIRTH_REP_SLOTS as usize
            && fields
                .iter()
                .all(|(_, ty, _)| crate::typed_shape::type_is_raw_f64_candidate(ty));
        Some((self.build_fields(fields)?, nominal))
    }

    fn build_named(&mut self, name: &str) -> Option<u32> {
        if let Some(id) = self.named.get(name) {
            return if self.building_named.contains(name) {
                Some(self.push(GuardNode::RecursiveRef(*id)))
            } else {
                Some(*id)
            };
        }
        let id = self.reserve();
        self.named.insert(name.to_string(), id);
        self.building_named.insert(name.to_string());

        let node = if let Some(alias) = self.type_aliases.get(name) {
            let alias_id = self.build_type(alias, true)?;
            self.nodes.get(alias_id as usize)?.clone()
        } else if let Some(interface) = self.interfaces.get(name) {
            // Extended/generic interfaces need substitution + inherited-field
            // flattening. Stay generic until the descriptor can prove both.
            if !interface.extends.is_empty()
                || !interface.type_params.is_empty()
                || !interface.methods.is_empty()
            {
                return None;
            }
            let fields = self.build_fields(
                interface
                    .properties
                    .iter()
                    .map(|p| (p.name.clone(), p.ty.clone(), p.optional)),
            )?;
            GuardNode::Object {
                class_id: None,
                fields,
            }
        } else if let Some(class_id) = self.class_ids.get(name).copied().filter(|id| *id != 0) {
            // (#8099) A class parameter is validated exactly like an interface
            // one — every declared field on the inheritance chain, by name —
            // plus a prototype-shape ancestry check that no structural
            // type can supply. The identity half is what gives
            // `param_type_guard.rs`'s class branch its first caller.
            //
            // The refusal this replaces claimed compact class instances have
            // no `keys_array` to validate against. They do:
            // `object_alloc_class_inline_keys_impl` installs a per-class array
            // built once at module init, so `own_data_field` resolves a class
            // instance's fields the same way it resolves a literal's. The
            // stale claim came from the doc comment on
            // `ObjectHeader::keys_array`, corrected alongside this.
            //
            // Identity ALONE was measured and rejected on `tree`/`tree_wide`:
            // the clone came out structurally identical to the `$generic`
            // sibling it routed around, so the guard was pure cost — -51% and
            // -30%. That verdict is REAL BUT LOCAL, and the conclusion once
            // drawn from it here ("the field VALUE facts are the whole
            // payload") was too broad. Two corrections:
            //
            // 1. Codegen never reads these field nodes. The clone is compiled
            //    with `SpecParamGuard::proof`, which is `param.ty` — a NAME —
            //    and looks the class's fields up from `ctx.classes`, which it
            //    has from the annotation either way. Forcing `fields` empty
            //    and recompiling leaves all 24 emitted specialized and
            //    generic clone bodies across a 16-function probe set
            //    unchanged. The
            //    descriptor is the runtime ENFORCEMENT of the proof, not the
            //    proof. `tree` is identical to its `$generic` because its
            //    fields are reference-typed and both bodies route through
            //    `js_typed_feedback_class_field_get_guard` — a property of
            //    that class shape, not of identity-only descriptors.
            // 2. That regression cannot recur regardless: wave 1's
            //    `spec_clone_consumes_no_proof` (`codegen/function.rs`) now
            //    detects a clone identical to its generic sibling and emits a
            //    plain forwarder, dropping the guard.
            //
            // What the walk still buys is the VALUE half of the proof, and
            // only for fields the intact bit cannot speak for — see the
            // `nominal` branch below.
            //
            // Cost is bounded by #8094's existing rule rather than a new one:
            // a field-bearing descriptor claims heap CONTENTS, so a
            // reference-typed parameter carrying one is refused in any body
            // that contains a call. A recursive class (`Tree.left: Tree`)
            // therefore cannot be guarded in the recursive walker that would
            // make its validation O(nodes x depth).
            let (fields, nominal) = self.class_chain_fields(name)?;
            if nominal {
                // Every declared field is `number`, so (class chain reaches C,
                // the shape has an `F64` lane on each field slot) implies each
                // one holds a plain double — the whole payload of the walk this
                // replaces. Measured at ~326 instructions per field walked.
                GuardNode::ClassNominal {
                    class_id,
                    field_count: fields.len() as u32,
                }
            } else {
                GuardNode::Object {
                    class_id: Some(class_id),
                    fields,
                }
            }
        } else {
            self.building_named.remove(name);
            self.named.remove(name);
            self.nodes.pop();
            return None;
        };
        self.building_named.remove(name);
        self.nodes[id as usize] = node;
        Some(id)
    }

    fn build_type(&mut self, ty: &Type, nested: bool) -> Option<u32> {
        Some(match ty {
            Type::Any | Type::Unknown | Type::TypeVar(_) if nested => self.push(GuardNode::Any),
            Type::Any | Type::Unknown | Type::TypeVar(_) | Type::Never => return None,
            Type::Void => self.push(GuardNode::Undefined),
            Type::Null => self.push(GuardNode::Null),
            Type::Boolean => self.push(GuardNode::Boolean),
            Type::Number => self.push(GuardNode::Number),
            Type::Int32 => self.push(GuardNode::Int32),
            Type::BigInt => self.push(GuardNode::BigInt),
            Type::String => self.push(GuardNode::String),
            Type::StringLiteral(value) => self.push(GuardNode::StringLiteral(value.clone())),
            Type::Symbol => self.push(GuardNode::Symbol),
            Type::Array(elem) => {
                let elem = self.build_type(elem, true)?;
                self.push(GuardNode::Array(elem))
            }
            Type::Tuple(elems) => {
                let elems = elems
                    .iter()
                    .map(|elem| self.build_type(elem, true))
                    .collect::<Option<Vec<_>>>()?;
                self.push(GuardNode::Tuple(elems))
            }
            Type::Object(obj) => {
                // A finite field descriptor does not prove arbitrary values
                // reachable through an index signature.
                if obj.index_signature.is_some() {
                    return None;
                }
                let mut names = obj
                    .property_order
                    .clone()
                    .unwrap_or_else(|| obj.properties.keys().cloned().collect());
                if obj.property_order.is_none() {
                    names.sort();
                }
                let fields = self.build_fields(names.into_iter().filter_map(|name| {
                    obj.properties
                        .get(&name)
                        .map(|p| (name, p.ty.clone(), p.optional))
                }))?;
                self.push(GuardNode::Object {
                    class_id: None,
                    fields,
                })
            }
            Type::Union(variants) => {
                if variants.is_empty() {
                    return None;
                }
                let variants = variants
                    .iter()
                    .map(|variant| self.build_type(variant, true))
                    .collect::<Option<Vec<_>>>()?;
                self.push(GuardNode::Union(variants))
            }
            Type::Named(name) => self.build_named(name)?,
            Type::Generic { base, type_args } if base == "Array" && type_args.len() == 1 => {
                let elem = self.build_type(&type_args[0], true)?;
                self.push(GuardNode::Array(elem))
            }
            Type::Generic { base, type_args } if base == "Map" && type_args.len() == 2 => {
                let key = self.build_type(&type_args[0], true)?;
                let value = self.build_type(&type_args[1], true)?;
                self.push(GuardNode::Map { key, value })
            }
            Type::Generic { base, type_args } if base == "Set" && type_args.len() == 1 => {
                let elem = self.build_type(&type_args[0], true)?;
                self.push(GuardNode::Set(elem))
            }
            Type::Generic { .. } | Type::Promise(_) | Type::Function(_) => return None,
        })
    }
}

const MAGIC: u32 = 0x3254_4750; // `PGT2`, little-endian.

/// Set on a container node's op byte to tell `js_param_type_guard` that a
/// visit to that node must be recorded in the traversal's visited set
/// (`OP_TRACK_VISIT` in `perry-runtime`'s `param_type_guard`).
///
/// The validator kept the set unconditionally, which cost a linear scan of up
/// to 64 entries — and past that a `HashSet` insert — for every container it
/// touched. On the shapes that actually pay for guards that is per ARRAY
/// ELEMENT: validating `p: { toks: Token[], pos: number }` on every `peek(p)`
/// recorded one entry per token, none of which can ever be consulted. The set
/// only earns its keep on a node that can be entered twice, and the compiler
/// owns the graph, so it decides that here instead (#8202).
const OP_TRACK_VISIT: u8 = 0x80;

fn node_children(node: &GuardNode) -> Vec<u32> {
    match node {
        GuardNode::Array(elem) | GuardNode::Set(elem) | GuardNode::RecursiveRef(elem) => {
            vec![*elem]
        }
        GuardNode::Tuple(elems) | GuardNode::Union(elems) => elems.clone(),
        GuardNode::Object { fields, .. } => fields.iter().map(|field| field.ty).collect(),
        GuardNode::Map { key, value } => vec![*key, *value],
        _ => Vec::new(),
    }
}

/// Only these ops consult the visited set at all; tagging anything else would
/// change bytes the validator never reads.
fn is_container(node: &GuardNode) -> bool {
    matches!(
        node,
        GuardNode::Array(_)
            | GuardNode::Tuple(_)
            | GuardNode::Object { .. }
            | GuardNode::Map { .. }
            | GuardNode::Set(_)
    )
}

/// Every node that lies on a directed cycle: its strongly-connected component
/// has more than one member, or it points at itself. Iterative Tarjan, so a
/// 4096-node descriptor cannot blow the compiler's stack.
fn cycle_members(children: &[Vec<u32>]) -> Vec<bool> {
    let count = children.len();
    let mut index = vec![u32::MAX; count];
    let mut low = vec![0u32; count];
    let mut on_stack = vec![false; count];
    let mut component: Vec<u32> = Vec::new();
    let mut cycle = vec![false; count];
    let mut next_index = 0u32;
    // (node, next unvisited child slot)
    let mut work: Vec<(u32, usize)> = Vec::new();

    for root in 0..count {
        if index[root] != u32::MAX {
            continue;
        }
        index[root] = next_index;
        low[root] = next_index;
        next_index += 1;
        component.push(root as u32);
        on_stack[root] = true;
        work.push((root as u32, 0));

        while let Some((node, cursor)) = work.pop() {
            let node_index = node as usize;
            if let Some(child) = children[node_index].get(cursor).copied() {
                work.push((node, cursor + 1));
                let child_index = child as usize;
                if child_index >= count {
                    continue;
                }
                if child == node {
                    cycle[node_index] = true;
                } else if index[child_index] == u32::MAX {
                    index[child_index] = next_index;
                    low[child_index] = next_index;
                    next_index += 1;
                    component.push(child);
                    on_stack[child_index] = true;
                    work.push((child, 0));
                } else if on_stack[child_index] {
                    low[node_index] = low[node_index].min(index[child_index]);
                }
                continue;
            }
            if low[node_index] == index[node_index] {
                let mut members: Vec<u32> = Vec::new();
                while let Some(top) = component.pop() {
                    on_stack[top as usize] = false;
                    members.push(top);
                    if top == node {
                        break;
                    }
                }
                if members.len() > 1 {
                    for member in members {
                        cycle[member as usize] = true;
                    }
                }
            }
            if let Some((parent, _)) = work.last().copied() {
                let parent_index = parent as usize;
                low[parent_index] = low[parent_index].min(low[node_index]);
            }
        }
    }
    cycle
}

/// One bit per node: does a visit to it have to go in the visited set?
///
/// Two facts make the set load-bearing, and both are properties of this
/// immutable graph rather than of the value being validated:
///
/// * **termination** — a value cycle (`env.parent === env`) can only walk
///   forever through a node that reaches itself, so every node on a descriptor
///   cycle is recorded;
/// * **no re-walk blowup** — a node the traversal can enter twice with the same
///   address memoizes, which keeps total work linear in (address, node) pairs.
///   `entries` answers that by propagating a saturating "how many ways in"
///   count from the root, resetting at each node already known to memoize.
///
/// Everything else — the tree-shaped descriptors that dominate real guarded
/// parameters — records nothing, because a second visit could never be
/// consulted anyway.
fn visit_tracking_bits(nodes: &[GuardNode], root: u32) -> Vec<bool> {
    let count = nodes.len();
    let children: Vec<Vec<u32>> = nodes.iter().map(node_children).collect();
    let mut parents: Vec<Vec<u32>> = vec![Vec::new(); count];
    for (id, edges) in children.iter().enumerate() {
        for child in edges {
            if let Some(slot) = parents.get_mut(*child as usize) {
                slot.push(id as u32);
            }
        }
    }

    // Only a CONTAINER on a cycle actually memoizes — the validator consults
    // the set nowhere else — so only those cut the propagation below. A union
    // or recursive-reference cycle carrying no container is bounded by the
    // validator's depth cap instead, exactly as it is today.
    let cycles = cycle_members(&children);
    let mut track: Vec<bool> = nodes
        .iter()
        .enumerate()
        .map(|(id, node)| is_container(node) && cycles[id])
        .collect();
    // Saturating at 2: "can be entered more than once" is the whole question.
    let mut entries = vec![0u8; count];
    if let Some(slot) = entries.get_mut(root as usize) {
        *slot = 1;
    }
    let mut work: Vec<u32> = (0..count as u32).collect();
    while let Some(node) = work.pop() {
        let node_index = node as usize;
        let mut value = u8::from(node == root);
        for parent in &parents[node_index] {
            let parent_index = *parent as usize;
            // A node that already memoizes hands its subtree exactly one entry,
            // however many ways the walk reached the node itself.
            let out = if track[parent_index] {
                1
            } else {
                entries[parent_index]
            };
            value = value.saturating_add(out).min(2);
        }
        if value > entries[node_index] {
            entries[node_index] = value;
            work.extend_from_slice(&children[node_index]);
        }
    }

    for (id, node) in nodes.iter().enumerate() {
        track[id] = is_container(node) && (track[id] || entries[id] >= 2);
    }
    track
}

fn put_u16(out: &mut Vec<u8>, value: u16) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn put_u32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn encode_node(node: &GuardNode) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    match node {
        GuardNode::Any => out.push(0),
        GuardNode::Number => out.push(1),
        GuardNode::Int32 => out.push(2),
        GuardNode::Boolean => out.push(3),
        GuardNode::String => out.push(4),
        GuardNode::Null => out.push(5),
        GuardNode::Undefined => out.push(6),
        GuardNode::BigInt => out.push(7),
        GuardNode::Symbol => out.push(8),
        GuardNode::Array(elem) => {
            out.push(9);
            put_u32(&mut out, *elem);
        }
        GuardNode::Tuple(elems) => {
            out.push(10);
            put_u32(&mut out, elems.len().try_into().ok()?);
            for elem in elems {
                put_u32(&mut out, *elem);
            }
        }
        GuardNode::Object { class_id, fields } => {
            out.push(11);
            put_u32(&mut out, class_id.unwrap_or(0));
            put_u32(&mut out, fields.len().try_into().ok()?);
            for field in fields {
                out.push(field.optional as u8);
                put_u16(&mut out, field.name.len().try_into().ok()?);
                out.extend_from_slice(field.name.as_bytes());
                put_u32(&mut out, field.ty);
            }
        }
        GuardNode::ClassNominal {
            class_id,
            field_count,
        } => {
            out.push(17);
            put_u32(&mut out, *class_id);
            put_u32(&mut out, *field_count);
        }
        GuardNode::Union(variants) => {
            out.push(12);
            put_u32(&mut out, variants.len().try_into().ok()?);
            for variant in variants {
                put_u32(&mut out, *variant);
            }
        }
        GuardNode::StringLiteral(value) => {
            out.push(13);
            put_u32(&mut out, value.len().try_into().ok()?);
            out.extend_from_slice(value.as_bytes());
        }
        GuardNode::RecursiveRef(target) => {
            out.push(14);
            put_u32(&mut out, *target);
        }
        GuardNode::Map { key, value } => {
            out.push(15);
            put_u32(&mut out, *key);
            put_u32(&mut out, *value);
        }
        GuardNode::Set(elem) => {
            out.push(16);
            put_u32(&mut out, *elem);
        }
    }
    Some(out)
}

/// Whether validation has a value-independent upper bound. Arrays, maps and
/// sets walk a runtime-sized collection; a descriptor cycle can walk a
/// runtime-sized object graph. Everything else visits a fixed graph of fields
/// and union arms whose size the compiler owns.
fn descriptor_walk_is_bounded(nodes: &[GuardNode], root: u32) -> bool {
    let children: Vec<Vec<u32>> = nodes.iter().map(node_children).collect();
    let cycle = cycle_members(&children);
    let mut seen = vec![false; nodes.len()];
    let mut work = vec![root];
    while let Some(node) = work.pop() {
        let Ok(index) = usize::try_from(node) else {
            return false;
        };
        let (Some(entry), Some(children), Some(on_cycle), Some(visited)) = (
            nodes.get(index),
            children.get(index),
            cycle.get(index),
            seen.get_mut(index),
        ) else {
            return false;
        };
        if std::mem::replace(visited, true) {
            continue;
        }
        if *on_cycle
            || matches!(
                entry,
                GuardNode::Array(_) | GuardNode::Map { .. } | GuardNode::Set(_)
            )
        {
            return false;
        }
        work.extend(children);
    }
    true
}

fn descriptor_for_type_with_walk_bound(
    ty: &Type,
    type_aliases: &crate::TypeAliases,
    interfaces: &HashMap<String, perry_hir::Interface>,
    classes: &HashMap<String, &perry_hir::Class>,
    class_ids: &HashMap<String, u32>,
) -> Option<(Vec<u8>, bool)> {
    let mut builder = GuardGraphBuilder {
        nodes: Vec::new(),
        named: HashMap::new(),
        building_named: HashSet::new(),
        type_aliases,
        interfaces,
        classes,
        class_ids,
    };
    let root = builder.build_type(ty, false)?;
    let walk_is_bounded = descriptor_walk_is_bounded(&builder.nodes, root);
    let mut bodies = builder
        .nodes
        .iter()
        .map(encode_node)
        .collect::<Option<Vec<_>>>()?;
    for (body, tracked) in bodies
        .iter_mut()
        .zip(visit_tracking_bits(&builder.nodes, root))
    {
        if tracked && let Some(op) = body.first_mut() {
            *op |= OP_TRACK_VISIT;
        }
    }
    let node_count: u32 = bodies.len().try_into().ok()?;
    let header_len = 12usize.checked_add((bodies.len() + 1).checked_mul(4)?)?;
    let mut offset: u32 = header_len.try_into().ok()?;
    let mut out = Vec::with_capacity(header_len + bodies.iter().map(Vec::len).sum::<usize>());
    put_u32(&mut out, MAGIC);
    put_u32(&mut out, root);
    put_u32(&mut out, node_count);
    for body in &bodies {
        put_u32(&mut out, offset);
        offset = offset.checked_add(body.len().try_into().ok()?)?;
    }
    put_u32(&mut out, offset);
    for body in bodies {
        out.extend_from_slice(&body);
    }
    Some((out, walk_is_bounded))
}

#[cfg(test)]
fn descriptor_for_type(
    ty: &Type,
    type_aliases: &crate::TypeAliases,
    interfaces: &HashMap<String, perry_hir::Interface>,
    classes: &HashMap<String, &perry_hir::Class>,
    class_ids: &HashMap<String, u32>,
) -> Option<Vec<u8>> {
    descriptor_for_type_with_walk_bound(ty, type_aliases, interfaces, classes, class_ids)
        .map(|(descriptor, _)| descriptor)
}

/// The declarations a parameter type may name.
pub(crate) struct DeclaredTypes<'a> {
    pub(crate) type_aliases: &'a crate::TypeAliases,
    pub(crate) interfaces: &'a HashMap<String, perry_hir::Interface>,
    pub(crate) classes: &'a HashMap<String, &'a perry_hir::Class>,
    pub(crate) class_ids: &'a HashMap<String, u32>,
}

pub(crate) fn declaration_guards(
    function_id: u32,
    module_prefix: &str,
    params: &[perry_hir::Param],
    demoted_params: &[bool],
    // (#8094) Guard-only ineligibility, kept SEPARATE from `demoted_params`
    // because that mask also drives raw representation selection: a reference
    // parameter that cannot keep a descriptor proof can still be passed in a
    // raw slot.
    guard_blocked: &[bool],
    DeclaredTypes {
        type_aliases,
        interfaces,
        classes,
        class_ids,
    }: DeclaredTypes<'_>,
) -> Vec<Option<SpecParamGuard>> {
    params
        .iter()
        .zip(demoted_params.iter())
        .zip(guard_blocked.iter())
        .enumerate()
        .map(|(index, ((param, demoted), blocked))| {
            if *demoted || *blocked || matches!(param.ty, Type::Any | Type::Unknown | Type::Never) {
                return None;
            }
            let (descriptor, walk_is_bounded) = descriptor_for_type_with_walk_bound(
                &param.ty,
                type_aliases,
                interfaces,
                classes,
                class_ids,
            )?;
            // #8202: `peek(p: Parser)` walked every token to enter an O(1)
            // body, while `asNum(v: Value)` admitted a recursive 123-node
            // graph to read one discriminant and one field. The validator was
            // 9.8-12% of those programs and the clone it licensed was worth
            // only 0.1-0.2%. Do not emit a guard whose work grows with the
            // input.
            //
            // A loop in the body used to lift this, on the theory that array
            // reducers amortize validation over their own traversal. Measured,
            // they do not. The walk is a SECOND full pass over the same array,
            // and the clone's saving per element is smaller than the walk's
            // cost per element, so the guarded arm loses at every length —
            // instructions per call against the same body taking an unproven
            // parameter, both arms re-run in one window:
            //
            //   Pt[],      16 elements   11,635 vs  9,360   +24.3%
            //   Pt[],    1600 elements  789,536 vs 550,881   +43.3%
            //   string[],  16 elements   10,210 vs  9,818    +4.0%
            //   string[], 1600 elements  603,351 vs 529,337  +14.0%
            //
            // Refusing is the win: the fallback is the generic body. Note the
            // penalty GROWS with length, which is the opposite of what
            // amortization would predict, and is why a longer array cannot be
            // the case that rescues the rule.
            if !walk_is_bounded {
                return None;
            }
            Some(SpecParamGuard {
                proof: param.ty.clone(),
                descriptor_name: guard_descriptor_name(module_prefix, function_id, index),
                descriptor,
            })
        })
        .collect()
}

pub(crate) fn guard_descriptor_name(module_prefix: &str, function_id: u32, index: usize) -> String {
    format!("perry_param_guard_{module_prefix}_{function_id}_{index}")
}

/// Build a descriptor for a proof inferred from a guarded direct-call shape
/// rather than from the callee's annotation. The caller owns the eligibility
/// checks; this helper deliberately only serializes the requested type.
pub(crate) fn inferred_guard(
    proof: Type,
    descriptor_name: String,
    type_aliases: &crate::TypeAliases,
    interfaces: &HashMap<String, perry_hir::Interface>,
    classes: &HashMap<String, &perry_hir::Class>,
    class_ids: &HashMap<String, u32>,
) -> Option<SpecParamGuard> {
    let (descriptor, _) =
        descriptor_for_type_with_walk_bound(&proof, type_aliases, interfaces, classes, class_ids)?;
    Some(SpecParamGuard {
        proof,
        descriptor_name,
        descriptor,
    })
}

pub(crate) struct GuardedUndefinedMethodCandidate {
    pub param_index: usize,
    pub body_nodes: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct GuardedFalsyFieldDefaultMethodCandidate {
    pub param_index: usize,
    pub prologue_stmt_index: usize,
    pub field_index: usize,
    pub body_nodes: usize,
}

const MAX_GUARDED_UNDEFINED_METHOD_NODES: usize = 1_024;

/// Select one optional parameter whose exact-`undefined` value can profitably
/// specialize an instance method body.
///
/// TypeScript's `p?: T` is lowered as `default: Some(Expr::Undefined)` plus a
/// semantic no-op prologue (`if (p === undefined) p = undefined`).  The
/// annotation is not a runtime proof, so this function only nominates a clone;
/// the public method wrapper must still compare the actual NaN-box bits with
/// `TAG_UNDEFINED` before entering it.
///
/// The clone proof remains valid only when the parameter is immutable outside
/// that synthetic prologue and is not referenced by a nested closure.  The
/// profitability predicate is deliberately narrow and bounded: the parameter
/// must guard an `if (p && ...)` inside a loop, which lets the clone erase a
/// repeated truthiness dispatch and the whole conditional call arm.
pub(crate) fn guarded_undefined_method_candidate(
    method: &perry_hir::Function,
) -> Option<GuardedUndefinedMethodCandidate> {
    use perry_hir::{CompareOp, Expr, LogicalOp, Stmt};

    let body_nodes = super::closure_collect::count_body_nodes(&method.body);
    if method.is_async
        || method.is_generator
        || method.params.is_empty()
        || body_nodes > MAX_GUARDED_UNDEFINED_METHOD_NODES
    {
        return None;
    }
    let closure_refs = crate::expr::collect_closure_referenced_locals(&method.body);

    fn is_synthetic_undefined_default(stmt: &Stmt, id: u32) -> bool {
        let Stmt::If {
            condition:
                Expr::Compare {
                    op: CompareOp::Eq,
                    left,
                    right,
                    ..
                },
            then_branch,
            else_branch: None,
        } = stmt
        else {
            return false;
        };
        let compares_undefined = matches!(
            (left.as_ref(), right.as_ref()),
            (Expr::LocalGet(local), Expr::Undefined)
                | (Expr::Undefined, Expr::LocalGet(local)) if *local == id
        );
        compares_undefined
            && matches!(
                then_branch.as_slice(),
                [Stmt::Expr(Expr::LocalSet(local, value))]
                    if *local == id && matches!(value.as_ref(), Expr::Undefined)
            )
    }

    fn expr_has_guard(expr: &Expr, id: u32) -> bool {
        if matches!(
            expr,
            Expr::Logical {
                op: LogicalOp::And,
                left,
                ..
            } if matches!(left.as_ref(), Expr::LocalGet(local) if *local == id)
        ) {
            return true;
        }
        let mut found = false;
        perry_hir::walker::walk_expr_children(expr, &mut |child| {
            found |= expr_has_guard(child, id);
        });
        found
    }

    fn body_has_loop_guard(stmts: &[Stmt], id: u32, in_loop: bool) -> bool {
        stmts.iter().any(|stmt| match stmt {
            Stmt::If {
                condition,
                then_branch,
                else_branch,
            } => {
                (in_loop && expr_has_guard(condition, id))
                    || body_has_loop_guard(then_branch, id, in_loop)
                    || else_branch
                        .as_deref()
                        .is_some_and(|body| body_has_loop_guard(body, id, in_loop))
            }
            Stmt::While { condition, body } | Stmt::DoWhile { condition, body } => {
                expr_has_guard(condition, id) || body_has_loop_guard(body, id, true)
            }
            Stmt::For {
                init,
                condition,
                update,
                body,
            } => {
                init.as_deref().is_some_and(|stmt| {
                    body_has_loop_guard(std::slice::from_ref(stmt), id, in_loop)
                }) || condition
                    .as_ref()
                    .is_some_and(|expr| expr_has_guard(expr, id))
                    || update.as_ref().is_some_and(|expr| expr_has_guard(expr, id))
                    || body_has_loop_guard(body, id, true)
            }
            Stmt::Try {
                body,
                catch,
                finally,
                ..
            } => {
                body_has_loop_guard(body, id, in_loop)
                    || catch
                        .as_ref()
                        .is_some_and(|catch| body_has_loop_guard(&catch.body, id, in_loop))
                    || finally
                        .as_deref()
                        .is_some_and(|body| body_has_loop_guard(body, id, in_loop))
            }
            Stmt::Switch {
                discriminant,
                cases,
                ..
            } => {
                (in_loop && expr_has_guard(discriminant, id))
                    || cases
                        .iter()
                        .any(|case| body_has_loop_guard(&case.body, id, in_loop))
            }
            Stmt::Labeled { body, .. } => {
                body_has_loop_guard(std::slice::from_ref(body.as_ref()), id, in_loop)
            }
            Stmt::Expr(expr) | Stmt::Throw(expr) => in_loop && expr_has_guard(expr, id),
            Stmt::Return(Some(expr), _) => in_loop && expr_has_guard(expr, id),
            Stmt::Let {
                init: Some(expr), ..
            } => in_loop && expr_has_guard(expr, id),
            Stmt::Return(None, _)
            | Stmt::Let { init: None, .. }
            | Stmt::Break
            | Stmt::Continue
            | Stmt::LabeledBreak(_)
            | Stmt::LabeledContinue(_)
            | Stmt::PreallocateBoxes(_)
            | Stmt::PreallocateTdzBoxes(_)
            | Stmt::ReleaseBoxes(_) => false,
        })
    }

    method.params.iter().enumerate().find_map(|(index, param)| {
        if param.is_rest
            || param.arguments_object.is_some()
            || !matches!(param.default, Some(Expr::Undefined))
            || closure_refs.contains(&param.id)
        {
            return None;
        }
        let has_real_reassignment = method.body.iter().any(|stmt| {
            !is_synthetic_undefined_default(stmt, param.id)
                && crate::collectors::reassigned_locals(std::slice::from_ref(stmt))
                    .contains(&param.id)
        });
        (!has_real_reassignment && body_has_loop_guard(&method.body, param.id, false)).then_some(
            GuardedUndefinedMethodCandidate {
                param_index: index,
                body_nodes,
            },
        )
    })
}

/// Select an indexed method whose omitted final-style parameter defaults from
/// one declared receiver field and is subsequently used only as a direct
/// condition.
///
/// The candidate is not itself a value proof. The public indexed-method
/// wrapper must still prove all three mutable runtime facts before entering a
/// private clone: the actual argument is exactly `undefined`, the receiver has
/// this class's exact current ShapeId with ordinary packed fields, and the live
/// default slot is exactly canonical `false`. Every miss executes the original
/// body, including its ordinary property read and JavaScript truthiness.
pub(crate) fn guarded_falsy_field_default_method_candidate(
    class: &perry_hir::Class,
    method: &perry_hir::Function,
) -> Option<GuardedFalsyFieldDefaultMethodCandidate> {
    use perry_hir::{CompareOp, Expr, Stmt};

    if method.is_async
        || method.is_generator
        || class.extends.is_some()
        || class.extends_name.is_some()
        || class.native_extends.is_some()
        || class.extends_expr.is_some()
    {
        return None;
    }
    let body_nodes = super::closure_collect::count_body_nodes(&method.body);
    if body_nodes > MAX_GUARDED_UNDEFINED_METHOD_NODES {
        return None;
    }
    let closure_refs = crate::expr::collect_closure_referenced_locals(&method.body);

    fn field_default(expr: &Expr) -> Option<&str> {
        let Expr::PropertyGet {
            object, property, ..
        } = expr
        else {
            return None;
        };
        matches!(object.as_ref(), Expr::This).then_some(property.as_str())
    }

    fn is_matching_prologue(stmt: &Stmt, id: u32, field: &str) -> bool {
        let Stmt::If {
            condition:
                Expr::Compare {
                    op: CompareOp::Eq,
                    left,
                    right,
                    ..
                },
            then_branch,
            else_branch: None,
        } = stmt
        else {
            return false;
        };
        let compares_undefined = matches!(
            (left.as_ref(), right.as_ref()),
            (Expr::LocalGet(local), Expr::Undefined)
                | (Expr::Undefined, Expr::LocalGet(local)) if *local == id
        );
        compares_undefined
            && matches!(
                then_branch.as_slice(),
                [Stmt::Expr(Expr::LocalSet(local, value))]
                    if *local == id && field_default(value) == Some(field)
            )
    }

    fn scan_only_direct_conditions(stmts: &[Stmt], id: u32, guards: &mut usize) -> bool {
        use crate::collectors::expr_contains_local_get;
        stmts.iter().all(|stmt| match stmt {
            Stmt::If {
                condition,
                then_branch,
                else_branch,
            } => {
                if matches!(condition, Expr::LocalGet(local) if *local == id) {
                    *guards += 1;
                } else if expr_contains_local_get(condition, id) {
                    return false;
                }
                scan_only_direct_conditions(then_branch, id, guards)
                    && else_branch
                        .as_deref()
                        .is_none_or(|body| scan_only_direct_conditions(body, id, guards))
            }
            Stmt::While { condition, body } | Stmt::DoWhile { condition, body } => {
                !expr_contains_local_get(condition, id)
                    && scan_only_direct_conditions(body, id, guards)
            }
            Stmt::For {
                init,
                condition,
                update,
                body,
            } => {
                init.as_deref().is_none_or(|stmt| {
                    scan_only_direct_conditions(std::slice::from_ref(stmt), id, guards)
                }) && condition
                    .as_ref()
                    .is_none_or(|expr| !expr_contains_local_get(expr, id))
                    && update
                        .as_ref()
                        .is_none_or(|expr| !expr_contains_local_get(expr, id))
                    && scan_only_direct_conditions(body, id, guards)
            }
            Stmt::Try {
                body,
                catch,
                finally,
                ..
            } => {
                scan_only_direct_conditions(body, id, guards)
                    && catch
                        .as_ref()
                        .is_none_or(|catch| scan_only_direct_conditions(&catch.body, id, guards))
                    && finally
                        .as_deref()
                        .is_none_or(|body| scan_only_direct_conditions(body, id, guards))
            }
            Stmt::Switch {
                discriminant,
                cases,
                ..
            } => {
                !expr_contains_local_get(discriminant, id)
                    && cases.iter().all(|case| {
                        case.test
                            .as_ref()
                            .is_none_or(|expr| !expr_contains_local_get(expr, id))
                            && scan_only_direct_conditions(&case.body, id, guards)
                    })
            }
            Stmt::Labeled { body, .. } => {
                scan_only_direct_conditions(std::slice::from_ref(body.as_ref()), id, guards)
            }
            Stmt::Expr(expr) | Stmt::Throw(expr) | Stmt::Return(Some(expr), _) => {
                !expr_contains_local_get(expr, id)
            }
            Stmt::Let {
                init: Some(expr), ..
            } => !expr_contains_local_get(expr, id),
            Stmt::Return(None, _)
            | Stmt::Let { init: None, .. }
            | Stmt::Break
            | Stmt::Continue
            | Stmt::LabeledBreak(_)
            | Stmt::LabeledContinue(_)
            | Stmt::PreallocateBoxes(_)
            | Stmt::PreallocateTdzBoxes(_)
            | Stmt::ReleaseBoxes(_) => true,
        })
    }

    method
        .params
        .iter()
        .enumerate()
        .find_map(|(param_index, param)| {
            if param.is_rest || param.arguments_object.is_some() || closure_refs.contains(&param.id)
            {
                return None;
            }
            let field_name = param.default.as_ref().and_then(field_default)?;
            let (field_index, field) = class
                .fields
                .iter()
                // Packed slots: private fields are not slots of the class
                // layout (#11791), so they are not counted either.
                .filter(|field| field.key_expr.is_none() && !field.is_private)
                .enumerate()
                .find(|(_, field)| field.decorators.is_empty() && field.name == field_name)?;
            // A private or computed-key entry before it moves it off its packed index (#8969).
            if perry_hir::private_names::unlisted_entry_precedes([class.fields.as_slice()], field) {
                return None;
            }
            let prologue_stmt_index = method
                .body
                .iter()
                .position(|stmt| is_matching_prologue(stmt, param.id, field_name))?;
            let has_real_reassignment = method.body.iter().enumerate().any(|(index, stmt)| {
                index != prologue_stmt_index
                    && crate::collectors::reassigned_locals(std::slice::from_ref(stmt))
                        .contains(&param.id)
            });
            if has_real_reassignment {
                return None;
            }
            let mut guards = 0;
            let uses_are_safe = method.body.iter().enumerate().all(|(index, stmt)| {
                index == prologue_stmt_index
                    || scan_only_direct_conditions(
                        std::slice::from_ref(stmt),
                        param.id,
                        &mut guards,
                    )
            });
            (uses_are_safe && guards > 0).then_some(GuardedFalsyFieldDefaultMethodCandidate {
                param_index,
                prologue_stmt_index,
                field_index,
                body_nodes,
            })
        })
}

/// Whether the current function body can suspend after its entry guard.
/// `walk_expr_children` intentionally does not enter nested closure bodies;
/// those execute under their own entry contracts and must not disqualify the
/// enclosing function.
pub(crate) fn body_contains_await(stmts: &[perry_hir::Stmt]) -> bool {
    fn expr_contains_await(expr: &perry_hir::Expr) -> bool {
        if matches!(expr, perry_hir::Expr::Await(_, _)) {
            return true;
        }
        let mut found = false;
        perry_hir::walker::walk_expr_children(expr, &mut |child| {
            found |= expr_contains_await(child);
        });
        found
    }

    stmts.iter().any(|stmt| match stmt {
        perry_hir::Stmt::Expr(expr) | perry_hir::Stmt::Throw(expr) => expr_contains_await(expr),
        perry_hir::Stmt::Return(Some(expr), _) => expr_contains_await(expr),
        perry_hir::Stmt::Let {
            init: Some(expr), ..
        } => expr_contains_await(expr),
        perry_hir::Stmt::If {
            condition,
            then_branch,
            else_branch,
        } => {
            expr_contains_await(condition)
                || body_contains_await(then_branch)
                || else_branch.as_deref().is_some_and(body_contains_await)
        }
        perry_hir::Stmt::While { condition, body }
        | perry_hir::Stmt::DoWhile { condition, body } => {
            expr_contains_await(condition) || body_contains_await(body)
        }
        perry_hir::Stmt::For {
            init,
            condition,
            update,
            body,
        } => {
            init.as_deref()
                .is_some_and(|stmt| body_contains_await(std::slice::from_ref(stmt)))
                || condition.as_ref().is_some_and(expr_contains_await)
                || update.as_ref().is_some_and(expr_contains_await)
                || body_contains_await(body)
        }
        perry_hir::Stmt::Try {
            body,
            catch,
            finally,
            ..
        } => {
            body_contains_await(body)
                || catch
                    .as_ref()
                    .is_some_and(|catch| body_contains_await(&catch.body))
                || finally.as_deref().is_some_and(body_contains_await)
        }
        perry_hir::Stmt::Switch {
            discriminant,
            cases,
            ..
        } => {
            expr_contains_await(discriminant)
                || cases.iter().any(|case| {
                    case.test.as_ref().is_some_and(expr_contains_await)
                        || body_contains_await(&case.body)
                })
        }
        perry_hir::Stmt::Labeled { body, .. } => {
            body_contains_await(std::slice::from_ref(body.as_ref()))
        }
        _ => false,
    })
}

/// A single-node scalar descriptor whose predicate an existing typed-abi
/// leaf guard already decides exactly. Before #8201, a single-node
/// `js_param_type_guard` call cost ~450 instructions and measured as 16-34%
/// of ALL retired instructions on the
/// tree/tree_wide/interp/iso_miss corpus rows, because every unproven call
/// routes through the public wrapper. The descriptor parse is only a small
/// part of that cost, and LLVM already elides the inline visited array's
/// initialization; the win here comes from avoiding the interpretive call:
///
/// * `OP_NUMBER` (1) = `js_typed_f64_arg_guard` = `is_number || is_int32`
/// * `OP_INT32` (2) — the validator literally calls `js_typed_i32_arg_guard`
/// * `OP_BOOLEAN` (3) = `js_typed_i1_arg_guard` = `TAG_TRUE | TAG_FALSE`
/// * `OP_STRING` (4) = `js_typed_string_arg_guard` = `is_any_string`
///
/// The predicate equivalence is what makes this sound: routing (clone vs
/// generic fallback) is bit-for-bit the decision the validator would have
/// made. Anything structural — unions, objects, arrays, literals — keeps
/// the descriptor call. Layout checked exhaustively so a future format
/// change fails back to the validator instead of misreading bytes.
pub(crate) fn scalar_descriptor_rep(descriptor: &[u8]) -> Option<super::typed_abi::TypedParamRep> {
    use super::typed_abi::TypedParamRep;
    let word = |at: usize| -> Option<u32> {
        Some(u32::from_le_bytes(
            descriptor.get(at..at + 4)?.try_into().ok()?,
        ))
    };
    // magic | root | node_count | offsets (node_count+1) | bodies
    if descriptor.len() != 21
        || word(0)? != MAGIC
        || word(4)? != 0
        || word(8)? != 1
        || word(12)? != 20
        || word(16)? != 21
    {
        return None;
    }
    match descriptor[20] & !OP_TRACK_VISIT {
        1 => Some(TypedParamRep::F64),
        2 => Some(TypedParamRep::I32),
        3 => Some(TypedParamRep::I1),
        4 => Some(TypedParamRep::StringRef),
        _ => None,
    }
}

/// LLVM `c"..."` encoding for a binary descriptor plus its sentinel byte.
pub(crate) fn descriptor_llvm_literal(bytes: &[u8]) -> String {
    let mut out = String::from("c\"");
    for byte in bytes.iter().copied().chain(std::iter::once(0)) {
        if (32..127).contains(&byte) && byte != b'"' && byte != b'\\' {
            out.push(byte as char);
        } else {
            out.push('\\');
            out.push_str(&format!("{byte:02X}"));
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// (#8079) The four ops the leaf guards decide classify; everything
    /// structural, literal, truncated, or foreign stays with the validator.
    /// Built through the real encoder so a layout change flips this red
    /// instead of silently misclassifying.
    #[test]
    fn scalar_descriptor_rep_classifies_exactly_the_leaf_guard_ops() {
        use super::super::typed_abi::TypedParamRep;
        let build = |ty: &Type| {
            descriptor_for_type(
                ty,
                &Default::default(),
                &HashMap::new(),
                &HashMap::new(),
                &HashMap::new(),
            )
            .unwrap()
        };
        assert_eq!(
            scalar_descriptor_rep(&build(&Type::Number)),
            Some(TypedParamRep::F64)
        );
        assert_eq!(
            scalar_descriptor_rep(&build(&Type::Int32)),
            Some(TypedParamRep::I32)
        );
        assert_eq!(
            scalar_descriptor_rep(&build(&Type::Boolean)),
            Some(TypedParamRep::I1)
        );
        assert_eq!(
            scalar_descriptor_rep(&build(&Type::String)),
            Some(TypedParamRep::StringRef)
        );
        assert_eq!(
            scalar_descriptor_rep(&build(&Type::Array(Box::new(Type::Number)))),
            None
        );
        assert_eq!(scalar_descriptor_rep(&build(&Type::Null)), None);
        assert_eq!(scalar_descriptor_rep(&build(&Type::Number)[..20]), None);
        assert_eq!(scalar_descriptor_rep(b"PGT1"), None);
    }

    fn declaration_guard_for(ty: Type, aliases: &crate::TypeAliases) -> Option<SpecParamGuard> {
        let params = [perry_hir::Param {
            byte_offset: 0,
            id: 1,
            name: "value".to_string(),
            ty,
            default: None,
            decorators: Vec::new(),
            is_rest: false,
            optional: false,
            arguments_object: None,
        }];
        declaration_guards(
            1,
            "walk_bound_test",
            &params,
            &[false],
            &[false],
            DeclaredTypes {
                type_aliases: aliases,
                interfaces: &HashMap::new(),
                classes: &HashMap::new(),
                class_ids: &HashMap::new(),
            },
        )
        .into_iter()
        .next()
        .flatten()
    }

    /// #8202: a runtime-sized validation walk cannot amortize against a body
    /// with statically bounded work. Keep bounded structural objects and the
    /// existing loop-consumer case, but decline arrays and recursive graphs
    /// for constant-work helpers such as `peek` and `asNum`.
    #[test]
    fn constant_work_bodies_decline_unbounded_descriptor_walks() {
        let flat = object_alias("Flat", &[("value", Type::Number)]);
        let flat_aliases = crate::TypeAliases::from([flat]);
        assert!(
            declaration_guard_for(Type::Named("Flat".to_string()), &flat_aliases).is_some(),
            "a fixed field walk remains eligible"
        );

        let array = Type::Array(Box::new(Type::Number));
        assert!(declaration_guard_for(array.clone(), &Default::default()).is_none());

        // The refusal is unconditional: array reducers do not amortize validation over their
        // own traversal (the guarded arm loses 4-43%, by MORE the longer the array), and
        // `declaration_guards` takes no body.
        let _ = &array;

        let recursive_aliases = crate::TypeAliases::from([object_alias(
            "Link",
            &[(
                "next",
                Type::Union(vec![Type::Named("Link".to_string()), Type::Null]),
            )],
        )]);
        assert!(
            declaration_guard_for(Type::Named("Link".to_string()), &recursive_aliases).is_none(),
            "a recursive value walk is runtime-sized too"
        );
    }

    fn object_alias(name: &str, fields: &[(&str, Type)]) -> (String, Type) {
        let mut properties = HashMap::new();
        for (field, ty) in fields {
            properties.insert(
                (*field).to_string(),
                perry_hir::types::PropertyInfo {
                    ty: ty.clone(),
                    optional: false,
                    readonly: false,
                },
            );
        }
        (
            name.to_string(),
            Type::Object(perry_hir::types::ObjectType {
                name: Some(name.to_string()),
                properties,
                property_order: Some(fields.iter().map(|(f, _)| (*f).to_string()).collect()),
                index_signature: None,
            }),
        )
    }

    fn tracked_ops(descriptor: &[u8]) -> Vec<u8> {
        let word = |at: usize| u32::from_le_bytes(descriptor[at..at + 4].try_into().unwrap());
        let node_count = word(8) as usize;
        (0..node_count)
            .map(|id| descriptor[word(12 + id * 4) as usize])
            .filter(|op| op & OP_TRACK_VISIT != 0)
            .map(|op| op & !OP_TRACK_VISIT)
            .collect()
    }

    /// (#8202) The shape that pays for guards in practice — `peek(p: Parser)`,
    /// whose `toks: Token[]` walk touches every element on every call — is a
    /// tree, so no visit is worth recording. Nothing may carry the bit.
    #[test]
    fn a_tree_shaped_descriptor_records_no_visits() {
        let aliases = crate::TypeAliases::from([
            object_alias("Token", &[("kind", Type::String), ("text", Type::String)]),
            object_alias(
                "Parser",
                &[
                    (
                        "toks",
                        Type::Array(Box::new(Type::Named("Token".to_string()))),
                    ),
                    ("pos", Type::Number),
                ],
            ),
        ]);
        let descriptor = descriptor_for_type(
            &Type::Named("Parser".to_string()),
            &aliases,
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
        )
        .unwrap();
        assert_eq!(tracked_ops(&descriptor), Vec::<u8>::new());
    }

    /// A value cycle can only walk forever through a node that reaches itself,
    /// so the container on the cycle MUST carry the bit — the validator's only
    /// termination argument for `env.parent === env` rests on it.
    #[test]
    fn a_container_on_a_cycle_records_its_visits() {
        let aliases = crate::TypeAliases::from([object_alias(
            "Env",
            &[(
                "parent",
                Type::Union(vec![Type::Named("Env".to_string()), Type::Null]),
            )],
        )]);
        let descriptor = descriptor_for_type(
            &Type::Named("Env".to_string()),
            &aliases,
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
        )
        .unwrap();
        assert_eq!(tracked_ops(&descriptor), vec![11]);
    }

    /// A node two fields share can be entered twice with the SAME address, so
    /// it memoizes; dropping that would make a deep shared graph re-walk
    /// exponentially. Its own children stay untracked — the memo at the
    /// convergence point already holds their entry count at one.
    #[test]
    fn a_shared_container_records_its_visits() {
        let aliases = crate::TypeAliases::from([
            object_alias("Leaf", &[("v", Type::Number)]),
            object_alias(
                "Pair",
                &[
                    ("a", Type::Named("Leaf".to_string())),
                    ("b", Type::Named("Leaf".to_string())),
                ],
            ),
        ]);
        let descriptor = descriptor_for_type(
            &Type::Named("Pair".to_string()),
            &aliases,
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
        )
        .unwrap();
        assert_eq!(tracked_ops(&descriptor), vec![11]);
    }

    #[test]
    fn recursive_alias_serializes_as_a_finite_graph() {
        let mut props = HashMap::new();
        props.insert(
            "next".to_string(),
            perry_hir::types::PropertyInfo {
                ty: Type::Union(vec![Type::Named("Node".to_string()), Type::Null]),
                optional: false,
                readonly: false,
            },
        );
        let aliases = crate::TypeAliases::from([(
            "Node".to_string(),
            Type::Object(perry_hir::types::ObjectType {
                name: Some("Node".to_string()),
                properties: props,
                property_order: Some(vec!["next".to_string()]),
                index_signature: None,
            }),
        )]);
        let descriptor = descriptor_for_type(
            &Type::Named("Node".to_string()),
            &aliases,
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
        )
        .unwrap();
        assert_eq!(
            u32::from_le_bytes(descriptor[0..4].try_into().unwrap()),
            MAGIC
        );
        assert!(
            descriptor.len() < 128,
            "recursive graph unexpectedly expanded"
        );
        assert!(
            descriptor.contains(&14),
            "recursive aliases must close with a finite graph edge"
        );
    }

    #[test]
    fn suspension_scan_stays_in_the_current_function_body() {
        let direct = vec![perry_hir::Stmt::Return(
            Some(perry_hir::Expr::Await(
                Box::new(perry_hir::Expr::Undefined),
                0,
            )),
            0,
        )];
        assert!(body_contains_await(&direct));

        let nested = vec![perry_hir::Stmt::Expr(perry_hir::Expr::Closure {
            type_params: Vec::new(),
            byte_offset: 0,
            func_id: 9,
            params: Vec::new(),
            return_type: Type::Void,
            body: direct,
            captures: Vec::new(),
            mutable_captures: Vec::new(),
            captures_this: false,
            captures_new_target: false,
            construct_only: false,
            enclosing_class: None,
            is_async: true,
            is_generator: false,
            is_arrow: true,
            is_strict: true,
        })];
        assert!(!body_contains_await(&nested));
    }

    fn class(
        id: u32,
        name: &str,
        extends: Option<&str>,
        fields: Vec<(&str, Type)>,
    ) -> perry_hir::Class {
        perry_hir::Class {
            id,
            name: name.to_string(),
            type_params: Vec::new(),
            extends: None,
            extends_name: extends.map(str::to_string),
            native_extends: None,
            extends_expr: None,
            heritage_lexically_shadowed: false,
            fields: fields
                .into_iter()
                .map(|(field, ty)| perry_hir::ClassField {
                    byte_offset: 0,
                    origin: perry_hir::ClassFieldOrigin::Definition,
                    name: field.to_string(),
                    key_expr: None,
                    ty,
                    init: None,
                    is_private: false,
                    is_readonly: false,
                    decorators: Vec::new(),
                })
                .collect(),
            constructor: None,
            methods: Vec::new(),
            getters: Vec::new(),
            setters: Vec::new(),
            static_accessor_names: Vec::new(),
            static_accessor_fn_ids: Vec::new(),
            static_fields: Vec::new(),
            static_methods: Vec::new(),
            computed_members: Vec::new(),
            decorators: Vec::new(),
            is_exported: false,
            is_nested: false,
            decl_stmt: None,
            alloc_width_hint: 0,
            specialized_from: None,
            aliases: Vec::new(),
        }
    }

    fn class_descriptor(root: &str, classes: &[perry_hir::Class]) -> Option<Vec<u8>> {
        let table: HashMap<String, &perry_hir::Class> =
            classes.iter().map(|c| (c.name.clone(), c)).collect();
        let ids: HashMap<String, u32> = classes.iter().map(|c| (c.name.clone(), c.id)).collect();
        descriptor_for_type(
            &Type::Named(root.to_string()),
            &Default::default(),
            &HashMap::new(),
            &table,
            &ids,
        )
    }

    /// #8099: a class parameter carries BOTH halves — the non-zero class id
    /// that `param_type_guard.rs`'s shape ancestry branch consumes (its
    /// only caller; codegen emitted a literal 0 there until this landed), and
    /// the declared field types, which are the half that actually buys a
    /// lowering. Identity alone was measured and reverted: the clone came out
    /// structurally identical to the `$generic` sibling it routed around.
    #[test]
    fn a_class_descriptor_carries_its_class_id_and_its_declared_fields() {
        let descriptor = class_descriptor(
            "Label",
            &[class(
                7,
                "Label",
                None,
                vec![("label", Type::String), ("count", Type::Number)],
            )],
        )
        .expect("a plain class is guardable");
        // OP_OBJECT is opcode 11, then class_id: u32, then field_count: u32.
        let object = descriptor
            .windows(9)
            .find(|window| window[0] == 11)
            .expect("an object node");
        assert_eq!(
            u32::from_le_bytes(object[1..5].try_into().unwrap()),
            7,
            "the class id must reach the descriptor, or the runtime's identity \
             check stays dead: {descriptor:?}"
        );
        assert_eq!(
            u32::from_le_bytes(object[5..9].try_into().unwrap()),
            2,
            "both declared fields must be validated: {descriptor:?}"
        );
        assert!(
            descriptor.windows(5).any(|w| w == b"label"),
            "field names are validated by name against `keys_array`: {descriptor:?}"
        );
    }

    /// A chain whose every field is declared `number` needs no walk: the
    /// shape's `F64` lanes over the chain's slots state "this slot holds a
    /// plain double" for all of them at once, which is exactly what walking
    /// them by name would establish. Measured at ~326 instructions per field
    /// walked.
    #[test]
    fn an_all_number_class_is_proved_nominally_without_a_field_walk() {
        let descriptor = class_descriptor(
            "Vec3",
            &[class(
                21,
                "Vec3",
                None,
                vec![
                    ("x", Type::Number),
                    ("y", Type::Number),
                    ("z", Type::Number),
                ],
            )],
        )
        .expect("a plain numeric class is guardable");
        let nominal = descriptor
            .windows(9)
            .find(|window| window[0] == 17)
            .unwrap_or_else(|| panic!("an OP_CLASS_NOMINAL node: {descriptor:?}"));
        assert_eq!(
            u32::from_le_bytes(nominal[1..5].try_into().unwrap()),
            21,
            "the class id is the identity half of the proof: {descriptor:?}"
        );
        assert_eq!(
            u32::from_le_bytes(nominal[5..9].try_into().unwrap()),
            3,
            "the field count is the value half: the runtime checks an `F64` \
             lane on each of these slots: {descriptor:?}"
        );
        assert!(
            !descriptor.windows(1).any(|window| window[0] == 11),
            "a nominal class must not also emit the OP_OBJECT walk it \
             replaces: {descriptor:?}"
        );
        assert!(
            !descriptor.windows(1).any(|window| window[0] == b'x'),
            "no field name should be serialized at all: {descriptor:?}"
        );
    }

    /// The intact bit is a raw-f64 claim. It says a `string` field's slot is in
    /// the POINTER mask, which is not "it holds a string" — and a clone that
    /// inlines `s.length` trusts exactly that. One non-numeric field therefore
    /// puts the whole chain back on the by-name walk.
    #[test]
    fn one_non_numeric_field_keeps_the_whole_chain_on_the_by_name_walk() {
        for (label, ty) in [
            ("string", Type::String),
            ("boolean", Type::Boolean),
            ("class-typed", Type::Named("Vec3".to_string())),
        ] {
            let descriptor = class_descriptor(
                "Mixed",
                &[
                    class(22, "Vec3", None, vec![("x", Type::Number)]),
                    class(
                        23,
                        "Mixed",
                        None,
                        vec![("n", Type::Number), ("other", ty.clone())],
                    ),
                ],
            )
            .unwrap_or_else(|| panic!("{label}: descriptor"));
            assert!(
                descriptor.windows(1).any(|window| window[0] == 11),
                "{label}: a non-numeric field must keep OP_OBJECT: {descriptor:?}"
            );
            assert!(
                !descriptor.windows(5).any(|window| window[0] == 17
                    && window.len() == 5
                    && u32::from_le_bytes(window[1..5].try_into().unwrap()) == 23),
                "{label}: must not claim the chain nominally: {descriptor:?}"
            );
        }
    }

    /// Inherited fields are part of the instance, so the numeric verdict is a
    /// property of the whole chain — a numeric leaf under a string parent is
    /// NOT nominal.
    #[test]
    fn the_nominal_verdict_is_taken_over_the_whole_inheritance_chain() {
        let all_numeric = class_descriptor(
            "NumLeaf",
            &[
                class(24, "NumBase", None, vec![("b", Type::Number)]),
                class(25, "NumLeaf", Some("NumBase"), vec![("l", Type::Number)]),
            ],
        )
        .expect("descriptor");
        assert!(
            all_numeric.windows(1).any(|window| window[0] == 17),
            "an all-numeric chain is nominal: {all_numeric:?}"
        );
        let string_parent = class_descriptor(
            "StrLeaf",
            &[
                class(26, "StrBase", None, vec![("b", Type::String)]),
                class(27, "StrLeaf", Some("StrBase"), vec![("l", Type::Number)]),
            ],
        )
        .expect("descriptor");
        assert!(
            string_parent.windows(1).any(|window| window[0] == 11),
            "a string field ANYWHERE on the chain keeps the walk: \
             {string_parent:?}"
        );
    }

    /// A fieldless class has no value fact to carry, so requiring the intact
    /// bit could only reject receivers the by-name walk accepts. Excluded
    /// deliberately — this asserts the exclusion rather than leaving it to
    /// chance.
    #[test]
    fn a_fieldless_class_keeps_its_plain_identity_node() {
        let descriptor = class_descriptor("Marker", &[class(28, "Marker", None, Vec::new())])
            .expect("descriptor");
        assert!(
            descriptor.windows(1).any(|window| window[0] == 11),
            "a fieldless class stays on OP_OBJECT: {descriptor:?}"
        );
        assert!(
            !descriptor.windows(1).any(|window| window[0] == 17),
            "and must not demand an intact bit it has no fields to justify: \
             {descriptor:?}"
        );
    }

    /// Inherited fields belong to the instance, so a proof that names only the
    /// leaf's own fields would license a parent field's declared type without
    /// having validated it.
    #[test]
    fn a_subclass_descriptor_validates_the_whole_inheritance_chain() {
        let descriptor = class_descriptor(
            "Derived",
            &[
                class(3, "Base", None, vec![("base", Type::String)]),
                class(4, "Derived", Some("Base"), vec![("own", Type::Number)]),
            ],
        )
        .expect("a subclass with a resolvable base is guardable");
        let object = descriptor
            .windows(9)
            .find(|window| window[0] == 11)
            .expect("an object node");
        assert_eq!(u32::from_le_bytes(object[1..5].try_into().unwrap()), 4);
        assert_eq!(
            u32::from_le_bytes(object[5..9].try_into().unwrap()),
            2,
            "the inherited field must be validated too: {descriptor:?}"
        );
    }

    /// A base HIR cannot see means the declared field set is not the whole
    /// truth about the instance, so the parameter stays generic.
    #[test]
    fn a_class_whose_base_is_unresolvable_stays_generic() {
        assert!(
            class_descriptor(
                "Orphan",
                &[class(
                    5,
                    "Orphan",
                    Some("SomeImportedThing"),
                    vec![("x", Type::Number)]
                )],
            )
            .is_none(),
            "an unresolvable parent must refuse the descriptor"
        );
    }

    /// An accessor that shares a field's name owns that property for normal JS
    /// semantics, so validating it as a data field would license a read that
    /// runs user code.
    #[test]
    fn a_class_with_an_accessor_shadowing_a_field_stays_generic() {
        let mut shadowed = class(6, "Shadowed", None, vec![("value", Type::Number)]);
        shadowed.getters.push((
            "value".to_string(),
            perry_hir::Function {
                byte_offset: 0,
                id: 60,
                name: "get_value".to_string(),
                type_params: Vec::new(),
                params: Vec::new(),
                return_type: Type::Number,
                body: Vec::new(),
                is_async: false,
                is_generator: false,
                is_strict: false,
                is_exported: false,
                captures: Vec::new(),
                decorators: Vec::new(),
                was_plain_async: false,
                was_unrolled: false,
                construct_only: false,
            },
        ));
        assert!(
            class_descriptor("Shadowed", &[shadowed]).is_none(),
            "an accessor shadowing a declared field must refuse the descriptor"
        );
    }

    /// A generic class's fields are still `T`, so nothing about them is
    /// validatable until monomorphization has substituted them.
    #[test]
    fn a_generic_class_stays_generic() {
        let mut generic = class(8, "Holder", None, vec![("item", Type::Number)]);
        generic.type_params.push(perry_hir::types::TypeParam {
            name: "T".to_string(),
            constraint: None,
            default: None,
        });
        assert!(
            class_descriptor("Holder", &[generic]).is_none(),
            "an unsubstituted generic class must refuse the descriptor"
        );
    }

    #[test]
    fn collection_generics_serialize_their_complete_element_types() {
        let descriptor = descriptor_for_type(
            &Type::Generic {
                base: "Map".to_string(),
                type_args: vec![Type::String, Type::Number],
            },
            &Default::default(),
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
        )
        .unwrap();
        assert!(descriptor.contains(&15));

        let descriptor = descriptor_for_type(
            &Type::Generic {
                base: "Set".to_string(),
                type_args: vec![Type::Boolean],
            },
            &Default::default(),
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
        )
        .unwrap();
        assert!(descriptor.contains(&16));
    }
}

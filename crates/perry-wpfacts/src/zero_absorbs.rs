//! VFZERO1: the absorb claims of the zero-sign solve at their source
//! operations, for the check-mode witness (`Model::zs_absorbs`).
//!
//! A tolerated node (`zero_sign`: it may be `-0`, no use observes the sign)
//! is safe to narrow only because each pass-through integer rule over it
//! that absorbed its zero sign has a result that is never `-0`, for every
//! value of the operands, the tolerated `-0` included. That is a claim about
//! the result of one source operation. For `+`, `-` and `*` (a HIR `Binary`
//! with its byte offset) codegen re-evaluates the operation with the
//! tolerated operand's zero taken as `-0` and tests the result's bits
//! (`verify_facts::zero_sign::absorb`): a `-0` there is a false proof
//! (exit 86). Under `PERRY_FACTS_SABOTAGE=zerosign-top` a ⊤ product absorbs,
//! which this witness catches at `x * 0.5`.
//!
//! A site is keyed `(byte offset, operator, nest)`: `nest` counts the
//! directly left-nested `Binary`s that start at the same offset (`a * b * c`),
//! computed the same way by codegen (`nest`). A side of a site is flagged
//! when its operand is an absorb claim into the result in the body and in
//! every summarized instance copy whose operand may be zero (the witness
//! substitutes `-0` only for a zero); sites sharing a key must all flag it.
//!
//! Exported in check mode only (`FactsConfig::verify_facts`): nothing else
//! reads it, so a normal build's facts do not change.
use crate::bindings::ModuleBindings;
use crate::r#gen::Gen;
use crate::model::{NO_NODE, NodeId};
use perry_hir::{BinaryOp, Expr};

/// One `+`, `-` or `*` operation: its operand and result nodes.
pub(crate) struct BinarySite {
    pub module: u32,
    pub key: (u32, u8, u8),
    pub l: NodeId,
    pub r: NodeId,
    pub out: NodeId,
}

/// The operator code of the key (`+` 0, `-` 1, `*` 2); `None` for an
/// operator without a pass-through rule.
pub fn op_code(op: BinaryOp) -> Option<u8> {
    match op {
        BinaryOp::Add => Some(0),
        BinaryOp::Sub => Some(1),
        BinaryOp::Mul => Some(2),
        _ => None,
    }
}

/// The directly left-nested `Binary`s of `e` with its byte offset.
pub fn nest(e: &Expr) -> u8 {
    let mut k = 0u8;
    let mut cur = e;
    while let Expr::Binary {
        left, byte_offset, ..
    } = cur
    {
        match left.as_ref() {
            Expr::Binary { byte_offset: o, .. } if o == byte_offset => {
                k = k.saturating_add(1);
                cur = left;
            }
            _ => break,
        }
    }
    k
}

/// The key of `e`, a `Binary` with a pass-through operator and an offset.
pub fn key(e: &Expr) -> Option<(u32, u8, u8)> {
    let Expr::Binary {
        op, byte_offset, ..
    } = e
    else {
        return None;
    };
    if *byte_offset == 0 {
        return None;
    }
    Some((*byte_offset, op_code(*op)?, nest(e)))
}

/// Module and key of an operator site.
type SiteKey = (u32, (u32, u8, u8));

/// Fill `ModuleBindings::zero_absorbs` (module docs). Returns the number of
/// absorb claims on a recorded site and the number of flagged site sides.
pub(crate) fn collect(g: &Gen<'_>, bindings: &mut [ModuleBindings]) -> (u32, u32) {
    let m = &g.m;
    if m.aborted || !m.zs_record || m.zs_absorbs.is_empty() {
        return (0, 0);
    }
    let mut insts: Vec<std::collections::HashMap<NodeId, NodeId>> = Vec::new();
    for inst in 0..m.sum.insts.len() as u32 {
        let mut map = std::collections::HashMap::new();
        m.inst_copies(inst, |orig, copy| {
            if orig != NO_NODE {
                map.insert(orig, copy);
            }
        });
        if !map.is_empty() {
            insts.push(map);
        }
    }
    let claim = |a: NodeId, out: NodeId| m.zs_absorbs.contains(&(a, out));
    // PERRY_FACTS_ZERO_ABSORB_WHY=1: each site side with a claim, its pairs.
    let trace = std::env::var_os("PERRY_FACTS_ZERO_ABSORB_WHY").is_some();
    let mut on_sites = 0u32;
    // (module, key) -> side mask, AND over copies and over sites.
    // (module, key) -> (sides every site allows, sides some site claims).
    let mut sites: std::collections::BTreeMap<SiteKey, (u8, u8)> = Default::default();
    for s in &g.binary_sites {
        let mut mask = 0u8;
        // Sides whose operand is never zero here: no constraint.
        let mut free = 0u8;
        for (bit, a) in [(1u8, s.l), (2u8, s.r)] {
            // The body's pair and each instance's copy of it. The witness
            // takes a zero operand as `-0`, so it needs the claim from every
            // copy whose operand may be zero; a copy whose operand is never
            // zero (`[-2, -2]` in a call with that argument), or holds no
            // value, never reaches the substitution.
            let mut pairs = vec![(a, s.out)];
            for map in &insts {
                if let (Some(&ca), Some(&co)) = (map.get(&a), map.get(&s.out)) {
                    pairs.push((ca, co));
                }
            }
            pairs.retain(|&(x, _)| {
                x != NO_NODE && {
                    let r = m.nodes[x as usize].range();
                    !r.is_empty() && r.has_zero()
                }
            });
            let claims = pairs.iter().filter(|&&(x, o)| claim(x, o)).count();
            if trace && claims > 0 {
                let each: Vec<String> = pairs
                    .iter()
                    .map(|&(x, o)| {
                        let (nx, no) = (&m.nodes[x as usize], &m.nodes[o as usize]);
                        format!(
                            "n{x}->n{o} claim={} tol={} x=[{},{}]top={} out=[{},{}]top={}",
                            claim(x, o) as u8,
                            nx.zs_tol() as u8,
                            { nx.range().lo },
                            { nx.range().hi },
                            nx.range().is_top() as u8,
                            { no.range().lo },
                            { no.range().hi },
                            no.range().is_top() as u8
                        )
                    })
                    .collect();
                eprintln!(
                    "ZEROABSORB module={} key={:?} side={bit} {}",
                    s.module,
                    s.key,
                    each.join(" ")
                );
            }
            on_sites += claims as u32;
            if pairs.is_empty() {
                free |= bit;
            } else if claims == pairs.len() {
                mask |= bit;
            }
        }
        if trace && mask != 0 {
            eprintln!("ZEROABSORB module={} key={:?} mask={mask}", s.module, s.key);
        }
        let e = sites.entry((s.module, s.key)).or_insert((3, 0));
        e.0 &= mask | free;
        e.1 |= mask;
    }
    let mut flagged = 0u32;
    for ((mi, (offset, op, nest)), (allowed, claimed)) in sites {
        let mask = allowed & claimed;
        if mask == 0 {
            continue;
        }
        if let Some(mb) = bindings.get_mut(mi as usize) {
            flagged += mask.count_ones();
            mb.zero_absorbs.push((offset, op, nest, mask));
        }
    }
    (on_sites, flagged)
}

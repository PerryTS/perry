//! The calls a dispatch on the receiver's class alone may answer.

use super::absence::instance_absent;
use super::{lookup_holders, TemplateFacts};
use crate::model::*;
use crate::pts::FxHashMap;
use crate::r#gen::Gen;

/// Does every receiver of a call of `key` resolve it to the one method its class
/// or an ancestor declares under that name (`SiteFacts::closed_methods`)?
///
/// The second answer is that resolution per receiver class
/// (`SiteFacts::class_targets`): each receiver object's class id with the
/// holder class and the body it reaches, sorted by receiver class. It is empty
/// unless the site is closed, every receiver is a class instance and no class
/// id reaches two bodies: a dispatch on the class id then names the body.
///
/// The third answer (R-ABSENT-ARM, `SiteFacts::class_absent`) is the receiver
/// classes whose instances never have the key, own or inherited
/// (`instance_absent`): [[Get]] gives `undefined` there (ECMA-262 10.1.8.1)
/// and the call throws a TypeError once its arguments ran (13.3.6.2). An
/// absent class is one the program declares, never an object literal's shape. Such a
/// site is not closed; it has targets only when every other receiver object is
/// a class instance with a target, at least one is, and no class id is both.
pub(super) fn closed_methods(
    g: &Gen<'_>,
    by_id: &FxHashMap<TmplId, &TemplateFacts>,
    toks: &[Tok],
    key: &str,
    a: Atom,
) -> (bool, Vec<ClassTarget>, Vec<u32>) {
    let m = &g.m;
    let declared = |holder: Tok, f: FnIdx| {
        let (TokKind::Proto(tm), fi) = (&m.toks[holder as usize], &m.funcs[f as usize]) else {
            return false;
        };
        let TmplKind::Class { module, name, .. } = &m.tmpls[*tm as usize].kind else {
            return false;
        };
        fi.module == *module
            && g.modules[*module as usize]
                .1
                .classes
                .iter()
                .find(|c| c.name == *name)
                .and_then(|c| c.methods.iter().rev().find(|x| x.name == key))
                .is_some_and(|x| x.id == fi.func_id)
    };
    let class_of = |tm: TmplId| match &m.tmpls[tm as usize].kind {
        TmplKind::Class { class_id, .. } => Some(*class_id),
        _ => None,
    };
    let mut targets: Vec<ClassTarget> = Vec::new();
    let mut absent: Vec<u32> = Vec::new();
    let mut every_class = true;
    let mut objects = toks
        .iter()
        .copied()
        .filter(|&t| !m.closed_marker(t))
        .peekable();
    let decided = objects.peek().is_some()
        && objects.all(|t| {
            let TokKind::Obj(tm, _) = &m.toks[t as usize] else {
                return false;
            };
            let Some(tf) = by_id.get(tm) else {
                return false;
            };
            let Ok(holders) = lookup_holders(m, tf, t, key, a) else {
                // An object literal's shape class does not count: such an
                // object loses the class id when its shape changes (a
                // delete), so a dispatch on the id would miss it.
                let class = match &m.tmpls[*tm as usize].kind {
                    TmplKind::Class { class_id, name, .. } if !name.starts_with("__AnonShape_") => {
                        *class_id
                    }
                    _ => return false,
                };
                absent.push(class);
                // Negative control (`PERRY_FACTS_SABOTAGE=classabsent`): a
                // class that may gain the key counts as one that lacks it.
                return instance_absent(m, tf, t, key, a)
                    || crate::provenance::env("PERRY_FACTS_SABOTAGE").as_deref()
                        == Some("classabsent");
            };
            let [(holder, n)] = holders[..] else {
                return false;
            };
            let node = &m.nodes[n as usize];
            let f = match node.pts.to_sorted()[..] {
                [v] if node.prim == 0 => match m.toks[v as usize] {
                    TokKind::Func(f, _) if declared(holder, f) => f,
                    _ => return false,
                },
                _ => return false,
            };
            let TokKind::Proto(hm) = &m.toks[holder as usize] else {
                return false;
            };
            match (class_of(*tm), class_of(*hm)) {
                (Some(class), Some(holder)) => {
                    let fi = &m.funcs[f as usize];
                    targets.push(ClassTarget {
                        class,
                        module: fi.module,
                        holder,
                        function: fi.func_id,
                    });
                }
                _ => every_class = false,
            }
            true
        });
    targets.sort_unstable();
    targets.dedup();
    // One class id, one body: two templates of one class id (a class
    // expression evaluated twice) reaching different bodies, or a body and
    // none, leave it out.
    absent.sort_unstable();
    absent.dedup();
    if !decided
        || !every_class
        || targets.windows(2).any(|w| w[0].class == w[1].class)
        || targets
            .iter()
            .any(|t| absent.binary_search(&t.class).is_ok())
    {
        targets.clear();
    }
    let closed = decided && absent.is_empty();
    if targets.is_empty() {
        absent.clear();
    }
    (closed, targets, absent)
}

/// One receiver class of a closed method call and the body it reaches: the
/// holder class (the receiver's own class or an ancestor) declares `function`
/// (a HIR function id of `module`) under the key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ClassTarget {
    pub class: u32,
    pub module: u32,
    pub holder: u32,
    pub function: u32,
}

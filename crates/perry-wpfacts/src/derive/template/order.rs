use super::*;

/// RPG1b: per key of template `tm` (`keys`, birth keys first): is it a
/// declared key every add of which runs before any later key can be
/// present? A declared key is born absent (its birth store writes the hole)
/// and added by its post writers only. It is then in enumeration order (the
/// runtime fills its slot in place, `fill_out_of_order`) when every
/// post writer of it runs before every writer of every later key
/// ([`ordered_writer`], [`evaluated_before`]).
///
/// The runtime may run a CommonJS body again (`reload`), also while an
/// earlier run is active, so its stores have an order within one run only
/// (R-RUN-OWN). There every writer of every later key must stand in the same
/// body, and it and the add must store into objects born in the run
/// ([`run_own`]): then no other run writes a later key on the object. A
/// writer of the module's own evaluation needs no such test: every run of
/// another module's body starts after that evaluation is complete.
///
/// A later key that construction
/// defines or that an unordered writer adds is present at no order this
/// knows. A private field is a birth key at its declaration (#8969) that
/// construction defines (its definition is a birth store of a key that is
/// not declared), so it is such a key: never in order by this rule, and it
/// ends the pass for every earlier key. The caller has checked that no
/// computed key is written.
///
/// One pass from the last key: the later keys' writers are summarized as
/// the once bodies that hold them (the first site of each) and their
/// modules.
pub(in crate::derive) fn ordered_declared_adds(
    m: &mut Model,
    tm: TmplId,
    keys: &[Atom],
) -> Vec<bool> {
    let mut out = vec![false; keys.len()];
    let tpl = &m.tmpls[tm as usize];
    let birth_len = tpl.birth_keys.len();
    let declared: crate::pts::FxHashSet<Atom> = tpl.declared.iter().copied().collect();
    let empty = FieldWriters::default();
    // The later keys' writers: per once body, its module, its first site and
    // whether all of them are run-own; the modules holding them, with how
    // many bodies each.
    let mut later_fns: FxHashMap<FnIdx, (u32, SiteId, bool)> = FxHashMap::default();
    let mut later_mods: FxHashMap<u32, u32> = FxHashMap::default();
    let mut firsts: Vec<(Writer, SiteId)> = Vec::new();
    let sabotage = m.run_own_sabotage;
    for i in (0..keys.len()).rev() {
        let a = keys[i];
        let w = m.writers.get(&(tm, a)).unwrap_or(&empty).clone();
        firsts.clear();
        let mut own_ordered = true;
        for &s in &w.post {
            match ordered_writer(m, s) {
                Some(w) if !w.in_loop => firsts.push((w, s)),
                _ => own_ordered = false,
            }
        }
        if i < birth_len && declared.contains(&a) && own_ordered {
            out[i] = firsts.iter().all(|&(w1, s1)| {
                let (f1, m1) = (w1.func, w1.module);
                let own_body = match later_fns.get(&f1) {
                    Some(&(_, min, _)) => min > s1 && later_mods.get(&m1) == Some(&1),
                    None => !later_mods.contains_key(&m1),
                };
                if w1.reload && sabotage != RunOwnSabotage::Other {
                    let (alone, all_own) = match later_fns.get(&f1) {
                        Some(&(_, _, own)) => (later_fns.len() == 1, own),
                        None => (later_fns.is_empty(), true),
                    };
                    let first = sabotage == RunOwnSabotage::First;
                    return own_body && run_own(m, s1) && (first || alone && all_own);
                }
                own_body
                    && later_mods
                        .keys()
                        .filter(|&&md| md != m1)
                        .all(|&md| evaluated_before(m, m1, md))
            });
        }
        // Key `i` joins the later keys: unless construction defines it (a
        // non-hole birth store, a private field among them), or a
        // constructor body adds it.
        let hole_births = w
            .ctor
            .iter()
            .all(|&s| m.stores[s as usize].birth && declared.contains(&a));
        if !hole_births {
            break;
        }
        for &s in &w.post {
            let Some(w) = ordered_writer(m, s) else {
                return out;
            };
            let own = !w.reload || run_own(m, s);
            match later_fns.get_mut(&w.func) {
                Some((_, min, all)) => {
                    *min = (*min).min(s);
                    *all &= own;
                }
                None => {
                    later_fns.insert(w.func, (w.module, s, own));
                    *later_mods.entry(w.module).or_default() += 1;
                }
            }
        }
    }
    out
}

/// Where an ordered writer runs: its function, which runs at most once per
/// evaluation of a module and only while it evaluates (`Model::once_fns`),
/// that module, whether it is inside a loop of the function
/// (`StoreSite::in_loop`), and whether the runtime's path registry may
/// evaluate the body again.
#[derive(Clone, Copy)]
struct Writer {
    func: FnIdx,
    module: u32,
    in_loop: bool,
    reload: bool,
}

fn ordered_writer(m: &Model, s: SiteId) -> Option<Writer> {
    let st = m.stores.get(s as usize)?;
    let in_loop = st.in_loop?;
    let &(module, reload) = m.once_fns.get(&st.func)?;
    Some(Writer {
        func: st.func,
        module,
        in_loop,
        reload: reload && m.run_own_sabotage != RunOwnSabotage::Once,
    })
}

/// R-RUN-OWN: store `s` writes only objects born in the run of its body that
/// stores (`gen::run_own`). For the value of a literal's key (`R.k`), the
/// key has no writer after the birth: no named store, no store under a key
/// that may be it, no accessor, and no code outside the model that may write
/// the literal or change its layout.
fn run_own(m: &Model, s: SiteId) -> bool {
    match m.stores[s as usize].run_own {
        RunOwn::No => false,
        RunOwn::Run => true,
        RunOwn::Kept(..) if m.run_own_sabotage == RunOwnSabotage::Record => true,
        RunOwn::Kept(tm, k) => {
            m.writers.get(&(tm, k)).is_none_or(|w| w.post.is_empty())
                && m.any_writers.get(&tm).is_none_or(|w| {
                    w.post
                        .iter()
                        .all(|&(w, key)| !m.any_store_may_name(tm, w, key, k))
                })
                && m.tmpl_toks(tm).iter().all(|t| {
                    !m.hard.contains_key(t)
                        && m.writer_escape_why(*t).is_none()
                        && !m.accessor_keys.contains_key(t)
                })
        }
    }
}

/// Module `a`'s evaluation completes before module `b`'s starts: `b`
/// reaches `a` through static evaluation dependencies (`Model::eval_deps`)
/// and `a` does not reach `b` (in a cycle the order is the walk's). Each
/// module's reach is computed once, when first asked (`Model::eval_reach`).
fn evaluated_before(m: &mut Model, a: u32, b: u32) -> bool {
    a != b && module_reaches(m, b, a) && !module_reaches(m, a, b)
}

fn module_reaches(m: &mut Model, from: u32, to: u32) -> bool {
    if !m.eval_reach.contains_key(&from) {
        let n = m.eval_deps.len();
        let mut bits = vec![0u64; n.div_ceil(64)];
        let mut work = vec![from];
        while let Some(x) = work.pop() {
            for &d in m
                .eval_deps
                .get(x as usize)
                .map_or(&[][..], |v| v.as_slice())
            {
                let (w, b) = (d as usize / 64, 1u64 << (d % 64));
                if bits[w] & b == 0 {
                    bits[w] |= b;
                    work.push(d);
                }
            }
        }
        m.eval_reach.insert(from, bits);
    }
    m.eval_reach[&from]
        .get(to as usize / 64)
        .is_some_and(|w| w & (1u64 << (to % 64)) != 0)
}

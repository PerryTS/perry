//! The parameter choice of rule R-KEY-RESULT.

use super::*;

/// Rule R-KEY-RESULT: the first parameter whose value reaches the result
/// through copies, gates of tests (`Cons::Guard`) and at least one sum
/// (`return sub + "_" + name`): the text the function returns names the
/// argument's. The filters that hand a value on minus `undefined` or `null`
/// (`Cons::NotUndefined`, `NotNullish`, `NotNull`) are copies here: a
/// parameter with a default value reaches the body through the first
/// (8.6.3), `name ?? d` through the second.
///
/// ECMA-262 10.2.11 FunctionDeclarationInstantiation binds the parameter to
/// the call's own argument, so a run per value of it is exact for any
/// function, also one that writes the parameter: the run then holds what
/// is written beside its constant. Which functions run so is a matter of
/// cost alone; no name and no use of the result decides. A hidden capture
/// parameter is none the call passes.
pub(super) fn ret_sum_param(s: &Summary, f: &FuncInfo, sabotage: RetKeySabotage) -> Option<u32> {
    let passed = f.params.len().saturating_sub(f.captures.len());
    let own = |j: usize| {
        let p = s.params[j];
        j < passed
            && is_slot(p)
            && ![s.ret, s.this, s.rest].contains(&p)
            && s.params.iter().filter(|&&q| q == p).count() == 1
    };
    let summed = |j: usize| {
        let mut seen = vec![s.params[j]];
        let mut sum = false;
        let mut i = 0;
        while i < seen.len() {
            let x = seen[i];
            i += 1;
            let copies = s.edges.iter().filter(|e| e.0 == x).map(|e| e.1);
            let rules = s.cons.iter().filter_map(|(h, c)| match c {
                Cons::Plus { str, .. } if *h == x => {
                    sum = true;
                    Some(*str)
                }
                Cons::Guard { from, dst, .. } if *from == x => Some(*dst),
                Cons::NotUndefined { dst } | Cons::NotNullish { dst } | Cons::NotNull { dst }
                    if *h == x && sabotage != RetKeySabotage::NoDefault =>
                {
                    Some(*dst)
                }
                _ => None,
            });
            for d in copies.chain(rules).collect::<Vec<_>>() {
                if !seen.contains(&d) {
                    seen.push(d);
                }
            }
        }
        sum && seen.contains(&s.ret)
    };
    (0..s.params.len())
        .find(|&j| own(j) && summed(j))
        .map(|j| j as u32)
}

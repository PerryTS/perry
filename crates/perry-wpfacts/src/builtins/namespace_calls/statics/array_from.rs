//! `Array.from` and `Array.of`: a fresh Array filled from the arguments,
//! an iterable or an array-like.

use crate::builtins::*;

/// A call of `Array.from` or `Array.of` (`name`).
pub(super) fn array_from(m: &mut Model, call: CallId, name: &str) {
    let arr = site_tmpl(m, call, "Array");
    let fa = m.field_any(arr);
    let vals = all_arg_values(m, call);
    if name == "of" {
        m.edge(vals, fa);
    } else {
        // ECMA-262 23.1.2.1: an iterable is iterated; an array-like
        // (no `@@iterator`) is read at its indices below `length`.
        let it = iterate(m, call, vals);
        m.edge(it, fa);
        let ek = m.elem_key();
        m.cons(
            vals,
            Cons::Load {
                key: ek,
                dst: fa,
                region: m.thrown,
            },
        );
    }
    // A map function is called with each element and its index, `this` =
    // thisArg (R-FROM-THIS: 23.1.2.1 step 5.e.v / 12.d, Call(mapfn, thisArg,
    // « v, k »)); a call that passes none gives `undefined`. The two forms
    // are two made calls: a joined one keeps the `this` of its first.
    if let Some(f) = arg(m, call, 1) {
        let c = m.calls[call as usize].clone();
        let this = match c.arg(2) {
            Some(&n) => ThisArg::Node(collections::maybe_absent(m, &c, n)),
            None => ThisArg::Undef,
        };
        let given = u32::from(!matches!(this, ThisArg::Undef));
        let ret = m.node_l("from-map");
        let num = m.prim_src(prim::NUM, "num");
        let call2 = m.calls.len() as CallId;
        if m.solver_call_keyed(
            call,
            (crate::summary::MK_FROM_MAP, given, 0),
            Some(f),
            CallSite {
                arg_list: crate::model::ArgList::Complete,
                ordered_spreads: Vec::new(),
                first_arg_fixed: false,
                spread_pos: None,
                this,
                args: vec![fa, num],
                spread: vec![],
                ret,
                site: call2,
                region: m.calls[call as usize].region,
                fwd_of: None,
            },
        )
        .is_some()
        {
            m.cons(f, Cons::Call { call: call2 });
        }
        m.edge(ret, fa);
    }
    ret_tok(m, call, arr);
    // IsConstructor(C) (23.1.2.1 step 4, 23.1.2.3 step 4): the
    // result is Construct(C) of the `this` value, with «len» (an
    // array-like source, `of`) or no argument (an iterable).
    let c = m.calls[call as usize].clone();
    let this = match c.this {
        ThisArg::Node(n) => Some(n),
        ThisArg::Tok(t) => {
            let n = m.node_l("from-this");
            m.add_tok(n, t);
            Some(n)
        }
        ThisArg::Undef => None,
    };
    if let Some(this) = this {
        let len = m.node_l("from-length");
        m.add_prim(len, prim::NUM | prim::UNDEF);
        let made = m.node_l("from-constructed");
        let mc = m.solver_call_keyed(
            call,
            (crate::summary::MK_FROM_CONSTRUCT, 0, 0),
            Some(this),
            CallSite {
                arg_list: crate::model::ArgList::Projected,
                ordered_spreads: Vec::new(),
                first_arg_fixed: false,
                spread_pos: None,
                this: ThisArg::Undef,
                args: vec![len],
                spread: vec![],
                ret: made,
                site: c.site,
                region: m.calls[call as usize].region,
                fwd_of: None,
            },
        );
        construct_into(m, this, mc, arr, made, c.ret);
    }
}

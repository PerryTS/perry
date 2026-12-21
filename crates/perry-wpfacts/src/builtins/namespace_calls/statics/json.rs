//! The JSON namespace: `JSON.stringify` and `JSON.parse`.

use crate::builtins::*;

/// A call of `JSON.stringify`.
pub(super) fn json_stringify(m: &mut Model, call: CallId) {
    // The value is serialized; a replacer is called back.
    let c = m.calls[call as usize].clone();
    let r = m.reason("JSON.stringify value");
    let rr = m.reason("JSON.stringify replacer");
    // The replacer at position 1 with the rule on: read as a property list
    // (`Model::json_replacer_list`) and called (`json_replacer_builtin_call`
    // below), never handed to unknown code. With a spread argument its
    // position is not known: as before.
    let listed = m.reach_json_replacer && c.spread.is_empty();
    for (i, &a) in c.args.iter().enumerate() {
        if i == 1 && listed {
            let frame = m.call_run(call);
            let (len, item) = (m.node_l("json-list-length"), m.node_l("json-list-item"));
            for n in [len, item] {
                m.nodes[n as usize].frame = frame;
            }
            m.json_replacer_list(a, len, item, rr);
            continue;
        }
        let (reason, proto) = if i == 0 {
            (r, Protocol::Json)
        } else {
            (rr, Protocol::Any)
        };
        m.cons(
            a,
            Cons::Implicit {
                reason,
                proto,
                region: m.thrown,
            },
        );
    }
    for &a in &c.spread {
        m.cons(
            a,
            Cons::Implicit {
                reason: rr,
                proto: Protocol::Any,
                region: m.thrown,
            },
        );
    }
    // A replacer function is called back (`json_replacer_calls`).
    if m.reach_json_replacer && (c.args.len() > 1 || !c.spread.is_empty()) {
        let holder = site_tmpl(m, call, "json");
        m.json_replacer_builtin_call(call, holder);
    }
    ret_prim(m, call, prim::STR | prim::UNDEF);
}

/// A call of `JSON.parse`.
pub(super) fn json_parse(m: &mut Model, call: CallId) {
    implicit_args(m, call, "JSON.parse text", Protocol::ToPrimitive);
    let reviver = arg(m, call, 1).is_some();
    let positions = !reviver && m.json_positions;
    let (j, ja) = json_value(m, call, positions, reviver);
    let fa = m.field_any(j);
    ret_tok(m, call, j);
    ret_tok(m, call, ja);
    ret_prim(m, call, if reviver { prim::ALL } else { prim::JSON });
    if let Some(rv) = arg(m, call, 1) {
        // reviver(key, value) with `this` = the holder, an object
        // or an array. What it returns is the holder's new value and, for
        // the root holder, the result of JSON.parse (ECMA-262 25.5.1.1
        // InternalizeJSONProperty step 3): a node of its own, as the call's
        // result may be a sink (a protocol call's) with no edge out.
        let ret = m.node_l("json-revived");
        let out = m.calls[call as usize].ret;
        m.edge(ret, out);
        let s = m.node_l("str");
        m.add_prim(s, prim::STR);
        for (hi, holder) in [j, ja].into_iter().enumerate() {
            let call2 = m.calls.len() as CallId;
            let _call2 = m.chain_call(
                call,
                hi as u32,
                rv,
                CallSite {
                    arg_list: crate::model::ArgList::Unstated,
                    ordered_spreads: Vec::new(),
                    first_arg_fixed: false,
                    spread_pos: None,
                    this: ThisArg::Tok(holder),
                    args: vec![s, fa],
                    spread: vec![],
                    ret,
                    site: call2,
                    region: m.calls[call as usize].region,
                    fwd_of: None,
                    top_recv: false,
                },
                move |m, tg, call2| m.cons(tg, Cons::Call { call: call2 }),
            );
        }
        // InternalizeJSONProperty on the tree's object values
        // (`json_reviver_walk`): each walked object is a holder, the
        // reviver's `this` under its keys.
        let walked = json_reviver_walk(m, fa, ret);
        let call3 = m.calls.len() as CallId;
        let _call3 = m.chain_call(
            call,
            2,
            rv,
            CallSite {
                arg_list: crate::model::ArgList::Unstated,
                ordered_spreads: Vec::new(),
                first_arg_fixed: false,
                spread_pos: None,
                this: ThisArg::Node(walked),
                args: vec![s, fa],
                spread: vec![],
                ret,
                site: call3,
                region: m.calls[call as usize].region,
                fwd_of: None,
                top_recv: false,
            },
            move |m, tg, call3| m.cons(tg, Cons::Call { call: call3 }),
        );
        m.edge(ret, fa);
        let fja = m.field_any(ja);
        m.edge(ret, fja);
    }
}

//! SpeciesConstructor and the results a builtin constructs with it.

use super::calls::{cb_run_in, to_prim};
use super::iteration::WK_PREFIX;
use crate::builtins::*;

/// `@@split` and `@@matchAll` (22.2.6.14, 22.2.6.11) build their splitter or
/// matcher with SpeciesConstructor(rx, %RegExp%) (7.3.22): `C` = the
/// regexp's `constructor`, `S` = `C[@@species]`, then Construct(S, [rx,
/// flags]) with flags = ToString(Get(rx, "flags")). Each read is keyed: a
/// realm constructor's `@@species` is the constructor itself, and a realm
/// constructor builds the realm's own regexp (`Cons::NewProgram` makes
/// nothing for it). A constructor the program stored runs with `(rx,
/// flags)`, and what it makes the builtin then uses as its regexp (Set of
/// `lastIndex`, RegExpExec's `exec` call, 22.2.7.1): any protocol on it.
pub(in crate::builtins) fn regexp_species(name: &str) -> bool {
    name.strip_prefix(WK_PREFIX)
        .is_some_and(|s| matches!(s, "split" | "matchAll"))
}

pub(super) fn regexp_species_constructor(m: &mut Model, t: Tok, call: CallId) {
    let recv = m.node_l("regexp");
    m.add_tok(recv, t);
    let k = m.atom("constructor");
    let cn = m.node_l("species-constructor");
    m.cons(
        recv,
        Cons::Load {
            key: Key::Named(k),
            dst: cn,
            region: m.thrown,
        },
    );
    let sa = m.atom("@@__perry_wk_species");
    let sp = m.node_l("species");
    m.cons(
        cn,
        Cons::Load {
            key: Key::Named(sa),
            dst: sp,
            region: m.thrown,
        },
    );
    let fk = m.atom("flags");
    let flags = m.node_l("regexp-flags");
    m.cons(
        recv,
        Cons::Load {
            key: Key::Named(fk),
            dst: flags,
            region: m.thrown,
        },
    );
    to_prim(
        m,
        flags,
        "ToString of the RegExp flags for its species constructor",
    );
    let fstr = m.node_l("regexp-flags-string");
    m.add_prim(fstr, prim::STR);
    let made = m.node_l("species-regexp");
    let c = m.calls[call as usize].clone();
    let mc = m.solver_call(
        call,
        CallSite {
            arg_list: crate::model::ArgList::Complete,
            ordered_spreads: Vec::new(),
            first_arg_fixed: false,
            spread_pos: None,
            this: ThisArg::Undef,
            args: vec![recv, fstr],
            spread: vec![],
            ret: made,
            site: c.site,
            region: m.calls[call as usize].region,
            fwd_of: None,
            own_to: None,
        },
    );
    m.cons(
        sp,
        Cons::NewProgram {
            call: mc,
            own: None,
        },
    );
    let r = m.reason("regexp a program species constructor made for a RegExp builtin");
    m.cons(
        made,
        Cons::Implicit {
            reason: r,
            proto: Protocol::Any,
            region: m.thrown,
        },
    );
}

/// `then`, `catch` and `finally` (27.2.5.1, 27.2.5.3, 27.2.5.4) take the
/// result's constructor with SpeciesConstructor(p, %Promise%): `constructor`
/// is read from the promise and its `@@species` from that value. A program
/// species is constructed (NewPromiseCapability, 27.2.1.5) with the
/// capability's executor `executor` (`capability_executor`); what it makes is
/// the call's result. The realm's own promise constructors make the call's
/// own promise (the rule below).
pub(super) fn promise_species(m: &mut Model, t: Tok, call: CallId, executor: Tok) -> NodeId {
    let recv = m.node_l("promise");
    m.add_tok(recv, t);
    let k = m.atom("constructor");
    let cn = m.node_l("species-constructor");
    m.cons(
        recv,
        Cons::Load {
            key: Key::Named(k),
            dst: cn,
            region: m.thrown,
        },
    );
    let sa = m.atom("@@__perry_wk_species");
    let sp = m.node_l("species");
    m.cons(
        cn,
        Cons::Load {
            key: Key::Named(sa),
            dst: sp,
            region: m.thrown,
        },
    );
    let exec = m.node_l("capability-executor");
    m.add_tok(exec, executor);
    let c = m.calls[call as usize].clone();
    let mc = m.solver_call(
        call,
        CallSite {
            arg_list: crate::model::ArgList::Complete,
            ordered_spreads: Vec::new(),
            first_arg_fixed: false,
            spread_pos: None,
            this: ThisArg::Undef,
            args: vec![exec],
            spread: vec![],
            ret: c.ret,
            site: c.site,
            region: m.thrown,
            fwd_of: None,
            own_to: None,
        },
    );
    m.cons(
        sp,
        Cons::NewProgram {
            call: mc,
            own: None,
        },
    );
    sp
}

/// The executor NewPromiseCapability (27.2.1.5) hands `new C(executor)`: a
/// runtime function (GetCapabilitiesExecutor, 27.2.1.5.1) whose closure is
/// the capability. Called with `(resolve, reject)` it keeps them in the
/// capability and returns `undefined`; a call after one was kept throws a
/// TypeError, the runtime error every catch already holds (`gen`'s
/// THROWN). The reaction jobs (27.2.2.1) then call what it kept: resolve
/// with the value the derived promise is resolved with (`settled`: a
/// handler's result, the receiver's value passed through, or for `finally`
/// what `then_finally` gives), reject with a rejection reason (`rejected`:
/// THROWN, or the reason a Promise static rejects with). One executor per
/// capability (its `settled` and `rejected` nodes).
pub(in crate::builtins) fn capability_executor(
    m: &mut Model,
    by: CallId,
    settled: NodeId,
    rejected: NodeId,
) -> Tok {
    if let Some(&t) = m.executors.get(&(settled, rejected)) {
        return t;
    }
    let res = m.node_l("capability-resolve");
    let rej = m.node_l("capability-reject");
    let (tok, _, ret) = synthetic_fn(m, "<capability executor>", vec![res, rej]);
    m.add_prim(ret, prim::UNDEF);
    m.executors.insert((settled, rejected), tok);
    let thrown = m.thrown;
    cb_run_in(
        m,
        by,
        res,
        ThisArg::Undef,
        vec![settled],
        ArgList::Complete,
        thrown,
    );
    cb_run_in(
        m,
        by,
        rej,
        ThisArg::Undef,
        vec![rejected],
        ArgList::Complete,
        thrown,
    );
    tok
}

/// A runtime function with parameters `params` and no program body: its
/// token, its index and its return node.
fn synthetic_fn(m: &mut Model, name: &str, params: Vec<NodeId>) -> (Tok, FnIdx, NodeId) {
    let fx = m.funcs.len() as FnIdx;
    let tok = m.tok(TokKind::Func(fx, NO_CTX));
    let this = m.node_l("this(runtime function)");
    let ret = m.node_l("ret(runtime function)");
    let args_all = m.node_l("args(runtime function)");
    m.funcs.push(FuncInfo {
        #[cfg(test)]
        body_packet: Default::default(),
        module: 0,
        func_id: u32::MAX,
        raise: u32::MAX,
        name: name.into(),
        params,
        rest: None,
        this,
        ret,
        args_all,
        has_arguments: false,
        arguments: None,
        own_test: crate::model::OwnTestBody::Unknown,
        token: tok,
        ctor_of: None,
        lexical_this: true,
        no_summary: false,
        foreign_params: false,
        gen_proto: None,
        gen_fn_protos: None,
        gen_async: false,
        gen_reyields: false,
        proto: None,
        captures: Vec::new(),
        forwards_super: false,
        at_most_once: None,
        parent: NO_FN,
        ret_own: Vec::new(),
        ret_rest: crate::model::NO_NODE,
    });
    (tok, fx, ret)
}

/// The value `fin` a `finally` (27.2.5.3) capability of species `sp` is
/// resolved with. The runtime (promise/then.rs `promise_prototype_finally_
/// thunk`, the path `js_promise_finally_checked` takes for a promise with
/// its own `then` or `constructor`, or a subclass instance) invokes the
/// receiver's `then` with thenFinally and catchFinally, closures over (C,
/// onFinally). Each calls onFinally() (`r`, the handler's result), takes
/// PromiseResolve(C, r) (`r` itself, or what `new C(executor)` made, its
/// capability resolved with `r`: 27.2.4.7.1) and returns Invoke(that,
/// "then", [thunk, undefined]): valueThunk returns the receiver's value
/// `v`, thrower throws its reason `reason`. A handler that is no function
/// is passed to `then` as it is: the receiver's value passes through.
/// Only a program species constructs; the realm's makes nothing here.
pub(super) fn then_finally(
    m: &mut Model,
    call: CallId,
    sp: NodeId,
    fin: NodeId,
    r: Option<NodeId>,
    v: NodeId,
    reason: NodeId,
) {
    m.edge(v, fin);
    let Some(r) = r else { return };
    let cres = m.node_l("PromiseResolve(C, onFinally())");
    m.edge(r, cres);
    let caught = m.caught;
    let ex = capability_executor(m, call, r, caught);
    let exn = m.node_l("capability-executor");
    m.add_tok(exn, ex);
    let made = m.node_l("species-promise");
    let c = m.calls[call as usize].clone();
    let mc = m.solver_call(
        call,
        CallSite {
            arg_list: crate::model::ArgList::Complete,
            ordered_spreads: Vec::new(),
            first_arg_fixed: false,
            spread_pos: None,
            this: ThisArg::Undef,
            args: vec![exn],
            spread: vec![],
            ret: made,
            site: c.site,
            region: m.thrown,
            fwd_of: None,
            own_to: None,
        },
    );
    m.cons(
        sp,
        Cons::NewProgram {
            call: mc,
            own: None,
        },
    );
    m.edge(made, cres);
    let (vt, _, vret) = synthetic_fn(m, "<finally valueThunk>", vec![]);
    m.edge(v, vret);
    let (th, tx, _) = synthetic_fn(m, "<finally thrower>", vec![]);
    let raise = m.raise_of(tx);
    m.edge(reason, raise);
    let thunk = m.node_l("finally-thunk");
    m.add_tok(thunk, vt);
    m.add_tok(thunk, th);
    let then = m.atom("then");
    let site = m.calls.len() as CallId;
    let _ = m.chain_call(
        call,
        0,
        cres,
        CallSite {
            arg_list: crate::model::ArgList::Complete,
            ordered_spreads: Vec::new(),
            first_arg_fixed: false,
            spread_pos: None,
            this: ThisArg::Node(cres),
            args: vec![thunk],
            spread: vec![],
            ret: fin,
            site,
            region: m.thrown,
            fwd_of: None,
            own_to: None,
        },
        move |m, tg, call| {
            m.cons(
                tg,
                Cons::MCall {
                    key: Key::Named(then),
                    call,
                },
            )
        },
    );
}
/// The result `made` of a call `mc` a builtin makes its array `out` with:
/// `mc` constructs the constructors in `ctor` (`Cons::NewProgram`;
/// `%Array%` is `out` itself, every other value is constructed as `new`
/// constructs it: rule R-SPECIES-REALM), and the builtin defines `out`'s elements on
/// what it makes and sets its `length` (ECMA-262 23.1.2.1, 23.1.3.21: the
/// elements by CreateDataPropertyOrThrow, the length by Set). `made` flows
/// into the builtin's result `ret`.
pub(crate) fn construct_into(
    m: &mut Model,
    ctor: NodeId,
    mc: Option<CallId>,
    out: Tok,
    made: NodeId,
    ret: NodeId,
) {
    if let Some(mc) = mc {
        m.cons(
            ctor,
            Cons::NewProgram {
                call: mc,
                own: Some(BuiltinNs::Array),
            },
        );
    }
    let site = m.anon_post_site("elements of an array a program constructor made");
    let elems = m.field_any(out);
    let ek = m.elem_key();
    m.cons(
        made,
        Cons::Store {
            key: ek,
            src: elems,
            site,
            region: m.thrown,
        },
    );
    let la = m.atom("length");
    let len = m.node_l("constructed-length");
    m.add_prim(len, prim::NUM);
    m.cons(
        made,
        Cons::Store {
            key: Key::Named(la),
            src: len,
            site,
            region: m.thrown,
        },
    );
    m.edge(made, ret);
}

/// ArraySpeciesCreate's construct for template `out` of `call`
/// (`array_species`): `new C(...args)` of a program species `C` (`None`:
/// `new C(length)`), a call of its own, its result one of `call`'s.
fn species_construct(m: &mut Model, out: Tok, sc: NodeId, call: CallId, args: Option<Vec<NodeId>>) {
    let c = m.calls[call as usize].clone();
    // Only the intrinsic length form is specified here. An interpreted
    // declaration need not describe every argument.
    let arg_list = if args.is_none() {
        ArgList::Complete
    } else {
        ArgList::Unstated
    };
    let args = args.unwrap_or_else(|| {
        let num = m.node_l("species-length");
        m.add_prim(num, prim::NUM);
        vec![num]
    });
    let made = m.node_l("species-constructed");
    let mc = m.solver_call(
        call,
        CallSite {
            arg_list,
            ordered_spreads: Vec::new(),
            first_arg_fixed: false,
            spread_pos: None,
            this: ThisArg::Undef,
            args,
            spread: vec![],
            ret: made,
            site: c.site,
            region: m.calls[call as usize].region,
            fwd_of: None,
            own_to: None,
        },
    );
    construct_into(m, sc, Some(mc), out, made, c.ret);
}

/// The receivers' `constructor`, read off the receivers in `src`.
fn species_ctor(m: &mut Model, src: NodeId) -> NodeId {
    let k = m.atom("constructor");
    let cn = m.node_l("array-species-constructor");
    m.cons(
        src,
        Cons::Load {
            key: Key::Named(k),
            dst: cn,
            region: m.thrown,
        },
    );
    cn
}

/// Template `tm`'s species node takes constructor node `cn` and its
/// `@@species`. Only this links out of a constructor node, so an edge
/// already there means the link is made (the same load twice adds nothing).
/// True when the species node is made here.
fn species_link(m: &mut Model, tm: TmplId, cn: NodeId) -> bool {
    let (sc, made) = match m.tmpls[tm as usize].species {
        Some(n) => (n, false),
        None => {
            let n = m.node_l("array-species");
            m.tmpls[tm as usize].species = Some(n);
            (n, true)
        }
    };
    let node = &m.nodes[cn as usize];
    if node.succ.linked(sc) {
        return made;
    }
    m.edge(cn, sc);
    let sp = m.atom("@@__perry_wk_species");
    m.cons(
        cn,
        Cons::Load {
            key: Key::Named(sp),
            dst: sc,
            region: m.thrown,
        },
    );
    made
}

/// `out` (a call's array) is made from receiver `t` with ArraySpeciesCreate
/// (`array_species`). What `t.constructor` reads depends on `t` alone: one
/// constructor node per receiver token, made on first use, linked to each
/// call's template. `args`: what the construct passes (`species_construct`).
pub(in crate::builtins) fn species_from(
    m: &mut Model,
    out: Tok,
    t: Tok,
    call: CallId,
    args: Option<Vec<NodeId>>,
) {
    // ArraySpeciesCreate steps 1-2 (10.4.2.3): a receiver that is no Array
    // (an `arguments` object, a plain object) gives ArrayCreate; its
    // `constructor` is never read.
    if m.no_array(t) {
        return;
    }
    let tm = m.tmpl_of(out).expect("site template");
    let cn = match m.species_ctor.get(&t) {
        Some(&n) => n,
        None => {
            let src = m.node_l("array-species-receiver");
            m.add_tok(src, t);
            let cn = species_ctor(m, src);
            m.species_ctor.insert(t, cn);
            cn
        }
    };
    if species_link(m, tm, cn) {
        let sc = m.tmpls[tm as usize].species.expect("species node");
        species_construct(m, out, sc, call, args);
    }
}

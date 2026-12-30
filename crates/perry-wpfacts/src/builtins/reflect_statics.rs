//! REFLAPPLY: the steps of the `Reflect` statics the HIR lowers to their own
//! expressions when called by name (`Expr::ReflectApply`, `ReflectConstruct`,
//! `ReflectGet`, `ReflectSet`, `ReflectDelete`, `ReflectIsExtensible`,
//! `ReflectPreventExtensions`; `gen_rest/reflection.rs`, `gen_rest.rs`,
//! `gen_rest/builtin_objects.rs`), run on argument NODES for a call of the
//! builtin as a VALUE (`const { apply, construct } = Reflect; apply(f, t,
//! a)`, `const R = Reflect; R.get(o, k)`): the callee is the realm's own
//! function, named by its identity (`ns_method_inner`), so the call runs
//! its steps (ECMA-262 28.1), it is not unknown code. A value call's key is
//! a node, so it takes the direct call's computed-key form. An omitted
//! argument is `undefined`, as the HIR gives the direct call: an omitted
//! `receiver` of `get`/`set` is the target (28.1.5 step 3, 28.1.12 step
//! 4), an omitted `newTarget` of `construct` is `undefined`, which the
//! runtime and the model take as the target (`Cons::ReflectNewTarget`).
//! `defineProperty`, `getOwnPropertyDescriptor` and `setPrototypeOf` are
//! `object_statics`'; `has`, `ownKeys` and `getPrototypeOf` are arms of
//! `ns_method_inner`.

use super::object_statics::{arg_or_undef, node};
use super::*;
use crate::summary::{MK_REFLECT_APPLY, MK_REFLECT_CONSTRUCT};

/// ToPropertyKey of the key operand (ToPrimitive on an object).
pub(super) fn to_property_key(m: &mut Model, k: NodeId) {
    let r = m.reason("ToPropertyKey");
    m.cons(
        k,
        Cons::Implicit {
            reason: r,
            proto: Protocol::ToPrimitive,
            region: m.thrown,
        },
    );
}

/// The call `Reflect.apply` / `Reflect.construct` makes for `call`: one per
/// root of `call` (`Model::solver_call_keyed_id`); its arguments are the
/// elements of `list` in index order (CreateListFromArrayLike, 28.1.1 step 2,
/// 28.1.2 step 4), as `Function.prototype.apply`'s (`ArgList::Listed`).
fn made_call(m: &mut Model, call: CallId, mk: u8, this: ThisArg, list: NodeId) -> CallId {
    let c = m.calls[call as usize].clone();
    let cs = CallSite {
        arg_list: crate::model::ArgList::Listed,
        ordered_spreads: Vec::new(),
        first_arg_fixed: false,
        spread_pos: None,
        this,
        args: vec![],
        spread: vec![list],
        ret: c.ret,
        site: c.site,
        region: c.region,
        fwd_of: None,
        own_to: None,
    };
    match m.solver_call_keyed_id(call, (mk, 0, 0), None, cs) {
        Ok(id) | Err(id) => id,
    }
}

fn arg(m: &mut Model, call: CallId, i: usize) -> Option<NodeId> {
    m.builtin_arg_at(call, i)
}

/// The optional receiver argument of `Reflect.get` / `Reflect.set` (28.1.5
/// step 3, 28.1.12 step 3): `target` when the list ends before it, which a
/// spread may.
fn receiver(m: &mut Model, call: CallId, i: usize, target: NodeId) -> NodeId {
    match arg(m, call, i) {
        None => target,
        Some(a) if m.calls[call as usize].spread.is_empty() => a,
        Some(a) => {
            let n = node(m, call, "reflect-receiver");
            m.edge(a, n);
            m.edge(target, n);
            n
        }
    }
}

/// A call of one of the `Reflect` statics above as a value: true when
/// modelled. Every way of calling one reads its arguments by position
/// (`Model::builtin_arg_at`).
pub(super) fn value_call(m: &mut Model, ns: BuiltinNs, name: &str, call: CallId) -> bool {
    if ns != BuiltinNs::Reflect {
        return false;
    }
    match name {
        // 28.1.1: Call(target, thisArgument, args). A target that is not
        // callable throws; the made call binds only callable values. The
        // callee constraint sits on this call's own target node, also when
        // the root's call was made already (each maker's targets).
        "apply" => {
            let f = arg_or_undef(m, call, 0);
            let this = match arg(m, call, 1) {
                Some(t) => ThisArg::Node(t),
                None => ThisArg::Undef,
            };
            let list = arg_or_undef(m, call, 2);
            let made = made_call(m, call, MK_REFLECT_APPLY, this, list);
            m.cons(f, Cons::Call { call: made });
        }
        // 28.1.2: Construct(target, args, newTarget), as the direct call:
        // the new target is E11's, and may give an Array exotic object
        // another prototype (#13645). `Cons::ReflectNew` per maker pairs
        // its own targets with its own new targets.
        "construct" => {
            let t = arg_or_undef(m, call, 0);
            let list = arg_or_undef(m, call, 1);
            let nt = arg_or_undef(m, call, 2);
            let r = m.reason("E11 Reflect.construct newTarget");
            m.cons(nt, Cons::NewTargetHard { reason: r });
            m.array_member_write.get_or_insert(r);
            let made = made_call(m, call, MK_REFLECT_CONSTRUCT, ThisArg::Undef, list);
            m.cons(
                t,
                Cons::ReflectNew {
                    call: made,
                    new_target: nt,
                },
            );
        }
        // 28.1.5: target.[[Get]](ToPropertyKey(key), receiver); an accessor
        // on target's chain runs with this = receiver (`Cons::SuperFrom`).
        "get" => {
            let t = arg_or_undef(m, call, 0);
            let k = arg_or_undef(m, call, 1);
            to_property_key(m, k);
            // The Receiver only reaches target.[[Get]] (`Cons::SuperFrom`).
            let rv = receiver(m, call, 2, t);
            let ret = m.calls[call as usize].ret;
            let out = node(m, call, "reflect.get");
            m.cons(
                t,
                Cons::IdxLoad {
                    idx: k,
                    dst: out,
                    shape: 0,
                    enumerable: false,
                    kept: false,
                    conv: false,
                    region: m.thrown,
                },
            );
            let region = m.thrown;
            m.cons(
                t,
                Cons::SuperFrom {
                    recv: rv,
                    key: Key::any(),
                    act: ChainAct::Load(out, region),
                },
            );
            m.edge(out, ret);
        }
        // 28.1.12: target.[[Set]](ToPropertyKey(key), V, receiver); a
        // setter on target's chain runs with this = receiver.
        "set" => {
            let t = arg_or_undef(m, call, 0);
            let k = arg_or_undef(m, call, 1);
            to_property_key(m, k);
            let v = arg_or_undef(m, call, 2);
            let rv = receiver(m, call, 3, t);
            let region = m.thrown;
            // 10.1.9.2 step 2: a write on another receiver is a definition,
            // which no setter of its chain intercepts.
            for (on, what) in [(t, "Reflect.set"), (rv, "Reflect.set receiver")] {
                let on_receiver = what != "Reflect.set";
                if on == t && on_receiver {
                    continue;
                }
                let site = m.anon_post_site(what);
                m.stores[site as usize].reflect_receiver = on_receiver;
                // DECISIONS 217: the runtime checks the key (`js_reflect_set`).
                m.stores[site as usize].proto_checked = true;
                m.cons(
                    on,
                    Cons::Store {
                        key: Key::any(),
                        src: v,
                        site,
                        region,
                    },
                );
            }
            m.cons(
                t,
                Cons::SuperFrom {
                    recv: rv,
                    key: Key::any(),
                    act: ChainAct::Store(v, region),
                },
            );
            ret_prim(m, call, prim::BOOL);
        }
        // 28.1.4: target.[[Delete]](ToPropertyKey(key)).
        "deleteProperty" => {
            let t = arg_or_undef(m, call, 0);
            let k = arg_or_undef(m, call, 1);
            to_property_key(m, k);
            let r = m.reason("E7 Reflect.deleteProperty");
            m.cons(
                t,
                Cons::Hard {
                    kind: Hard::E7Delete,
                    reason: r,
                },
            );
            m.cons(t, Cons::DeleteIdx { idx: k, reason: r });
            ret_prim(m, call, prim::BOOL);
        }
        // 28.1.10: target.[[IsExtensible]]().
        "isExtensible" => {
            if let Some(o) = arg(m, call, 0) {
                is_extensible_ops(m, o, false);
            }
            ret_prim(m, call, prim::BOOL);
        }
        // 28.1.11: target.[[PreventExtensions]]().
        "preventExtensions" => {
            if let Some(o) = arg(m, call, 0) {
                let r = m.reason("E8 Reflect.preventExtensions");
                m.cons(
                    o,
                    Cons::Hard {
                        kind: Hard::E8PreventExtensions,
                        reason: r,
                    },
                );
            }
            ret_prim(m, call, prim::BOOL);
        }
        _ => return false,
    }
    true
}

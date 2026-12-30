use super::*;
use crate::builtins::collections::calls::CbArgs;

pub(super) fn run_block(
    m: &mut Model,
    run: &mut Run,
    effects: impl Iterator<Item = &'static RealmEffect>,
) {
    let call = run.call;
    for e in effects {
        // Birth order: past the declaration's own store of `this.k` on this
        // path, `k` is no hole any more (`Run::unborn`).
        if let RealmEffect::Stores { dst, .. } = e
            && dst.root == RealmSlotRoot::This
            && let [RealmSlotStep::Field(k)] = &dst.steps[..]
        {
            run.unborn.retain(|u| *u != &**k);
        }
        match e {
            RealmEffect::Choose(block) => {
                let output = m.node_l("native-choice");
                let mut scope = run.clone();
                scope.yield_to = Some(output);
                run_block(m, &mut scope, block.iter());
                run.locals.push(output);
            }
            RealmEffect::Yield(o) => {
                let input = run.operand(m, o);
                m.edge(input, run.yield_to.expect("validated choice body"));
            }
            RealmEffect::Bind(o) => {
                let value = run.operand(m, o);
                run.locals.push(value);
            }
            RealmEffect::SameObject { left, right } | RealmEffect::StrictEqual { left, right } => {
                let a = run.operand(m, &RealmOperand::Slot(left.clone()));
                let b = run.operand(m, &RealmOperand::Slot(right.clone()));
                m.identity(a, IdentityRoute::StrictEq);
                m.identity(b, IdentityRoute::StrictEq);
                let dst = m.node_l("native-same-object");
                let same_binding = left == right
                    && left.steps.is_empty()
                    && matches!(
                        left.root,
                        RealmSlotRoot::Local(_)
                            | RealmSlotRoot::Arg(_)
                            | RealmSlotRoot::This
                            | RealmSlotRoot::Callee
                    );
                let primitives = matches!(e, RealmEffect::StrictEqual { .. });
                let rule = Cons::SameObject {
                    left: a,
                    right: b,
                    dst,
                    same_binding,
                    primitives,
                };
                m.cons(a, rule);
                if a != b {
                    m.cons(b, rule);
                }
                run.locals.push(dst);
            }
            RealmEffect::GreaterThan { left, right } => {
                let left = run.operand(m, &RealmOperand::Slot(left.clone()));
                let right = run.operand(m, &RealmOperand::Slot(right.clone()));
                let dst = m.node_l("native-greater-than");
                let reason = m.reason("ToPrimitive compare");
                let rule = Cons::GreaterThan { left, right, dst };
                for operand in [left, right] {
                    m.cons(
                        operand,
                        Cons::Implicit {
                            reason,
                            proto: Protocol::ToPrimitive,
                            region: run.throws(m),
                        },
                    );
                    m.cons(operand, rule);
                }
                run.locals.push(dst);
            }
            RealmEffect::IsInteger { slot, value } => {
                let src = run.operand(m, &RealmOperand::Slot(slot.clone()));
                let dst = m.node_l("native-is-integer");
                m.cons(src, Cons::IntegerEqual { value: *value, dst });
                run.locals.push(dst);
            }
            RealmEffect::NumericStep { slot, increment } => {
                let value = run.operand(m, &RealmOperand::Slot(slot.clone()));
                let reason = m.reason("ToNumeric");
                m.cons(
                    value,
                    Cons::Implicit {
                        reason,
                        proto: Protocol::ToPrimitive,
                        region: run.throws(m),
                    },
                );
                let dst = m.node_l("native-numeric-step");
                m.cons(
                    value,
                    Cons::Arith {
                        dst,
                        other: NO_NODE,
                    },
                );
                m.cons(
                    value,
                    Cons::Range {
                        op: RangeOp::Step(if *increment { 1 } else { -1 }),
                        other: NO_NODE,
                        dst,
                        right: false,
                    },
                );
                run.locals.push(dst);
            }
            RealmEffect::When {
                local,
                kind,
                effects,
            } => {
                let bound = run.locals[usize::from(*local)];
                let narrowed = m.node_l("native-arm-value");
                let mut frame = run.clone();
                frame.locals[usize::from(*local)] = narrowed;
                let native = m
                    .cur_native_callee
                    .and_then(|(c, function)| (c == call).then_some(function));
                m.declared_arm(
                    bound,
                    *kind,
                    narrowed,
                    DeclaredArm {
                        run: frame,
                        native,
                        effects,
                    },
                );
            }
            RealmEffect::GetOnce(s) => {
                let value = run.node(m, s).unwrap_or_else(|| m.node_l("native-get"));
                // Birth order (`Run::unborn`): before the declaration's own
                // store, the receiver's key is the birth hole.
                if s.root == RealmSlotRoot::This
                    && matches!(&s.steps[..], [RealmSlotStep::Field(k)] if run.unborn.contains(&&**k))
                {
                    m.add_prim(value, prim::UNDEF);
                }
                run.locals.push(value);
            }
            RealmEffect::Reads(ss) => {
                for s in ss.iter() {
                    match &s.steps[..] {
                        // A field read at any depth: its load runs the getter.
                        [.., RealmSlotStep::Field(_) | RealmSlotStep::FieldArg(_)] => {
                            run.slot(m, s);
                        }
                        // The elements of a value read off a slot
                        // (`elems(field(arg(0), pathname))`): a load of any
                        // key on those values, which runs their getters.
                        [_, .., RealmSlotStep::Elems | RealmSlotStep::Got] => {
                            let v = run.slot(m, s);
                            let ek = m.elem_key();
                            let dst = m.node_l("native-elems-read");
                            for n in v.spread {
                                m.cons(
                                    n,
                                    Cons::Load {
                                        key: ek,
                                        dst,
                                        region: run.throws(m),
                                    },
                                );
                            }
                        }
                        // A bare slot or its elements: the ordinary chain
                        // reach of the receiver.
                        _ => {}
                    }
                }
            }
            RealmEffect::UtilFormat(RealmFormatArgs::Rest(rest)) => {
                crate::host::format::util_format(m, call, run.name, *rest);
            }
            RealmEffect::StoresFresh => {}
            // E6: the values of `proto` become the [[Prototype]] of the
            // objects of `obj` (`util.inherits`: Object.setPrototypeOf(
            // ctor.prototype, superCtor.prototype)).
            RealmEffect::SetsProto { obj, proto } => {
                if let (Some(o), Some(p)) = (run.node(m, obj), run.node(m, proto)) {
                    let reason = m.reason(&format!("E6 {} sets a prototype", run.name));
                    super::object_statics::set_prototype_of(m, o, p, reason);
                }
            }
            // A byte copy into the slot's byte views: an element read of a
            // typed array already carries its element type
            // (`typed_array_elem_prim`, ECMA-262 10.4.5.15) and no [[Set]]
            // runs, so nothing flows; the slot's values are not kept.
            RealmEffect::StoresBytes(_) => {}
            // A transfer of the buffer of each view in the slot (rule
            // R-DETACH-VIEW): the view is exposed (B1: its length and
            // elements are what the buffer holds, now nothing; rule TA-LEN no
            // longer fixes its length) and the buffer it views is transferred
            // (B3), which every other view of it sees.
            RealmEffect::Detaches(s) => {
                if let Some(n) = run.node(m, s) {
                    let rv = m.reason(&format!("B1 {} detaches its {}", run.name, slot_text(s)));
                    m.cons(
                        n,
                        Cons::Hard {
                            kind: Hard::B1Exposed,
                            reason: rv,
                        },
                    );
                    let a = m.internal_atom(crate::model::VIEWED_BUFFER);
                    let b = m.node_l("detached-buffer");
                    m.cons(
                        n,
                        Cons::Load {
                            key: Key::Named(a),
                            dst: b,
                            region: run.throws(m),
                        },
                    );
                    let rb = m.reason(&format!("B3 {} transfers a viewed buffer", run.name));
                    m.cons(
                        b,
                        Cons::Hard {
                            kind: Hard::B3Transfer,
                            reason: rb,
                        },
                    );
                }
            }
            // Indexed Array entries and non-Array yields, as for Worker.
            RealmEffect::TransferList(s) => {
                if let Some(n) = run.node(m, s) {
                    super::collections::transfer_list(m, call, n);
                }
            }
            // The body compares the slot's values by identity:
            // recorded for the value-record derive only.
            RealmEffect::Identity(s) if m.value_records => {
                let v = run.slot(m, s);
                for n in v.nodes {
                    m.identity(n, IdentityRoute::Native);
                }
                if !v.spread.is_empty() {
                    let n = m.node_l("native-identity");
                    flow(
                        m,
                        &Vals {
                            nodes: vec![],
                            spread: v.spread,
                        },
                        n,
                    );
                    m.identity(n, IdentityRoute::Native);
                }
            }
            RealmEffect::Identity(_) => {}
            RealmEffect::AsyncResource(s) => {
                if let Some(n) = run.node(m, s) {
                    super::async_resource(m, n, run.name);
                }
            }
            RealmEffect::Escapes(s) => {
                if let Some(n) = run.node(m, s) {
                    let reason = m.reason(&format!(
                        "{} hands its {} to unknown code",
                        run.name,
                        slot_text(s)
                    ));
                    m.sink_node(n, reason);
                }
            }
            RealmEffect::Coerce { slot, protocol: p } => {
                // THROW-EXTENT: the native coerces during its call.
                let ext = m.extent_region(m.calls[call as usize].region);
                let v = run.slot(m, slot);
                let reason = m.reason(&format!("{} coerces its {}", run.name, slot_text(slot)));
                let proto = protocol(*p);
                for n in v.nodes {
                    m.cons(
                        n,
                        Cons::Implicit {
                            reason,
                            proto,
                            region: ext,
                        },
                    );
                }
                if !v.spread.is_empty() {
                    let n = m.node_l("native-elems");
                    flow(
                        m,
                        &Vals {
                            nodes: vec![],
                            spread: v.spread,
                        },
                        n,
                    );
                    m.cons(
                        n,
                        Cons::Implicit {
                            reason,
                            proto,
                            region: ext,
                        },
                    );
                }
            }
            // `constructs(slot, args)`: [[Construct]] of the slot's values
            // (`new server[kIncomingMessage](socket)`); the object is
            // `returned(N)`, one per run, so a later operand naming it
            // names the same object.
            RealmEffect::Calls {
                callee,
                args,
                host,
                construct: true,
                ..
            } => {
                let mut raised = run.throws(m);
                let ret = match run.node(m, callee) {
                    Some(ctor) => {
                        let args: Vec<NodeId> = args
                            .iter()
                            .map(|a| match a {
                                RealmOperand::Slot(s) => {
                                    run.channel(m, s).unwrap_or_else(|| run.operand(m, a))
                                }
                                _ => run.operand(m, a),
                            })
                            .collect();
                        let thrown = match host {
                            true => m.host_report,
                            false => m.extent_region(m.calls[call as usize].region),
                        };
                        raised = thrown;
                        super::collections::cb_construct_in(m, call, ctor, args, thrown)
                    }
                    None => run.unpassed_returned(m),
                };
                run.returned.push(ret);
                run.raised.push(raised);
            }
            RealmEffect::Calls {
                callee,
                this,
                args,
                host,
                if_callable,
                construct: false,
            } => {
                let checked = if_callable.map(|i| {
                    let n = run.operand(m, &args[usize::from(i)]);
                    let dst = m.node_l("native-callable");
                    m.cons(n, Cons::CallableValues { dst });
                    (usize::from(i), dst)
                });
                let target = if let Some((_, callback)) = checked {
                    // Validation requires field(this, key) or field(result, key). Even
                    // reading the method can run a getter, so gate the receiver before
                    // the property lookup.
                    let from = match callee.root {
                        RealmSlotRoot::This => run.recv(m),
                        root => {
                            let v = run.root(m, root);
                            let n = m.node_l("native-registration-holder");
                            flow(m, &v, n);
                            n
                        }
                    };
                    let dst = m.node_l("native-registration-receiver");
                    m.cons(
                        callback,
                        Cons::Guard {
                            test: crate::model::guard::TRUTHY,
                            from,
                            dst,
                        },
                    );
                    let key = step_key(m, &callee.steps[0]);
                    let method = m.node_l("native-registration-method");
                    m.cons(
                        dst,
                        Cons::Load {
                            key,
                            dst: method,
                            region: run.throws(m),
                        },
                    );
                    Some(method)
                } else {
                    run.node(m, callee)
                };
                let mut raised = run.throws(m);
                let ret = match target {
                    Some(cb) => {
                        let this = run.this_arg(m, this);
                        // A last bare `rest(N)` (`Function.prototype.call`'s
                        // forwarding) or `spread(slot)` (HOSTSURF decision c):
                        // the callee's parameters from there read the call's
                        // arguments from N on, or the slot's elements.
                        let (args, last) = match args.split_last() {
                            Some((RealmOperand::Slot(s), init))
                                if s.steps.is_empty()
                                    && matches!(s.root, RealmSlotRoot::Rest(_)) =>
                            {
                                (init, Some(s))
                            }
                            Some((RealmOperand::Spread(s), init)) => (init, Some(s)),
                            _ => (&args[..], None),
                        };
                        let first_literal = match args.first() {
                            Some(RealmOperand::Str(value)) => Some(m.atom(value)),
                            _ => None,
                        };
                        let mut args: Vec<NodeId> = args
                            .iter()
                            .enumerate()
                            .map(|(i, a)| match a {
                                _ if checked.is_some_and(|(pos, _)| pos == i) => checked.unwrap().1,
                                RealmOperand::Slot(s) => {
                                    run.channel(m, s).unwrap_or_else(|| run.operand(m, a))
                                }
                                _ => run.operand(m, a),
                            })
                            .collect();
                        let mut spread = Vec::new();
                        if let Some(s) = last {
                            run.spread_into(m, s, &mut args, &mut spread);
                        }
                        {
                            // A declared effect says nothing of when the
                            // callback runs: its throws stay program-wide,
                            // but for `throws = host` (a later task, or a
                            // listener whose throw the host reports).
                            let thrown = match host {
                                true => m.host_report,
                                false => m.extent_region(m.calls[call as usize].region),
                            };
                            raised = thrown;
                            cb_call_spread_in(
                                m,
                                call,
                                cb,
                                CbArgs {
                                    this,
                                    args,
                                    // An effect can describe a prefix only.
                                    arg_list: ArgList::Unstated,
                                    spread,
                                },
                                thrown,
                                first_literal,
                            )
                        }
                    }
                    None => run.unpassed_returned(m),
                };
                run.returned.push(ret);
                run.raised.push(raised);
            }
            // A store under a key: into the objects of the slot the last
            // step is taken in (`islot(islot(this, signal), reason)`: the
            // receiver's signal).
            RealmEffect::Stores {
                src,
                dst,
                interface,
            } if matches!(
                dst.steps.last(),
                Some(
                    RealmSlotStep::Field(_)
                        | RealmSlotStep::FieldSymbol(_)
                        | RealmSlotStep::FieldArg(_)
                        | RealmSlotStep::Internal(_)
                        | RealmSlotStep::StrKey
                )
            ) =>
            {
                let [inner @ .., st] = &*dst.steps else {
                    unreachable!("the guard matched a key step")
                };
                // A built-in given fewer arguments than it reads behaves as
                // if each missing one were `undefined` (ECMA-262 18,
                // ECMAScript Standard Built-in Objects): `s.cancel()` stores
                // `undefined` as the cancel reason.
                let value = match src {
                    RealmOperand::Slot(s) => match run.node(m, s) {
                        Some(v) => v,
                        None if s.steps.is_empty() && matches!(s.root, RealmSlotRoot::Arg(_)) => {
                            run.operand(m, src)
                        }
                        None => continue,
                    },
                    // Rule EE-STORE: a map a declaration makes as the
                    // receiver's own `_events` (node's `EventEmitter.init`:
                    // `this._events = { __proto__: null }`) is that emitter's
                    // map, paired with it as a native emitter's layout map is
                    // (`events_field`, `native_protocol::ee_events_birth`).
                    o @ RealmOperand::Fresh { .. }
                        if dst.root == RealmSlotRoot::This
                            && inner.is_empty()
                            && matches!(st, RealmSlotStep::Field(k) if *k == "_events")
                            && run.t.is_some() =>
                    {
                        let owner = run.t.expect("guarded");
                        let at = m.node_l("native-events");
                        run.events_field(m, owner, at, o);
                        at
                    }
                    other => run.operand(m, other),
                };
                // `interface`: only the platform objects of that interface
                // type are kept (`host::effects::is`).
                let value = match interface {
                    Some(i) => crate::host::effects::is(m, value, i),
                    None => value,
                };
                held(
                    m,
                    run,
                    dst,
                    &Vals {
                        nodes: vec![value],
                        spread: Vec::new(),
                    },
                );
                if let (RealmSlotRoot::Callee, [], RealmSlotStep::Internal(k)) =
                    (dst.root, inner, st)
                    && k != CALLEE_SELF
                {
                    let at = run.callee_slot(m, k);
                    m.edge(value, at);
                    continue;
                }
                let base = if inner.is_empty() {
                    run.root(m, dst.root).nodes
                } else {
                    let of = RealmSlot {
                        root: dst.root,
                        steps: Cow::Owned(inner.to_vec()),
                    };
                    run.node(m, &of).into_iter().collect()
                };
                if let RealmSlotStep::FieldArg(i) = st {
                    let idx = run.argument_key(m, *i);
                    for o in base {
                        let site = m.anon_post_site("declared computed store");
                        m.stores[site as usize].key_value = Some(idx);
                        m.cons(
                            idx,
                            Cons::StoreIndexed {
                                o,
                                src: value,
                                site,
                                shape: 0,
                                region: run.throws(m),
                            },
                        );
                    }
                    continue;
                }
                // `strkey(this)` (a Web Storage item, perry-runtime
                // web_storage.rs `sync_named_property`): the String
                // ToString(value) makes, under any String key but an own
                // member name of the declaring method's prototype (the
                // runtime's reserved names: Storage.prototype's members and
                // its `length`); never the value itself.
                let (key, value) = match st {
                    RealmSlotStep::StrKey => {
                        let holder = run.name.rsplit_once('.').map_or("", |(h, _)| h);
                        let names: Vec<String> = super::members::realm_entry(holder)
                            .map(|e| {
                                e.own
                                    .iter()
                                    .filter(|p| !p.symbol)
                                    .map(|p| p.key.to_string())
                                    .collect()
                            })
                            .unwrap_or_default();
                        let s = m.node_l("native-strkey");
                        m.add_prim(s, crate::model::prim::STR);
                        (Key::Any(m.except_shape(names)), s)
                    }
                    _ => (step_key(m, st), value),
                };
                // The runtime's own [[Set]] (no program store site: rule
                // EE-STORE escapes a map only a program stores as an
                // `_events`, `native_protocol::ee_store`).
                for n in base {
                    let site = m.anon_birth_site("declared store");
                    m.cons(
                        n,
                        Cons::Store {
                            key,
                            src: value,
                            site,
                            region: run.throws(m),
                        },
                    );
                }
            }
            RealmEffect::Stores {
                src,
                dst,
                interface,
            } => {
                // A store into the receiver's elements writes the Array.
                if let (RealmSlotRoot::This, Some(t)) = (dst.root, run.t) {
                    m.arr_written(t);
                    m.len_event(t, run.call, true);
                }
                let v = match (src, interface) {
                    // Slot sources keep their spread when no conversion is requested.
                    (RealmOperand::Slot(s), None) => run.slot(m, s),
                    (_, interface) => {
                        let value = run.operand(m, src);
                        let kept = match interface {
                            Some(i) => crate::host::effects::is(m, value, i),
                            None => value,
                        };
                        Vals {
                            nodes: vec![kept],
                            spread: Vec::new(),
                        }
                    }
                };
                // Rule W10-IDX: a store into the receiver's elements is a
                // [[Set]] under an index key (`Model::array_like_put`),
                // never one under any String key of a receiver that keeps
                // no elements in its any-key field.
                let d = match (dst.root, &*dst.steps, run.t) {
                    (RealmSlotRoot::This, [RealmSlotStep::Elems], Some(t)) => {
                        Some(m.array_like_put(t))
                    }
                    _ => {
                        let writing = std::mem::replace(&mut run.writing, true);
                        let d = run.node(m, dst);
                        run.writing = writing;
                        d
                    }
                };
                held(m, run, dst, &v);
                if let Some(d) = d {
                    flow(m, &v, d);
                }
            }
            RealmEffect::Throws(o) => {
                let error = run.operand(m, o);
                m.edge(error, run.c.region);
            }
            RealmEffect::Returns(o) => {
                let o = native_exact_result(m, run.name, &run.c, o);
                run.returns(m, o)
            }
            RealmEffect::Open => unreachable!("interpretable() refused open"),
        }
    }
}

/// The one member of the declared result union `o` a call `c` of realm
/// function `name` returns, when its arguments fix it: node's fs
/// readFileSync, readlinkSync, realpathSync and mkdtempSync return a string
/// for an encoding and a Buffer for `"buffer"` (getOptions; `buffer` is the
/// Buffer encoding). A string literal second argument (a `STRLIT` source,
/// which never holds another value) other than `"buffer"` picks the string,
/// `"buffer"` the Buffer. No second argument leaves the default encoding:
/// readFileSync's is `null`, a Buffer; a path's is `utf8`, a string (node
/// lib/fs.js; src/node_file.cc ParseEncoding with default UTF8). Any other
/// argument keeps the whole union. node's crypto.randomBytes returns
/// its Buffer for one argument and `undefined` for two or more (the callback
/// form, perry-stdlib random.rs: the dispatcher picks the form by the
/// argument count), so a call without a spread argument picks by its count.
pub(super) fn native_exact_result<'o>(
    m: &Model,
    name: &str,
    c: &CallSite,
    o: &'o RealmOperand,
) -> &'o RealmOperand {
    let RealmOperand::Union(us) = o else {
        return o;
    };
    if !c.spread.is_empty() {
        return o;
    }
    if name == "node:crypto.randomBytes" {
        let undefined = c.args.len() >= 2;
        return us
            .iter()
            .find(|u| matches!(u, RealmOperand::Prim(_)) == undefined)
            .unwrap_or(o);
    }
    let default_is_string = match name {
        "node:fs.readFileSync" => false,
        "node:fs.readlinkSync" | "node:fs.realpathSync" | "node:fs.mkdtempSync" => true,
        _ => return o,
    };
    let string = match c.args.get(1) {
        None => default_is_string,
        Some(&n) if m.labels[n as usize] == "STRLIT" => {
            let Some(a) = m
                .str_literals
                .iter()
                .find(|(_, v)| **v == n)
                .map(|(a, _)| *a)
            else {
                return o;
            };
            m.atoms[a as usize] != "buffer"
        }
        Some(_) => return o,
    };
    us.iter()
        .find(|u| matches!(u, RealmOperand::Prim(_)) == string)
        .unwrap_or(o)
}

/// A program [[Set]] of key `key` on `t`, a declared fresh object
/// (`builtins::declared_box`) whose prototype P declares a method storing
/// into `strkey(this)` (`Storage.prototype.setItem`): WebIDL 3.9.2's named
/// property setter, as perry-runtime runs it (web_storage.rs: a String key
/// set on a Storage object is setItem): that method's coercion of the
/// stored argument (ToString: program `toString` / `valueOf` may run) and
/// a String under the key unless it is one of P's own names (the runtime
/// keeps the item off the object then). `None`: no such method; else the
/// key and value the store writes, `None` inside when it writes nothing.
pub(crate) fn strkey_set(
    m: &mut Model,
    t: Tok,
    key: Key,
    src: NodeId,
) -> Option<Option<(Key, NodeId)>> {
    let TokKind::Obj(tm, _) = m.toks[t as usize] else {
        return None;
    };
    let TmplKind::BObj { what, .. } = m.tmpls[tm as usize].kind else {
        return None;
    };
    let holder = super::members::realm_entry(what)?;
    let (entry, arg) = holder.own.iter().find_map(|o| {
        let RealmOwnValue::Reference(r) = o.value else {
            return None;
        };
        let (owner, name) = r.rsplit_once('.')?;
        let e = declared_at(owner, name)?;
        e.effects.iter().find_map(|f| match f {
            RealmEffect::Stores {
                src: RealmOperand::Slot(src),
                dst,
                ..
            } if dst.root == RealmSlotRoot::This
                && matches!(&*dst.steps, [RealmSlotStep::StrKey]) =>
            {
                Some((e, src.root))
            }
            _ => None,
        })
    })?;
    for f in entry.effects.iter() {
        if let RealmEffect::Coerce { slot, protocol: p } = f
            && slot.root == arg
            && slot.steps.is_empty()
        {
            let reason = m.reason(&format!("{} coerces its {}", entry.name, slot_text(slot)));
            let proto = protocol(*p);
            m.cons(
                src,
                Cons::Implicit {
                    reason,
                    proto,
                    region: m.thrown,
                },
            );
        }
    }
    let names: Vec<String> = holder
        .own
        .iter()
        .filter(|o| !o.symbol)
        .map(|o| o.key.to_string())
        .collect();
    let key = match key {
        Key::Named(a) if names.iter().any(|n| *n == m.atoms[a as usize]) => return Some(None),
        Key::Named(a) => Key::Named(a),
        Key::Any(_) => Key::Any(m.except_shape(names)),
    };
    let s = m.node_l("native-strkey");
    m.add_prim(s, crate::model::prim::STR);
    Some(Some((key, s)))
}

/// Rule R-HELD (i): a value a declared body keeps in runtime-held state (a
/// `pool(..)`, or an internal slot `islot(..)`) that no declaration names
/// except as a store destination is the runtime's from then on: code no
/// declaration describes may call it (a cluster dispatch, the event loop).
/// It escapes, as `escapes(slot)` does (DECISIONS 225: an escaped function
/// runs with unknown arguments). A key some declaration names (a `calls`
/// callee, an argument, a read or returned value) is one whose synchronous
/// runtime callers declare their calls (`perry-gc-effects held`, R-HELD
/// (ii)), so the model sees them and nothing escapes here.
fn held(m: &mut Model, run: &Run, dst: &RealmSlot, v: &Vals) {
    let Some(key) = held_key(dst) else {
        return;
    };
    if held_named(key) {
        return;
    }
    let reason = m.reason(&format!(
        "{} keeps its {} in runtime-held state no declaration reads",
        run.name,
        slot_text(dst)
    ));
    for &n in &v.nodes {
        m.sink_node(n, reason);
    }
    if !v.spread.is_empty() {
        let n = m.node_l("native-held");
        flow(
            m,
            &Vals {
                nodes: vec![],
                spread: v.spread.clone(),
            },
            n,
        );
        m.sink_node(n, reason);
    }
}

/// Whether a declaration names held key `key` outside a store destination
/// (`held_uses`): a runtime realm declaration or a host provider's; every
/// provider pool counts as named. The solver's own model of host process
/// events reads `[[ProcessEvent]]` (`Model::process_event`, gen.rs): it
/// counts as a reader until a declaration describes process event delivery.
fn held_named(key: HeldKey<'_>) -> bool {
    use std::collections::HashSet;
    static RUNTIME: std::sync::OnceLock<HashSet<HeldKey<'static>>> = std::sync::OnceLock::new();
    if key == HeldKey::Internal("ProcessEvent") {
        return true;
    }
    let runtime = RUNTIME.get_or_init(|| {
        let mut out = HashSet::new();
        for e in crate::native_effects::realm() {
            held_uses(e.effects, &mut |k| {
                out.insert(k);
            });
        }
        out
    });
    if runtime.contains(&key) {
        return true;
    }
    let Some(h) = crate::host::current() else {
        return false;
    };
    // A provider pool (`<provider>:<what>`) is the provider's own state: its
    // manifest is the declaration of record for every call the provider
    // makes (HOSTSURF), and no runtime graph exists for `held` to check.
    if matches!(key, HeldKey::Pool(p) if !perry_hir::realm_manifest::runtime_pool(p)) {
        return true;
    }
    let mut named = false;
    for e in h.entries() {
        held_uses(e.effects, &mut |k| named |= k == key);
    }
    named
}

pub(super) fn slot_text(s: &RealmSlot) -> String {
    let mut out = match s.root {
        RealmSlotRoot::LastArg => "last_arg".to_string(),
        RealmSlotRoot::This => "this".to_string(),
        RealmSlotRoot::Arg(i) => format!("arg({i})"),
        RealmSlotRoot::Rest(i) => format!("rest({i})"),
        RealmSlotRoot::Result => "result".to_string(),
        RealmSlotRoot::Local(i) => format!("local({i})"),
        RealmSlotRoot::Returned(i) => format!("returned({i})"),
        RealmSlotRoot::Thrown(i) => format!("thrown({i})"),
        RealmSlotRoot::Callee => "callee".to_string(),
        RealmSlotRoot::Native(p) => format!("native({})", p.0),
        RealmSlotRoot::Pool(p) => format!("pool({})", p.0),
    };
    for st in s.steps.iter() {
        out = match st {
            RealmSlotStep::Elems => format!("elems({out})"),
            RealmSlotStep::Got => format!("got({out})"),
            RealmSlotStep::Iterated => format!("iterated({out})"),
            RealmSlotStep::OwnValues => format!("values({out})"),
            RealmSlotStep::StrKey => format!("strkey({out})"),
            RealmSlotStep::Proto => format!("proto({out})"),
            RealmSlotStep::Field(k) => format!("field({out}, {k})"),
            RealmSlotStep::FieldSymbol(i) => format!("field({out}, symbol({i}))"),
            RealmSlotStep::FieldArg(i) => format!("field({out}, arg({i}))"),
            RealmSlotStep::Internal(k) => format!("islot({out}, {k})"),
        };
    }
    out
}

/// Switch of the URL mapping in `fresh`: `PERRY_FACTS_URLFRESH=0` off.
pub(super) fn url_fresh_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("PERRY_FACTS_URLFRESH").as_deref() != Ok("0"))
}

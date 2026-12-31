//! PROXY2: `new Proxy( t, h )` (ECMA-262 10.5.14 ProxyCreate) is a Proxy
//! exotic object: `TokKind::Proxy`, one per birth context of the call (as a
//! bound function, `builtins/collections/function_proto.rs`). Its target and handler are
//! its own nodes, which every call that makes it feeds.
//!
//! The token reaches no rule but `proxy_apply` (the one hook in
//! `apply_tokens`). [[Get]] (10.5.8), [[Set]] (10.5.9), [[HasProperty]]
//! (10.5.7) and [[Delete]] (10.5.10) read their trap from `h` with the
//! ordinary [[Get]] (GetMethod 7.3.11: the named read of `h`, so a trap
//! stored later or a handler chosen at run time is in the read values),
//! call it with `this = h` and the spec arguments. Rule R-PX-ARM: the
//! operation is forwarded to `t` only while that trap read may hold a value
//! the forward arm is taken for (`proxy_forward`): `undefined`, `null`, or a
//! value the runtime calls no closure for (proxy/get.rs: `is_callable(trap)`
//! else forward).
//! The trap's result is the operation's result; the invariant checks
//! (10.5.8 step 9, 10.5.7 step 9) may throw a fresh TypeError instead, which
//! runs no program code and carries no program value (the arm of every
//! native TypeError). PROXY4: a test of the value itself (strict equality,
//! ToBoolean, `??`, typeof, ToObject) runs no internal method: the token is
//! an object there like any other. PROXY5: ToPrimitive (and so
//! ToPropertyKey) reads and calls `@@toPrimitive`, `valueOf` and `toString`
//! through [[Get]] with `this` = the Proxy (`proxy_to_primitive`). PROXY7:
//! the runtime's formatter showing the Proxy runs no trap
//! (`proxy_inspect_shown`). PROXY11: SerializeJSONProperty (`JSON.stringify`,
//! the formatter's `%j`) runs the `toJSON` [[Get]], [[OwnPropertyKeys]],
//! [[GetOwnProperty]] and the member [[Get]]s (`proxy_json`); a console
//! argument runs that, ToPrimitive and the unwrapped show (`proxy_inspect`).
//! PXESC: an escape of the token (unknown code, a ⊤ sink, a reflecting
//! runtime helper) runs every trap with unknown operands and escapes the
//! target (`proxy_escape`); a rule with no Proxy model (each named in
//! `proxy_apply`) is that escape with the rule in its reason, its result
//! unknown. Nothing holds the target as E9. PXPROTO2: GetIterator( p )
//! reads `@@iterator` with p.[[Get]] and calls it with `this` = p.
//! PX-ITER-SELF: the Proxy is never its own iterator (`Cons::IterSelf` adds
//! nothing for it; ECMA-262 7.4.2 reads `next` off the method's result).

use super::*;

mod nt_tail;

/// The HIR form `new Proxy( t, h )` as a `Cons::NewNamed` call: a solver
/// spelling (`#`), never a program name.
pub(crate) const PROXY_NEW: &str = "#proxy-new";

#[derive(Clone, Debug)]
pub struct ProxyRec {
    pub target: NodeId,
    pub handler: NodeId,
    /// The Proxy's operations, one entry per class (`ProxyOp`): what the
    /// first use made (its trap call, its forward to the target), which
    /// every later use of the class joins.
    pub ops: crate::pts::FxHashMap<ProxyOp, NodeId>,
    /// Rule PXCALL: the target may be callable, so the Proxy has a
    /// [[Call]] (`Model::proxy_callable`).
    pub callable: bool,
    /// Calls and accessor definitions waiting for ProxyCreate's [[Call]].
    pub on_callable: Vec<(NodeId, Cons)>,
}

/// An operation class of one Proxy. Each is made once: its trap call and
/// its forward rule on the target exist once per class, and the forward of
/// a target that holds the Proxy (a Proxy of itself, a deep proxy) finds
/// the class it is part of instead of making it again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ProxyOp {
    /// [[Get]] of `key` (with the key node of a computed read) with
    /// Receiver `recv` (the Proxy, or the Proxy that forwarded to it): its
    /// result node, which the trap returns into and the target read feeds.
    Get(Key, NodeId, Tok),
    /// The `set` trap call for `key` with Receiver `recv`: the node of the
    /// values it is passed.
    SetTrap(Key, Tok),
    /// The throw region of the `set` trap call for (`key`, Receiver): what
    /// the trap throws, which reaches the region of every store that ran it.
    SetThrow(Key, Tok),
    /// The forward of one store (`key`, value node, site, Receiver) to the
    /// target.
    SetFwd(Key, NodeId, SiteId, Tok),
    /// Rule PXDEFINE: the `defineProperty` trap call for `key`: the value
    /// node of the descriptors it is passed.
    DefineTrap(Key),
    /// Rule PXDEFINE: its throw region.
    DefineThrow(Key),
    /// Rule PXDEFINE: the `get` (false) / `set` (true) field of the
    /// descriptor object that trap call is passed.
    DefineAcc(Key, bool),
    /// Rule PXDEFP: the forward of one definition's value (`key`, value
    /// node, site) to the target: target.[[DefineOwnProperty]].
    DefineFwd(Key, NodeId, SiteId),
    /// Rule PXDEFP: the forward of a definition's key class
    /// (`Cons::DefineKey`: key, data) to the target.
    DefineKey(Atom, bool),
    /// Rule PXDEFP: the forward of one accessor a definition installs
    /// (key, function, setter) to the target.
    AccFwd(Atom, Tok, bool),
    /// Rule PXDEFP: the forward of a hard operation to the target.
    HardFwd(Hard),
    /// Rule PXAPPLY: the [[Call]] of one call site: its `this` node.
    Apply(CallId),
    /// Rule PXAPPLY: the [[Construct]] of one call site with its newTarget
    /// node (`NO_NODE`: `new`, the Proxy itself; else Reflect.construct's).
    Construct(CallId, NodeId),
    /// The [[Construct]] a forward of root call `CallId` (`CallSite::fwd_of`)
    /// makes here: the node of every newTarget those forwards pass.
    ConstructFwd(CallId),
    /// Rule PXNEWT: GetPrototypeFromConstructor(p) (10.1.14): the objects
    /// p.[[Get]]("prototype") returns, or the realm's default prototype.
    NtProto,
    /// Rule PXAPPLY: the receivers of the `ThisTo` relays.
    ThisTo,
    /// [[HasProperty]] of `key` (with its key node): trap and forward.
    Has(Key, NodeId),
    /// [[GetOwnProperty]] of `key` (with its key node): trap and forward.
    OwnProp(Key, NodeId),
    /// The `deleteProperty` trap call for `key`.
    DelTrap(Atom),
    /// Rule PXPROTO: the `setPrototypeOf` trap call and the forward of one
    /// prototype value node.
    SetProto(NodeId),
    /// [[OwnPropertyKeys]] alone: the `ownKeys` trap and the target's own.
    KeysTrap,
    /// The forward of one delete (`key`, its reason) to the target.
    DelFwd(Atom, u32),
    /// [[OwnPropertyKeys]] and [[GetOwnProperty]] of every key: the
    /// `ownKeys` / `getOwnPropertyDescriptor` traps and the target's own.
    OwnKeys,
    /// [[GetPrototypeOf]] (10.5.1): the `getPrototypeOf` trap and the
    /// forward, its result node (`proxy_proto_trap`).
    ProtoTrap,
    /// for-in's walk on from the Proxy's prototype (`proxy_own_keys`).
    ProtoWalk,
    /// Rule PXINV: [[IsExtensible]] (10.5.3): the `isExtensible` trap and
    /// the forward.
    IsExt,
    /// Rule PXINV: the invariant checks of one operation class on the
    /// target (`proxy_inv`): target.[[GetOwnProperty]] of (key, key node)
    /// and IsExtensible(target).
    Inv(Key, NodeId, bool),
    /// Rule PXINV: the `deleteProperty` trap call and the forward of a
    /// delete under the computed key value `idx` (`Cons::DeleteIdx`).
    DelIdx(NodeId),
    /// Rule PXCALL: the `ProxyCallee` rule of the called Proxy (the id) on
    /// this Proxy's target: a Proxy is callable when its target is.
    Callee(u32),
    /// One `__lookupGetter__` / `__lookupSetter__` call on the Proxy
    /// (`proxy_annexb_lookup`): its traps and its forward.
    Lookup(CallId),
    /// Rule PXCHAIN: the receivers of the operations that reach the Proxy
    /// on a prototype chain (`Cons::ChainRecv`): its node.
    ChainRecv,
    /// Rule PXCHAIN: [[Get]] reaching the Proxy on a chain, the chain value
    /// node it feeds (`Cons::ChainUnion`): trap and forward.
    ChainGet(NodeId),
    /// Rule PXCHAIN: one per-receiver walk (`Cons::Chain`) reaching the
    /// Proxy: its traps (a lookup) and its forward.
    ChainWalk(Tok, Key, ChainAct),
    /// Rule PXCHAIN: an accessor holder walk (`Cons::HolderStep`, its pass
    /// node) reaching the Proxy: its forward.
    Holders(Key, NodeId),
    /// Rule PXCHAIN: a prototype closure (`Cons::ProtoClosure`, its node)
    /// holding the Proxy: its forward.
    Closure(NodeId),
    /// Rule PXCHAIN: the `set` trap call for `key` reached on a chain: the
    /// node of the values it is passed.
    ChainSetTrap(Key),
    /// Rule PXCHAIN: the throw node of that trap call.
    ChainSetThrow(Key),
    /// Rule PXCHAIN: one receiver's [[Set]] of `key` reaching the Proxy.
    ChainSet(Tok, Key),
    /// Rule PXCHAIN: a receiver's read or call under a computed key that
    /// may be an index (`Cons::PlainKey`) reaching the Proxy.
    Plain(Tok, ChainAct),
    /// Rule PXESC: the Proxy reached unknown code (`proxy_escape`).
    Escape,
    /// Rule PXOWN: the node of the `getOwnPropertyDescriptor` trap's
    /// results for any key (`proxy_own_props`).
    OwnDesc,
    /// Rule PXOWN: one copy of the own properties (CopyDataProperties)
    /// into the targets node at a site: its stores.
    Copy(NodeId, SiteId),
    /// Rule PXOWN: Array.from's array-like read of the Proxy into one node.
    FromLike(NodeId),
    /// Rule PXOWN: the descriptor values one getOwnPropertyDescriptor(s)
    /// node takes: the trap result's fields and the forward.
    Descriptor(Option<Key>, [NodeId; 3]),
    /// The trap result for a singular descriptor query under this key.
    DescriptorResult(Key),
    /// Rule PXTRAP: one definition of `key` on the objects of the node by
    /// the Proxy as its descriptor (`Cons::DefineDesc`).
    DefineDesc(NodeId, Atom),
    /// Rule R-PX-ARM: the read of the trap named by the atom that chooses
    /// the arm of its internal method (`proxy_arm`): its node.
    Arm(Atom),
    /// Rule R-PX-ARM: the target as the forward arm of the internal
    /// methods of one or two traps sees it (`proxy_forward`): its node.
    Forward(Atom, Atom),
    /// Rule R-PX-ARM: a value node as the forward arm of one trap's
    /// internal method passes it on (`proxy_forward_value`): its node.
    ForwardValue(Atom, NodeId),
}

/// The negative control `Model::proxy_fwd_sabotage` joins the forwards again
/// at this many call sites: a solve that no limit stops still ends.
pub(crate) const PROXY_FWD_CUT_CALLS: usize = 2_000_000;

impl Model {
    /// `new Proxy( t, h )` at `call`: the Proxy object of the call's birth
    /// context, its parts fed by this call's arguments.
    pub(crate) fn proxy_new(&mut self, call: CallId) {
        // A summary body's own call: its instances make the Proxy (as
        // `Deferred::Construct`); the body's operands are its markers.
        if self.sum.templates.contains(&call) {
            return;
        }
        let c = self.calls[call as usize].clone();
        let key = self.birth_ctx(call);
        let p = match self.proxy_index.get(&key) {
            Some(&p) => p,
            None => {
                let target = self.node_l("proxy-target");
                let handler = self.node_l("proxy-handler");
                let p = self.proxies.len() as u32;
                self.proxies.push(ProxyRec {
                    target,
                    handler,
                    ops: Default::default(),
                    callable: false,
                    on_callable: Vec::new(),
                });
                self.proxy_index.insert(key, p);
                p
            }
        };
        let rec = &self.proxies[p as usize];
        for (i, n) in [rec.target, rec.handler].into_iter().enumerate() {
            match c.arg(i) {
                Some(&a) => self.edge(a, n),
                // ProxyCreate step 1-2: a missing argument is `undefined`,
                // a TypeError: no object is made, nothing runs.
                None => return,
            }
        }
        for &s in &c.spread {
            let r = self.reason("new Proxy with spread arguments");
            self.sink_node(s, r);
        }
        let t = self.tok(TokKind::Proxy(p));
        self.add_tok(c.ret, t);
    }

    /// Rule PXESC: Proxy `p` reaches unknown code (an escape, a ⊤ sink, a
    /// reflecting runtime helper): that code may run every internal method
    /// of it (ECMA-262 10.5.1-10.5.13) with operands of its own. Each trap
    /// runs as the operation calls it: `this` = the handler, the target its
    /// first argument, the key any String or Symbol (ToPropertyKey's), each
    /// other operand (a value, a descriptor, a Receiver, a thisArgument, an
    /// argument list, a newTarget) unknown, and its result goes back to that
    /// code. Each forward is the same internal method of the target with
    /// those operands, which is the target's own escape: the target
    /// escapes (a Proxy target runs this rule in turn). Once per Proxy.
    pub(crate) fn proxy_escape(&mut self, p: u32, reason: u32) {
        if self.proxy_made(p, ProxyOp::Escape) {
            return;
        }
        let t = self.proxies[p as usize].target;
        let unk = self.node_l("proxy-escape-operand");
        self.add_top(unk, |m| {
            format!(
                "operand of an escaped Proxy's trap: {}",
                m.reasons[reason as usize]
            )
        });
        self.add_prim(unk, prim::ALL);
        let k = self.proxy_key_arg(Key::any(), NO_NODE);
        let ret = self.node_l("proxy-escape-ret");
        self.sink_node(ret, reason);
        let any = Some(Key::any());
        let traps: [(&str, Option<Key>, Vec<NodeId>); 13] = [
            ("getPrototypeOf", None, vec![t]),
            ("setPrototypeOf", None, vec![t, unk]),
            ("isExtensible", None, vec![t]),
            ("preventExtensions", None, vec![t]),
            ("getOwnPropertyDescriptor", any, vec![t, k]),
            ("defineProperty", any, vec![t, k, unk]),
            ("has", any, vec![t, k]),
            ("get", any, vec![t, k, unk]),
            ("set", any, vec![t, k, unk, unk]),
            ("deleteProperty", any, vec![t, k]),
            ("ownKeys", None, vec![t]),
            ("apply", None, vec![t, unk, unk]),
            ("construct", None, vec![t, unk, unk]),
        ];
        for (name, key, args) in traps {
            self.proxy_trap(p, name, key, args, ret);
        }
        self.sink_node(t, reason);
    }

    /// The key argument a trap receives: ToPropertyKey's result (a String
    /// or a Symbol). Named: that string (or the well-known symbol); else any
    /// string or symbol. A computed key's value is never passed itself: a
    /// Number index reaches the trap as its string (`p[2]` passes `"2"`).
    ///
    /// Rule PX-KEY-NUM (ECMA-262 10.5.5-10.5.10: each trap gets P itself;
    /// 7.1.19 ToPropertyKey of a Number is its ToString, 6.1.6.1.20, a
    /// canonical numeric String, 7.1.21): the key of a Number-keyed access
    /// is a String of the Number key's names (`number_key_strs`), never a
    /// Symbol and never a name such as "join" or "length". A computed read
    /// under it in the trap (`t[k]`, `Reflect.get( t, k, r )`) is an element
    /// read, not a read of every member of the target's chain. A computed
    /// key node gives its key per value (monotone): a String or a Symbol
    /// is itself (with its entries, its identity), a Number its text, any
    /// other primitive (`guard::KEY_COERCED`) its ToString, some String,
    /// and an object (`guard::KEY_OBJECT`) some String or Symbol. Negative
    /// control `PERRY_FACTS_SABOTAGE=px_key_num`: any String or Symbol.
    fn proxy_key_arg(&mut self, key: Key, idx: NodeId) -> NodeId {
        let k = self.node_l("proxy-key");
        if idx != NO_NODE {
            if self.px_key_num_sabotage {
                self.add_prim(k, prim::STR | prim::SYMBOL);
                return k;
            }
            self.cons(
                idx,
                Cons::TypeIs {
                    mask: prim::STR | prim::SYMBOL,
                    unknown: true,
                    dst: k,
                },
            );
            let num = self.node_l("proxy-key-number");
            let names = self.number_key_strs();
            self.add_s(num, &[], prim::STR, names);
            self.cons(
                idx,
                Cons::Guard {
                    test: crate::model::guard::IS_NUM,
                    from: num,
                    dst: k,
                },
            );
            // `undefined`, `null`, a Boolean, a BigInt: the key is the
            // value's ToString (7.1.19 step 3), a String.
            let coerced = self.node_l("proxy-key-coerced");
            self.add_prim(coerced, prim::STR);
            self.cons(
                idx,
                Cons::Guard {
                    test: crate::model::guard::KEY_COERCED,
                    from: coerced,
                    dst: k,
                },
            );
            // An object: what its ToPrimitive returns (7.1.19 step 1).
            let object = self.node_l("proxy-key-object");
            self.add_prim(object, prim::STR | prim::SYMBOL);
            self.cons(
                idx,
                Cons::Guard {
                    test: crate::model::guard::KEY_OBJECT,
                    from: object,
                    dst: k,
                },
            );
            return k;
        }
        let number = !self.px_key_num_sabotage
            && (key == Key::Any(self.number_key_shape())
                || self.is_elem_key(key)
                || self.is_digits_key(key));
        if number {
            let names = self.number_key_strs();
            self.add_s(k, &[], prim::STR, names);
            return k;
        }
        match key {
            // Rule PX-KEY-SYM (ECMA-262 7.1.19: ToPropertyKey keeps a
            // Symbol; 10.5.8 step 7 passes P itself): a Symbol-keyed access
            // passes the Symbol, with the identity its key names (rule
            // SYM-ID, `Node::syms`, as `Gen::symbol_kids` gives
            // `Symbol.iterator`), never a String. A String entry beside a
            // Symbol of unknown identity made a computed read under P in
            // the trap read every member of a builtin chain (`family_any`).
            Key::Named(a)
                if self.atoms[a as usize].starts_with(builtins::WK_PREFIX)
                    || self.atoms[a as usize].starts_with(crate::model::SF_PREFIX)
                    || self.atoms[a as usize].starts_with(crate::model::SY_PREFIX) =>
            {
                let syms = self.str_set(&[a]);
                self.add_sy(k, &[], prim::SYMBOL, STRS_NONE, syms);
            }
            // A constant index (`[[Index i]]`, rule R-NUM-KEY: the store or
            // read of the one Number `i`) is the key ToString( i ), its
            // decimal digits (7.1.19, 6.1.6.1.20): the trap gets that
            // String, never the internal name of the slot.
            Key::Named(a) if self.index_slot_atom(a).is_some() => {
                let i = self.index_slot_atom(a).unwrap_or(0);
                let digits = self.atom(&i.to_string());
                let s = self.str_set(&[digits]);
                self.add_s(k, &[], prim::STR, s);
            }
            // The String and its one entry arrive together, as at a string
            // literal (`Gen::str_literal`): a String added without an entry
            // is any string (`Model::add_s`), which no later join narrows.
            Key::Named(a) => {
                let s = self.str_set(&[a]);
                self.add_s(k, &[], prim::STR, s);
            }
            Key::Any(s) if self.symbol_only_shape(s) => self.add_prim(k, prim::SYMBOL),
            Key::Any(s) if !self.overlaps_global_symbol(Key::Any(s)) => self.add_prim(k, prim::STR),
            Key::Any(_) => self.add_prim(k, prim::STR | prim::SYMBOL),
        }
        k
    }

    /// Call the trap `name` of Proxy `p` with `this = handler` and `args`,
    /// its result into `ret`, what it throws into the shared thrown cell.
    /// `key`: the access's key when 10.5.x passes the trap P (rule PXGET:
    /// the trap runs per key shape), `None` for a trap without one.
    fn proxy_trap(&mut self, p: u32, name: &str, key: Option<Key>, args: Vec<NodeId>, ret: NodeId) {
        let thrown = self.thrown;
        self.proxy_trap_in(p, name, key, args, ret, thrown);
    }

    /// `proxy_trap` with what the trap throws into `region`.
    fn proxy_trap_in(
        &mut self,
        p: u32,
        name: &str,
        key: Option<Key>,
        args: Vec<NodeId>,
        ret: NodeId,
        region: NodeId,
    ) {
        let h = self.proxies[p as usize].handler;
        let trap = self.node_l("proxy-trap");
        let a = self.atom(name);
        self.cons(
            h,
            Cons::Load {
                key: Key::Named(a),
                dst: trap,
                region: self.read_region(),
            },
        );
        let call = self.calls.len() as CallId;
        self.calls.push(CallSite {
            arg_list: crate::model::ArgList::Complete,
            ordered_spreads: Vec::new(),
            first_arg_fixed: true,
            spread_pos: None,
            this: ThisArg::Node(h),
            args,
            spread: vec![],
            ret,
            site: 0,
            region,
            fwd_of: None,
            own_to: None,
        });
        if let Some(k) = key {
            let sh = match k {
                Key::Named(a) => a,
                Key::Any(_) => crate::summary::TRAP_ANY,
            };
            self.sum.trap_shape.insert(call, sh);
        }
        self.why_mint(call, None, u32::MAX);
        self.cons(trap, Cons::Call { call });
    }

    /// The `receiver` argument of a trap: the Receiver `recv` of the
    /// operation (10.5.8, 10.5.9).
    fn proxy_recv(&mut self, recv: Tok) -> NodeId {
        let r = self.node_l("proxy-recv");
        self.add_tok(r, recv);
        r
    }

    /// Whether Proxy `p` has made the class `op`, and enter it (`NO_NODE`
    /// for a class without a node of its own).
    fn proxy_made(&mut self, p: u32, op: ProxyOp) -> bool {
        self.proxies[p as usize].ops.insert(op, NO_NODE).is_some()
    }

    /// Rule R-PX-ARM: the node of `trap = ? GetMethod( handler, name )`
    /// (ECMA-262 10.5.1 step 5 and the same step of 10.5.2 - 10.5.13;
    /// 7.3.11) of Proxy `p`: the named read on the handler node, so every
    /// handler the Proxy may have, an inherited trap, a later store or
    /// delete and a store under an unknown key are in it, a missed read as
    /// `undefined`, an unknown handler as ⊤. Once per (Proxy, trap).
    fn proxy_arm(&mut self, p: u32, name: &str) -> NodeId {
        let a = self.atom(name);
        if let Some(&n) = self.proxies[p as usize].ops.get(&ProxyOp::Arm(a)) {
            return n;
        }
        let n = self.node_l("proxy-arm");
        self.proxies[p as usize].ops.insert(ProxyOp::Arm(a), n);
        let h = self.proxies[p as usize].handler;
        let thrown = self.thrown;
        self.cons(
            h,
            Cons::Load {
                key: Key::Named(a),
                dst: n,
                region: thrown,
            },
        );
        n
    }

    /// Rule R-PX-ARM: a Proxy internal method takes ONE arm, chosen by its
    /// trap read (10.5.8 step 6: "If trap is undefined, return ?
    /// target.[[Get]]( P, Receiver )", and the same step of every other
    /// internal method; otherwise the trap is called and the method of the
    /// target does not run). The node the forward arm of the internal
    /// method of trap `name` runs on: it holds the target's values once the
    /// trap read holds a value the forward is made for
    /// (`guard::PX_FORWARD`), and none before. A forward is a rule on this
    /// node: its result and its effects on the target (a store, a
    /// definition, a delete, the target's accessors and its call) exist
    /// only with that value. The trap node only grows, so the arm, once
    /// open, stays open, and no answer rests on a trap not seen yet. The
    /// invariant checks (rule PXINV) read the target itself.
    /// `also`: a second trap whose forward the same rule on the target
    /// stands for; the arm is open with either. Negative control
    /// `PERRY_FACTS_SABOTAGE=px_arm`: the target itself, both arms always.
    pub(super) fn proxy_forward(&mut self, p: u32, name: &str, also: Option<&str>) -> NodeId {
        let t = self.proxies[p as usize].target;
        if self.px_arm_sabotage {
            return t;
        }
        let a = self.atom(name);
        let b = also.map_or(a, |n| self.atom(n));
        let op = ProxyOp::Forward(a, b);
        if let Some(&n) = self.proxies[p as usize].ops.get(&op) {
            return n;
        }
        let n = self.node_l("proxy-fwd");
        self.proxies[p as usize].ops.insert(op, n);
        for name in std::iter::once(name).chain(also) {
            let arm = self.proxy_arm(p, name);
            self.cons(
                arm,
                Cons::Guard {
                    test: crate::model::guard::PX_FORWARD,
                    from: t,
                    dst: n,
                },
            );
        }
        n
    }

    /// Rule R-PX-ARM: the values of `src` as the forward arm of the
    /// internal method of trap `name` hands them on (`proxy_forward`).
    fn proxy_forward_value(&mut self, p: u32, name: &str, src: NodeId) -> NodeId {
        if self.px_arm_sabotage || src == NO_NODE {
            return src;
        }
        let a = self.atom(name);
        let op = ProxyOp::ForwardValue(a, src);
        if let Some(&n) = self.proxies[p as usize].ops.get(&op) {
            return n;
        }
        let n = self.node_l("proxy-fwd-value");
        self.proxies[p as usize].ops.insert(op, n);
        let arm = self.proxy_arm(p, name);
        self.cons(
            arm,
            Cons::Guard {
                test: crate::model::guard::PX_FORWARD,
                from: src,
                dst: n,
            },
        );
        n
    }

    /// Rule PXINV: the internal methods an operation's invariant checks
    /// (ECMA-262 10.5.x, after the trap returns) call on the target:
    /// target.[[GetOwnProperty]](P) (`own`: the key and its key node) and
    /// IsExtensible(target) (`ext`). On an ordinary target they run no code;
    /// a Proxy target runs its `getOwnPropertyDescriptor` / `isExtensible`
    /// trap and its own checks (`Cons::OwnProp`, `Cons::Meta`). Once per
    /// (Proxy, checks).
    fn proxy_inv(&mut self, p: u32, own: Option<(Key, NodeId)>, ext: bool) {
        if let Some((key, idx)) = own
            && !self.proxy_made(p, ProxyOp::Inv(key, idx, false))
        {
            let t = self.proxies[p as usize].target;
            self.cons(t, Cons::OwnProp { key, idx });
        }
        if ext && !self.proxy_made(p, ProxyOp::Inv(Key::any(), NO_NODE, true)) {
            let t = self.proxies[p as usize].target;
            let reason = self.reason("Proxy invariant check: IsExtensible(target)");
            self.cons(
                t,
                Cons::Meta {
                    op: MetaOp::IsExtensible,
                    reason,
                },
            );
        }
    }

    /// Rule PXINV: p.[[IsExtensible]]() (10.5.3): trap `isExtensible( t )`;
    /// step 8 IsExtensible(target), which is also the forward (step 6).
    fn proxy_is_extensible(&mut self, p: u32) {
        if self.proxy_made(p, ProxyOp::IsExt) {
            return;
        }
        let t = self.proxies[p as usize].target;
        let ret = self.node_l("proxy-isextensible-ret");
        self.proxy_trap(p, "isExtensible", None, vec![t], ret);
        self.proxy_inv(p, None, true);
    }

    /// p.[[GetPrototypeOf]]() (10.5.1): trap `getPrototypeOf( t )`, whose
    /// result is an Object or null (step 7: a TypeError otherwise); the
    /// forward target.[[GetPrototypeOf]]() (step 6), also step 11's check
    /// on a non-extensible target, and IsExtensible(target) (step 8). The
    /// result node, made once.
    pub(crate) fn proxy_proto_trap(&mut self, p: u32) -> NodeId {
        if let Some(&n) = self.proxies[p as usize].ops.get(&ProxyOp::ProtoTrap) {
            return n;
        }
        let pn = self.node_l("proxy-getprototypeof");
        self.proxies[p as usize].ops.insert(ProxyOp::ProtoTrap, pn);
        let t = self.proxies[p as usize].target;
        let raw = self.node_l("proxy-getprototypeof-ret");
        self.proxy_trap(p, "getPrototypeOf", None, vec![t], raw);
        self.cons(raw, Cons::Objects { dst: pn });
        self.cons(
            raw,
            Cons::TypeIs {
                mask: prim::NULL,
                unknown: true,
                dst: pn,
            },
        );
        self.proxy_inv(p, None, true);
        // Step 10 (a non-extensible target): target.[[GetPrototypeOf]]()
        // runs with a trap too; its value is the result only forwarded.
        let r = self.reason("Proxy invariant check: target.[[GetPrototypeOf]]");
        self.cons(
            t,
            Cons::Meta {
                op: MetaOp::ProtoOf,
                reason: r,
            },
        );
        let fwd = self.proxy_forward(p, "getPrototypeOf", None);
        self.cons(fwd, Cons::ProtoOf { dst: pn });
        pn
    }

    /// Rule PXPROTO: p.[[SetPrototypeOf]](V) (10.5.2) with V = what `src`
    /// holds (`Object.setPrototypeOf`, `Reflect.setPrototypeOf`, the
    /// `__proto__` setter): trap `setPrototypeOf( t, V )`; the forward
    /// t.[[SetPrototypeOf]](V), the same rule on the target. Once per `src`.
    pub(super) fn proxy_set_proto(&mut self, p: u32, src: NodeId) {
        if self.proxy_made(p, ProxyOp::SetProto(src)) {
            return;
        }
        let t = self.proxies[p as usize].target;
        let ret = self.node_l("proxy-setprototypeof-ret");
        self.proxy_trap(p, "setPrototypeOf", None, vec![t, src], ret);
        // Steps 9-ff: IsExtensible(target), then target.[[GetPrototypeOf]]()
        // compared with V.
        self.proxy_inv(p, None, true);
        let r = self.reason("Proxy invariant check: target.[[GetPrototypeOf]]");
        self.cons(
            t,
            Cons::Meta {
                op: MetaOp::ProtoOf,
                reason: r,
            },
        );
        let fwd = self.proxy_forward(p, "setPrototypeOf", None);
        self.cons(fwd, Cons::ProtoFrom { src });
    }

    /// [[Get]] (10.5.8): trap `get( t, key, receiver )`, and the forward.
    /// The result node of the class (`ProxyOp::Get`): made once, with one
    /// trap call returning into it and one forward read of the target into
    /// it. The class is entered before the forward runs: a target holding
    /// `p` reads into the same node.
    pub(crate) fn proxy_get(&mut self, p: u32, key: Key, idx: NodeId) -> NodeId {
        let recv = self.tok(TokKind::Proxy(p));
        self.proxy_get_r(p, key, idx, recv)
    }

    /// Rule PXRECV: p.[[Get]](P, Receiver) (10.5.8) with Receiver `recv`:
    /// the trap `get( t, key, recv )`, and the forward
    /// target.[[Get]](P, recv) (step 6), the same Receiver: the target's
    /// getters run with `this` = `recv` (`Cons::FwdLoad`), a Proxy target
    /// in turn with `recv`. One class per (key, key node, Receiver).
    fn proxy_get_r(&mut self, p: u32, key: Key, idx: NodeId, recv: Tok) -> NodeId {
        let op = ProxyOp::Get(key, idx, recv);
        if let Some(&g) = self.proxies[p as usize].ops.get(&op) {
            return g;
        }
        let g = self.node_l("proxy-get");
        self.proxies[p as usize].ops.insert(op, g);
        let t = self.proxies[p as usize].target;
        let k = self.proxy_key_arg(key, idx);
        let r = self.proxy_recv(recv);
        self.proxy_trap(p, "get", Some(key), vec![t, k, r], g);
        self.proxy_inv(p, Some((key, idx)), false);
        let fwd = self.proxy_forward(p, "get", None);
        self.cons(
            fwd,
            Cons::FwdLoad {
                key,
                idx,
                dst: g,
                recv,
                region: self.read_region(),
            },
        );
        g
    }

    /// Rule PXRECV: p.[[Set]](P, V, Receiver) (10.5.9) with Receiver
    /// `recv`: trap `set( t, key, V, recv )`, one call per (key, Receiver)
    /// passed every stored value. Step 7 is `? Call( trap, ... )`: what the
    /// trap throws completes this [[Set]], so it reaches the store's own
    /// region (the trap call's region node feeds every store's), never the
    /// program-wide thrown cell. The forward target.[[Set]](P, V, recv)
    /// (step 6) once per store: the target's setters run with `this` =
    /// `recv` (`Cons::FwdStore`), a Proxy target in turn with `recv`.
    fn proxy_set(
        &mut self,
        p: u32,
        key: Key,
        src: NodeId,
        site: SiteId,
        region: NodeId,
        recv: Tok,
    ) {
        let t = self.proxies[p as usize].target;
        let ops = &self.proxies[p as usize].ops;
        let made = ops
            .get(&ProxyOp::SetTrap(key, recv))
            .zip(ops.get(&ProxyOp::SetThrow(key, recv)));
        let (v, throw) = match made.map(|(&v, &throw)| (v, throw)) {
            Some(made) => made,
            None => {
                let v = self.node_l("proxy-set-value");
                let throw = self.node_l("proxy-set-throw");
                self.proxies[p as usize]
                    .ops
                    .insert(ProxyOp::SetTrap(key, recv), v);
                self.proxies[p as usize]
                    .ops
                    .insert(ProxyOp::SetThrow(key, recv), throw);
                let k = self.proxy_key_arg(key, NO_NODE);
                let r = self.proxy_recv(recv);
                let ret = self.node_l("proxy-set-ret");
                self.proxy_trap_in(p, "set", Some(key), vec![t, k, v, r], ret, throw);
                self.proxy_inv(p, Some((key, NO_NODE)), false);
                (v, throw)
            }
        };
        self.edge(src, v);
        self.edge(throw, region);
        if !self.proxy_made(p, ProxyOp::SetFwd(key, src, site, recv)) {
            let fwd = self.proxy_forward(p, "set", None);
            self.cons(
                fwd,
                Cons::FwdStore {
                    key,
                    src,
                    site,
                    region,
                    recv,
                },
            );
        }
    }

    /// [[GetOwnProperty]] (10.5.5) of `key` (key node `idx`): trap
    /// `getOwnPropertyDescriptor( t, key )`, and the forward. The class
    /// (`ProxyOp::OwnProp`) is the caller's. The trap result is read only
    /// by ToPropertyDescriptor (step 9, 6.2.6.5: HasProperty and Get of its
    /// six fields, getters run) and handed to no code; a result that is
    /// neither an Object nor `undefined` throws a realm TypeError (step 7).
    /// What a descriptor hands out (`value`, `get`, `set`) is
    /// `Cons::OwnDescValues` / `Cons::OwnDescAcc`'s.
    fn proxy_own_prop(&mut self, p: u32, key: Key, idx: NodeId) -> NodeId {
        let t = self.proxies[p as usize].target;
        let k = self.proxy_key_arg(key, idx);
        let ret = self.node_l("proxy-gopd-ret");
        let r = self.reason("Proxy getOwnPropertyDescriptor trap result");
        self.proxy_trap(p, "getOwnPropertyDescriptor", Some(key), vec![t, k], ret);
        self.proxy_result_reads(
            ret,
            &[
                "enumerable",
                "configurable",
                "value",
                "writable",
                "get",
                "set",
            ],
            false,
            r,
        );
        self.cons(t, Cons::OwnProp { key, idx });
        self.proxy_inv(p, None, true);
        ret
    }

    /// Rule PXDEFINE: p.[[DefineOwnProperty]](key, desc) (10.5.6) with a
    /// data descriptor whose [[Value]] is `value`: trap `defineProperty( t,
    /// key, descObj )` (step 8: descObj = FromPropertyDescriptor(desc),
    /// `builtins::trap_descriptor`), one call per key passed every value,
    /// its throw into `region`; then (step 10) target.[[GetOwnProperty]](key)
    /// and, without a trap (step 7), target.[[DefineOwnProperty]](key, desc):
    /// the same rules on the target (`Cons::OwnProp`, `Cons::DefineOwn`).
    fn proxy_define(&mut self, p: u32, key: Key, value: NodeId, region: NodeId) {
        let ops = &self.proxies[p as usize].ops;
        let made = ops
            .get(&ProxyOp::DefineTrap(key))
            .zip(ops.get(&ProxyOp::DefineThrow(key)));
        let (v, throw) = match made.map(|(&v, &throw)| (v, throw)) {
            Some(made) => made,
            None => {
                let v = self.node_l("proxy-define-value");
                let throw = self.node_l("proxy-define-throw");
                self.proxies[p as usize]
                    .ops
                    .insert(ProxyOp::DefineTrap(key), v);
                self.proxies[p as usize]
                    .ops
                    .insert(ProxyOp::DefineThrow(key), throw);
                let t = self.proxies[p as usize].target;
                let k = self.proxy_key_arg(key, NO_NODE);
                let d = self.node_l("proxy-define-desc");
                let ret = self.node_l("proxy-define-ret");
                self.proxy_trap_in(p, "defineProperty", Some(key), vec![t, k, d], ret, throw);
                let call = (self.calls.len() - 1) as CallId;
                let dt = builtins::trap_descriptor(self, call, v);
                self.add_tok(d, dt);
                for (name, setter) in [("get", false), ("set", true)] {
                    let a = self.atom(name);
                    let f = self.field(dt, a);
                    self.proxies[p as usize]
                        .ops
                        .insert(ProxyOp::DefineAcc(key, setter), f);
                }
                self.cons(t, Cons::OwnProp { key, idx: NO_NODE });
                self.proxy_inv(p, None, true);
                let fwd = self.proxy_forward(p, "defineProperty", None);
                self.cons(
                    fwd,
                    Cons::DefineOwn {
                        key,
                        value: v,
                        region: throw,
                    },
                );
                (v, throw)
            }
        };
        if value != NO_NODE {
            self.edge(value, v);
        }
        self.edge(throw, region);
    }

    /// Rule PXDEFP: `Object.defineProperty( p, key, desc )`,
    /// `Reflect.defineProperty`, `Object.defineProperties` (20.1.2.4,
    /// 28.1.3, 20.1.2.3 -> DefinePropertyOrThrow 7.3.8 / ObjectDefine-
    /// Properties): ToPropertyDescriptor ran at the call (the descriptor's
    /// [[Get]]s, `Gen::descriptor_reads`); the definition is
    /// p.[[DefineOwnProperty]](key, Desc) (10.5.6), never a [[Set]]: no
    /// `set` trap runs. The trap is passed FromPropertyDescriptor(Desc), a
    /// new object (`proxy_define`): its `value` is the defined value. The
    /// forward (step 7) is target.[[DefineOwnProperty]](key, Desc): the
    /// same definition on the target (its value at the define site, which
    /// runs no setter, `Model::define_site`).
    fn proxy_define_value(&mut self, p: u32, key: Key, src: NodeId, site: SiteId, region: NodeId) {
        self.proxy_define(p, key, src, region);
        if !self.proxy_made(p, ProxyOp::DefineFwd(key, src, site)) {
            let fwd = self.proxy_forward(p, "defineProperty", None);
            self.cons(
                fwd,
                Cons::Store {
                    key,
                    src,
                    site,
                    region,
                },
            );
        }
    }

    /// Rule PXDEFP: a definition installs accessor `f` under `key` (`*`: a
    /// computed key) on Proxy `p`: the trap's descriptor object has `f` as
    /// its `get` / `set` and no `value` (FromPropertyDescriptor 6.2.6.4:
    /// an accessor descriptor; the field reads `undefined`), and the
    /// forward installs it on the target.
    fn proxy_define_accessor(&mut self, p: u32, key: Atom, f: Tok, setter: bool, from: NodeId) {
        let star = self.atom(crate::STAR_KEY);
        let k = match key == star {
            true => Key::any(),
            false => Key::Named(key),
        };
        let thrown = self.thrown;
        self.proxy_define(p, k, NO_NODE, thrown);
        let v = self.proxies[p as usize].ops[&ProxyOp::DefineTrap(k)];
        self.add_prim(v, prim::UNDEF);
        let fd = self.proxies[p as usize].ops[&ProxyOp::DefineAcc(k, setter)];
        match f == TOP {
            true => self.add_top(fd, |_| "accessor of unknown function value".into()),
            false => self.add_tok(fd, f),
        }
        if !self.proxy_made(p, ProxyOp::AccFwd(key, f, setter)) {
            let fwd = self.proxy_forward(p, "defineProperty", None);
            self.cons(
                fwd,
                Cons::AccessorInstall {
                    key,
                    f,
                    setter,
                    from,
                },
            );
        }
    }

    /// Rule PXTRAP (`Cons::DefineDesc`): Proxy `p` is the descriptor
    /// `defineProperties( o, { key: p } )` / `Object.create( P, { key: p } )`
    /// defines `key` of `o` by. ToPropertyDescriptor( p ) (6.2.6.5) runs,
    /// per field `enumerable`, `configurable`, `value`, `writable`, `get`,
    /// `set`, HasProperty( p, field ) (10.5.7: the `has` trap and the
    /// forward) and Get( p, field ) (10.5.8: the `get` trap and the
    /// forward). Which fields it has is the traps' answer, so the definition
    /// is that of a descriptor of no known shape (`define_by_data`): `key` a
    /// data key of `o` that holds the `value` got, and the `get` / `set` got
    /// installed as its accessors (`Cons::Accessor`: the callable values).
    /// Once per (Proxy, `o`, `key`).
    fn proxy_define_desc(&mut self, p: u32, o: NodeId, key: Atom, site: SiteId, reason: u32) {
        if self.proxy_made(p, ProxyOp::DefineDesc(o, key)) {
            return;
        }
        let fresh = !self.define_en.contains_key(&(o, key));
        let en = self.define_enumerable(o, key);
        self.add_prim(en, prim::BOOL);
        if self.define_on.insert((o, key, true)) || fresh {
            self.cons(
                o,
                Cons::DefineKey {
                    key,
                    data: true,
                    reason,
                    en,
                },
            );
        }
        for name in [
            "enumerable",
            "configurable",
            "value",
            "writable",
            "get",
            "set",
        ] {
            let a = self.atom(name);
            self.proxy_apply(
                NO_NODE,
                &Cons::HasProp {
                    key: Key::Named(a),
                    idx: NO_NODE,
                    dst: NO_NODE,
                },
                p,
            );
            let g = self.proxy_get(p, Key::Named(a), NO_NODE);
            match name {
                "value" => {
                    let region = self.thrown;
                    self.cons(
                        o,
                        Cons::Store {
                            key: Key::Named(key),
                            src: g,
                            site,
                            region,
                        },
                    );
                }
                "get" | "set" => self.cons(
                    g,
                    Cons::Accessor {
                        holder: o,
                        key,
                        setter: name == "set",
                    },
                ),
                _ => {}
            }
        }
    }

    /// A [[Get]] of Proxy `p` whose result goes to `dst`.
    pub(crate) fn proxy_get_into(&mut self, p: u32, key: Key, idx: NodeId, dst: NodeId) {
        let g = self.proxy_get(p, key, idx);
        if g != dst {
            self.edge(g, dst);
        }
    }

    /// ToPrimitive (7.1.1) of Proxy `p`, and through it ToString, ToNumber,
    /// ToNumeric and ToPropertyKey (7.1.19: hint String). `@@toPrimitive`
    /// (GetMethod 7.3.11), then OrdinaryToPrimitive's (7.1.1.1) `valueOf`
    /// and `toString`, each a [[Get]] of the Proxy (`proxy_get`: the get
    /// trap and the forward to the target). A callable result is called with
    /// `this` = the Proxy and the hint; a non-callable one is not called (a
    /// TypeError, or the next method) and runs nothing. What the calls
    /// return goes back to the runtime (an object result: TypeError, 7.1.1
    /// step 1.b.vi, 7.1.1.1 step 6), as for any object (`implicit`). A
    /// superset of the one order each hint takes. Once per Proxy.
    pub(crate) fn proxy_to_primitive(&mut self, p: u32, reason: u32, region: NodeId) {
        let t = self.tok(TokKind::Proxy(p));
        let Some(throw) = self.implicit_throw(t, Protocol::ToPrimitive, region) else {
            return;
        };
        let ret = self.node_l("implicit-ret");
        self.to_prim_ret.insert(t, ret);
        self.to_prim_ret_nodes.insert(ret);
        self.nodes[ret as usize].sink = true;
        let arg = self.node_l("implicit-arg");
        self.add_prim(arg, prim::ALL);
        let call = self.calls.len() as CallId;
        self.calls.push(CallSite {
            arg_list: crate::model::ArgList::Unstated,
            ordered_spreads: Vec::new(),
            first_arg_fixed: false,
            spread_pos: None,
            this: ThisArg::Tok(t),
            args: vec![arg; 4],
            spread: vec![],
            ret,
            site: 0,
            region: throw,
            fwd_of: None,
            own_to: None,
        });
        self.protocol_calls.insert(call);
        self.why_mint(call, Some(t), reason);
        for k in Protocol::ToPrimitive.keys().unwrap_or(&[]) {
            let a = self.atom(k);
            let f = self.proxy_get(p, Key::Named(a), NO_NODE);
            self.cons(f, Cons::Call { call });
        }
    }

    /// SerializeJSONProperty (ECMA-262 25.5.2.2) of Proxy `p` (perry-runtime
    /// json/stringify_proxy.rs `try_stringify`), what `JSON.stringify` and the
    /// formatter's `%j` run on it. `toJSON` is a [[Get]] of the Proxy
    /// (`proxy_get`), a callable result called with `this` = the Proxy and the
    /// key, its result serialized in turn. IsCallable and IsArray read the
    /// target's kind and run nothing. An array's `length` is a [[Get]], then
    /// ToNumber. An object's EnumerableOwnProperties (7.3.23) runs
    /// [[OwnPropertyKeys]] (10.5.11: trap `ownKeys( t )`, its result read by
    /// CreateListFromArrayLike 7.3.19: `length` and the elements) and per
    /// string key [[GetOwnProperty]] (10.5.5: trap
    /// `getOwnPropertyDescriptor( t, key )`, its result read by
    /// ToPropertyDescriptor 6.2.6.5: has and get of its six fields); with no
    /// trap, and for the invariant checks, the same internal methods run on
    /// the target (`Implicit OwnKeys` on it: nothing on an ordinary object, a
    /// Proxy target's own rule). Each member is a [[Get]] of the Proxy (any
    /// key: the get trap and the forward), serialized in turn. Once per Proxy.
    /// `JsonValue`: the Proxy is what `toJSON` returned (no lookup).
    pub(crate) fn proxy_json(&mut self, p: u32, reason: u32, proto: Protocol, region: NodeId) {
        let t = self.tok(TokKind::Proxy(p));
        let Some(throw) = self.implicit_throw(t, proto, region) else {
            return;
        };
        if proto == Protocol::Json {
            self.proxy_to_json(p, t, reason, throw);
        }
        // An array's `length`, ToNumber'd.
        let a = self.atom("length");
        let len = self.proxy_get(p, Key::Named(a), NO_NODE);
        self.cons(
            len,
            Cons::Implicit {
                reason,
                proto: Protocol::ToPrimitive,
                region: throw,
            },
        );
        self.proxy_own_props(p, reason);
        // Each member, serialized in turn.
        let m = self.proxy_get(p, Key::any(), NO_NODE);
        self.cons(
            m,
            Cons::Implicit {
                reason,
                proto: Protocol::Json,
                region: throw,
            },
        );
    }

    /// GetV( p, "toJSON" ) and its call with `this` = the Proxy `t` (25.5.2.2
    /// step 2); what it returns is serialized by the steps after it.
    fn proxy_to_json(&mut self, p: u32, t: Tok, reason: u32, throw: NodeId) {
        let ret = self.node_l("implicit-ret");
        self.nodes[ret as usize].sink = true;
        let arg = self.node_l("implicit-arg");
        self.add_prim(arg, prim::ALL);
        let call = self.calls.len() as CallId;
        self.calls.push(CallSite {
            arg_list: crate::model::ArgList::Unstated,
            ordered_spreads: Vec::new(),
            first_arg_fixed: false,
            spread_pos: None,
            this: ThisArg::Tok(t),
            args: vec![arg; 4],
            spread: vec![],
            ret,
            site: 0,
            region: throw,
            fwd_of: None,
            own_to: None,
        });
        self.protocol_calls.insert(call);
        self.why_mint(call, Some(t), reason);
        let a = self.atom("toJSON");
        let f = self.proxy_get(p, Key::Named(a), NO_NODE);
        self.cons(f, Cons::Call { call });
        self.cons(
            ret,
            Cons::Implicit {
                reason,
                proto: Protocol::JsonValue,
                region: throw,
            },
        );
    }

    /// [[OwnPropertyKeys]] (10.5.11) and [[GetOwnProperty]] (10.5.5) of
    /// every key of Proxy `p`: the `ownKeys` trap with the list read off its
    /// result (CreateListFromArrayLike 7.3.18), the
    /// `getOwnPropertyDescriptor` trap with the descriptor read off its
    /// result (ToPropertyDescriptor 6.2.6.5), and, without a trap and for
    /// the invariant checks, the target's own (`Implicit OwnKeys` on it).
    /// Once per Proxy.
    fn proxy_own_props(&mut self, p: u32, reason: u32) {
        if self.proxy_made(p, ProxyOp::OwnKeys) {
            return;
        }
        let target = self.proxies[p as usize].target;
        self.proxy_keys_trap(p, reason);
        // [[GetOwnProperty]] of each key: the trap, the descriptor read.
        let k = self.proxy_key_arg(Key::any(), NO_NODE);
        let desc = self.node_l("proxy-gopd-ret");
        self.proxies[p as usize].ops.insert(ProxyOp::OwnDesc, desc);
        self.proxy_trap(
            p,
            "getOwnPropertyDescriptor",
            Some(Key::any()),
            vec![target, k],
            desc,
        );
        self.proxy_result_reads(
            desc,
            &[
                "enumerable",
                "configurable",
                "value",
                "writable",
                "get",
                "set",
            ],
            false,
            reason,
        );
    }

    /// [[OwnPropertyKeys]] (10.5.11) of Proxy `p`: the `ownKeys` trap with
    /// the list read off its result (CreateListFromArrayLike 7.3.18), and,
    /// without a trap and for the invariant checks (steps 9-ff:
    /// target.[[OwnPropertyKeys]], target.[[GetOwnProperty]] of each key),
    /// the target's own (`Implicit OwnKeys` on it). Once per Proxy.
    fn proxy_keys_trap(&mut self, p: u32, reason: u32) {
        if self.proxy_made(p, ProxyOp::KeysTrap) {
            return;
        }
        let target = self.proxies[p as usize].target;
        let keys = self.node_l("proxy-ownkeys-ret");
        self.proxy_trap(p, "ownKeys", None, vec![target], keys);
        self.proxy_result_reads(keys, &["length"], true, reason);
        self.proxy_inv(p, None, true);
        self.cons(
            target,
            Cons::Implicit {
                reason,
                proto: Protocol::OwnKeys,
                region: self.thrown,
            },
        );
    }

    /// Rule PXINT: [[PreventExtensions]] and SetIntegrityLevel (7.3.15) of
    /// Proxy `p` at level `kind` (`Object.preventExtensions`,
    /// `Reflect.preventExtensions`, `Object.seal`, `Object.freeze`):
    /// O.[[PreventExtensions]]() (10.5.4), trap `preventExtensions( t )`;
    /// for seal and freeze then O.[[OwnPropertyKeys]]() (10.5.11,
    /// `proxy_keys_trap`), for freeze O.[[GetOwnProperty]](k) of each key
    /// (10.5.5, `proxy_own_props`), and DefinePropertyOrThrow(O, k, desc)
    /// of each key (10.5.6): trap `defineProperty( t, k, desc )`, desc =
    /// FromPropertyDescriptor (6.2.6.4) of `{ [[Configurable]]: false }`
    /// (freeze: and `[[Writable]]: false` for a data property), a new
    /// object without `value`, `get` or `set`. Without a trap each step
    /// forwards to the target: the same level on it (`Cons::Hard` `kind`),
    /// its own rule. Once per (Proxy, level).
    fn proxy_integrity(&mut self, p: u32, kind: Hard, reason: u32) {
        if self.proxy_made(p, ProxyOp::HardFwd(kind)) {
            return;
        }
        let t = self.proxies[p as usize].target;
        let ret = self.node_l("proxy-preventextensions-ret");
        self.proxy_trap(p, "preventExtensions", None, vec![t], ret);
        // Step 8: IsExtensible(target) when the trap answered true.
        self.proxy_inv(p, None, true);
        if kind != Hard::E8PreventExtensions {
            match kind == Hard::E8Freeze {
                true => self.proxy_own_props(p, reason),
                false => self.proxy_keys_trap(p, reason),
            }
            let k = self.proxy_key_arg(Key::any(), NO_NODE);
            let d = self.node_l("proxy-integrity-desc");
            let dret = self.node_l("proxy-integrity-define-ret");
            self.proxy_trap(p, "defineProperty", Some(Key::any()), vec![t, k, d], dret);
            let call = (self.calls.len() - 1) as CallId;
            let v = self.node_l("proxy-integrity-desc-value");
            self.add_prim(v, prim::UNDEF);
            let dt = builtins::trap_descriptor(self, call, v);
            self.add_tok(d, dt);
        }
        // The forward target.[[PreventExtensions]]() (10.5.4 step 6) and,
        // for a freeze or a seal, target.[[DefineOwnProperty]] of each key
        // (10.5.6 step 7): the one rule on the target stands for both.
        let define = (kind != Hard::E8PreventExtensions).then_some("defineProperty");
        let fwd = self.proxy_forward(p, "preventExtensions", define);
        self.cons(fwd, Cons::Hard { kind, reason });
    }

    /// The own keys of Proxy `p` (`Protocol::OwnKeys`: Object.keys,
    /// Object.getOwnPropertyNames / Symbols, Reflect.ownKeys, for-in):
    /// its [[OwnPropertyKeys]] and [[GetOwnProperty]] (`proxy_own_props`;
    /// EnumerableOwnProperties 7.3.23 reads both, Reflect.ownKeys the
    /// first), and for-in's walk (EnumerateObjectProperties 14.7.5.9:
    /// [[GetPrototypeOf]], 10.5.1, the `getPrototypeOf(t)` trap; without
    /// it the target's, inside its own `Implicit OwnKeys`), whose result's
    /// own keys are enumerated in turn. Nothing else runs.
    pub(crate) fn proxy_own_keys(&mut self, p: u32, reason: u32) {
        self.proxy_own_props(p, reason);
        if self.proxy_made(p, ProxyOp::ProtoWalk) {
            return;
        }
        let proto = self.proxy_proto_trap(p);
        self.cons(
            proto,
            Cons::Implicit {
                reason,
                proto: Protocol::OwnKeys,
                region: self.thrown,
            },
        );
    }

    /// `__lookupGetter__` / `__lookupSetter__` (Annex B.2.2.4 / B.2.2.5) of
    /// `key` with `this` = Proxy `p`, the result into `ret`. The loop's
    /// O.[[GetOwnProperty]](key) is 10.5.5: the trap
    /// `getOwnPropertyDescriptor( t, key )`, whose result ToPropertyDescriptor
    /// reads (6.2.6.5) and whose `get` / `set` field is what the call returns
    /// for an accessor descriptor. An absent descriptor goes on with
    /// O.[[GetPrototypeOf]]() (10.5.1): the trap `getPrototypeOf( t )`; its
    /// result (an object or null, a TypeError otherwise) is the next O of the
    /// loop, the same lookup again (`Cons::AnnexBLookup`, which ends at null
    /// and runs a Proxy's traps in turn). Without a trap each forwards to the
    /// target: its own descriptor, then its prototype, which is the lookup on
    /// the target. Trap and forward both run, as for every Proxy operation.
    /// Once per call.
    pub(crate) fn proxy_annexb_lookup(
        &mut self,
        p: u32,
        key: Key,
        call: CallId,
        ret: NodeId,
        setter: bool,
    ) {
        if self.proxy_made(p, ProxyOp::Lookup(call)) {
            return;
        }
        let next = self.proxy_lookup_traps(p, key, ret, setter);
        self.cons(next, Cons::AnnexBLookup { call, setter });
        // The lookup on the target is the forward of [[GetOwnProperty]]
        // (10.5.5 step 6) and, on from it, of [[GetPrototypeOf]] (10.5.1
        // step 6).
        let fwd = self.proxy_forward(p, "getOwnPropertyDescriptor", Some("getPrototypeOf"));
        self.cons(fwd, Cons::AnnexBLookup { call, setter });
    }

    /// The Annex B loop's two steps at Proxy `p` (`proxy_annexb_lookup`):
    /// the `getOwnPropertyDescriptor` trap, whose `get` / `set` field goes to
    /// `ret`, and the `getPrototypeOf` trap; the node of the objects it
    /// returns (the loop's next O) is the result. The caller puts the next
    /// step on it and on the target (the forward of both traps).
    fn proxy_lookup_traps(&mut self, p: u32, key: Key, ret: NodeId, setter: bool) -> NodeId {
        let target = self.proxies[p as usize].target;
        let reason = self.reason("Annex B __lookupGetter__ / __lookupSetter__ on a Proxy");
        let k = self.proxy_key_arg(key, NO_NODE);
        let desc = self.node_l("proxy-gopd-ret");
        self.proxy_trap(
            p,
            "getOwnPropertyDescriptor",
            Some(key),
            vec![target, k],
            desc,
        );
        self.proxy_result_reads(
            desc,
            &[
                "enumerable",
                "configurable",
                "value",
                "writable",
                "get",
                "set",
            ],
            false,
            reason,
        );
        let field = self.atom(if setter { "set" } else { "get" });
        self.cons(
            desc,
            Cons::Load {
                key: Key::Named(field),
                dst: ret,
                region: self.read_region(),
            },
        );
        let proto = self.node_l("proxy-getprototypeof-ret");
        self.proxy_trap(p, "getPrototypeOf", None, vec![target], proto);
        let next = self.node_l("proxy-lookup-next");
        self.cons(proto, Cons::Objects { dst: next });
        next
    }

    /// Rule PXCHAIN: the receivers of the chain operations that reach Proxy
    /// `p` (every object whose prototype closure holds `p`, `ChainRecv`):
    /// the `receiver` argument of the `get` and `set` traps run there.
    fn proxy_chain_recv(&mut self, p: u32) -> NodeId {
        if let Some(&r) = self.proxies[p as usize].ops.get(&ProxyOp::ChainRecv) {
            return r;
        }
        let r = self.node_l("proxy-chain-recv");
        self.proxies[p as usize].ops.insert(ProxyOp::ChainRecv, r);
        r
    }

    /// Rule PXCHAIN [[Get]]: OrdinaryGet (10.1.8.1 step 3) of `of` reaching
    /// Proxy `p` on its chain is p.[[Get]](key, Receiver) (10.5.8): the trap
    /// `get( t, key, receiver )` into the chain value `dst`, and the forward
    /// target.[[Get]](key, Receiver): the same chain union on the target
    /// (its own value, then its chain), as if the target were the next link.
    fn proxy_chain_get(&mut self, p: u32, key: Key, dst: NodeId, of: Tok, builtin: bool) {
        if self.proxy_made(p, ProxyOp::ChainGet(dst)) {
            return;
        }
        let t = self.proxies[p as usize].target;
        let k = self.proxy_key_arg(key, NO_NODE);
        let recv = self.proxy_chain_recv(p);
        self.proxy_trap(p, "get", Some(key), vec![t, k, recv], dst);
        let fwd = self.proxy_forward(p, "get", None);
        self.cons(
            fwd,
            Cons::ChainUnion {
                key,
                dst,
                of,
                builtin,
            },
        );
    }

    /// Rule PXSUPER: `super.key` whose home object's prototype is Proxy `p`
    /// (13.3.7.3 MakeSuperPropertyReference: the base is
    /// HomeObject.[[GetPrototypeOf]](), the Receiver `this` = `origin`):
    /// GetValue is p.[[Get]](key, this) (10.5.8: the get trap with receiver
    /// `this`, the forward to the target with the same receiver), a call
    /// calls that value with `this`, PutValue is p.[[Set]](key, V, this)
    /// (`proxy_chain_set`), a lookup the chain walk.
    pub(crate) fn proxy_super(&mut self, p: u32, origin: Tok, key: Key, act: ChainAct) {
        match act {
            ChainAct::Load(dst, _) => {
                let g = self.proxy_get_r(p, key, NO_NODE, origin);
                self.edge(g, dst);
            }
            ChainAct::Call(call) => {
                let g = self.proxy_get_r(p, key, NO_NODE, origin);
                self.bind_via(g, call, origin);
            }
            ChainAct::Store(src, region) => self.proxy_chain_set(p, origin, key, src, region),
            ChainAct::Lookup { .. } => self.proxy_chain_walk(p, origin, key, act),
        }
    }

    /// Rule PXCHAIN: a per-receiver walk of `origin` (`Cons::Chain`)
    /// reaching Proxy `p`. A lookup (B.2.2.4/5) runs the
    /// `getOwnPropertyDescriptor` and `getPrototypeOf` traps
    /// (`proxy_lookup_traps`) and goes on at the objects the latter returns;
    /// every walk forwards to the target (10.5.5 / 10.5.1 / 10.5.8 / 10.5.9
    /// without a trap: the target's own, then its chain), whose accessors
    /// run with `this` = `origin` (the Receiver the forward passes).
    fn proxy_chain_walk(&mut self, p: u32, origin: Tok, key: Key, act: ChainAct) {
        if self.proxy_made(p, ProxyOp::ChainWalk(origin, key, act)) {
            return;
        }
        let mut t = self.proxies[p as usize].target;
        if let ChainAct::Lookup { dst, setter } = act {
            let next = self.proxy_lookup_traps(p, key, dst, setter);
            self.cons(next, Cons::Chain { origin, key, act });
            // As `proxy_annexb_lookup`: the forward of both traps.
            t = self.proxy_forward(p, "getOwnPropertyDescriptor", Some("getPrototypeOf"));
        }
        self.cons(t, Cons::Chain { origin, key, act });
    }

    /// Rule PXCHAIN: the index part of a computed read or call of `origin`
    /// (`Cons::PlainKey`) reaching Proxy `p` on its chain: p.[[Get]](key,
    /// Receiver) (10.5.8): the `get` trap with any key (a String), its
    /// result read (`Load`) or called with `this` = `origin` (`Call`), and
    /// the forward: the same rule on the target (its index fields).
    fn proxy_chain_plain(&mut self, p: u32, origin: Tok, act: ChainAct) {
        if self.proxy_made(p, ProxyOp::Plain(origin, act)) {
            return;
        }
        let t = self.proxies[p as usize].target;
        let recv = self.proxy_chain_recv(p);
        self.add_tok(recv, origin);
        let key = Key::any();
        let k = self.proxy_key_arg(key, NO_NODE);
        match act {
            ChainAct::Load(dst, _) => self.proxy_trap(p, "get", Some(key), vec![t, k, recv], dst),
            ChainAct::Call(call) => {
                let g = self.node_l("proxy-chain-get");
                self.proxy_trap(p, "get", Some(key), vec![t, k, recv], g);
                self.bind_via(g, call, origin);
            }
            // `plain_key` makes neither.
            ChainAct::Store(..) | ChainAct::Lookup { .. } => {}
        }
        let fwd = match act {
            ChainAct::Load(..) | ChainAct::Call(_) => self.proxy_forward(p, "get", None),
            ChainAct::Store(..) | ChainAct::Lookup { .. } => t,
        };
        self.cons(fwd, Cons::PlainKey { origin, act });
    }

    /// Rule PXCHAIN [[Set]]: OrdinarySet (10.1.9.2 step 2.b) of `key` on
    /// `origin` reaching Proxy `p` on its chain is p.[[Set]](key, V,
    /// Receiver) (10.5.9): the trap `set( t, key, V, receiver )`, one call
    /// per key passed every value (`src`: the receiver's stored values) and
    /// throwing into `region` (the receiver's store regions). The forward
    /// target.[[Set]](key, V, Receiver) runs the setters of the target's
    /// chain with `this` = `origin` (the walk's forward,
    /// `proxy_chain_walk`), a Proxy there (it is in `origin`'s closure,
    /// `Closure`) in turn, and otherwise defines the key on the receiver:
    /// the receiver's own store.
    fn proxy_chain_set(&mut self, p: u32, origin: Tok, key: Key, src: NodeId, region: NodeId) {
        let recv = self.proxy_chain_recv(p);
        self.add_tok(recv, origin);
        if self.proxy_made(p, ProxyOp::ChainSet(origin, key)) {
            return;
        }
        let ops = &self.proxies[p as usize].ops;
        let made = ops
            .get(&ProxyOp::ChainSetTrap(key))
            .zip(ops.get(&ProxyOp::ChainSetThrow(key)));
        let (v, throw) = match made.map(|(&v, &throw)| (v, throw)) {
            Some(made) => made,
            None => {
                let v = self.node_l("proxy-chain-set-value");
                let throw = self.node_l("proxy-chain-set-throw");
                self.proxies[p as usize]
                    .ops
                    .insert(ProxyOp::ChainSetTrap(key), v);
                self.proxies[p as usize]
                    .ops
                    .insert(ProxyOp::ChainSetThrow(key), throw);
                let t = self.proxies[p as usize].target;
                let k = self.proxy_key_arg(key, NO_NODE);
                let ret = self.node_l("proxy-set-ret");
                self.proxy_trap_in(p, "set", Some(key), vec![t, k, v, recv], ret, throw);
                (v, throw)
            }
        };
        self.edge(src, v);
        self.edge(throw, region);
    }

    /// Rule PXCHAIN [[Set]]: the store of `src` under `key` into ordinary
    /// object `t` (no definition: [[DefineOwnProperty]] walks no chain) in
    /// `region`. Once per (`t`, `key`): `Cons::ChainSet` on `t`'s prototype
    /// closure, with one value node and one throw node; each store feeds
    /// them once a Proxy is met there (until then its sources wait, as a
    /// store walk's do).
    /// Rule PXRECV: `origin` is the Receiver (`t` itself, or the Proxy whose
    /// forward stores into `t`).
    pub(crate) fn chain_set_rule(
        &mut self,
        origin: Tok,
        t: Tok,
        key: Key,
        src: NodeId,
        region: NodeId,
    ) {
        if t == TOP {
            return;
        }
        let k = (origin, t, key);
        if !self.chain_set_nodes.contains_key(&k) {
            // Rule R-LAZY-DST: the value and throw nodes are made when the
            // first Proxy is met (`chain_set_made`); until then nothing
            // reaches them. `lazydst_off`: made now.
            let made = match self.lazydst_off {
                true => (
                    self.node_l("chain-set-value"),
                    self.node_l("chain-set-throw"),
                ),
                false => (NO_NODE, NO_NODE),
            };
            self.chain_set_nodes.insert(k, made);
            self.chain_set_pending.insert(k, Vec::new());
            let cp = self.cp(t);
            self.cons(cp, Cons::ChainSet { origin, key, of: t });
        }
        match self.chain_set_pending.get_mut(&k) {
            Some(w) => w.push((src, region)),
            None => {
                let (v, throw) = self.chain_set_nodes[&k];
                self.edge(src, v);
                self.edge(throw, region);
            }
        }
    }

    /// Rule PXCHAIN: a Proxy is met on the chain of a store of `origin`
    /// into `t` under `key`: its value and throw nodes, made now if they
    /// were not (rule R-LAZY-DST), with the stores that waited flowing in.
    fn chain_set_made(&mut self, origin: Tok, t: Tok, key: Key) -> (NodeId, NodeId) {
        let k = (origin, t, key);
        let (mut v, mut throw) = self.chain_set_nodes[&k];
        if v == NO_NODE {
            v = self.node_l("chain-set-value");
            throw = self.node_l("chain-set-throw");
            self.chain_set_nodes.insert(k, (v, throw));
        }
        if let Some(w) = self.chain_set_pending.remove(&k) {
            for (s, r) in w {
                self.edge(s, v);
                self.edge(throw, r);
            }
        }
        (v, throw)
    }

    /// Rule PXCHAIN: `t` is a receiver whose chain operations may reach a
    /// Proxy (`Cons::ChainRecv` on its prototype closure, once).
    pub(crate) fn note_chain_recv(&mut self, t: Tok) {
        self.note_chain_recv_at(t, t);
    }

    /// Rule PXRECV: a chain operation of `holder` with Receiver `origin`
    /// (`holder` itself, or the Proxy whose forward reads `holder`): a
    /// Proxy on `holder`'s chain is passed `origin`.
    pub(crate) fn note_chain_recv_at(&mut self, holder: Tok, origin: Tok) {
        if holder == TOP || origin == TOP || !self.chain_recv_done.insert((holder, origin)) {
            return;
        }
        let cp = self.cp(holder);
        self.cons(cp, Cons::ChainRecv { origin });
    }

    /// What the runtime reads off a trap result `r`: HasProperty and [[Get]]
    /// of `keys` (getters run in the load), and with `elems` every element
    /// (CreateListFromArrayLike); a `length` read is ToNumber'd.
    fn proxy_result_reads(&mut self, r: NodeId, keys: &[&str], elems: bool, reason: u32) {
        for k in keys {
            let a = self.atom(k);
            let dst = self.node_l("proxy-result-read");
            self.nodes[dst as usize].sink = true;
            self.cons(
                r,
                Cons::HasProp {
                    key: Key::Named(a),
                    idx: NO_NODE,
                    dst: NO_NODE,
                },
            );
            self.cons(
                r,
                Cons::Load {
                    key: Key::Named(a),
                    dst,
                    region: self.read_region(),
                },
            );
            if *k == "length" {
                self.cons(
                    dst,
                    Cons::Implicit {
                        reason,
                        proto: Protocol::ToPrimitive,
                        region: self.thrown,
                    },
                );
            }
        }
        if elems {
            let dst = self.node_l("proxy-result-read");
            self.nodes[dst as usize].sink = true;
            self.cons(
                r,
                Cons::Load {
                    key: Key::any(),
                    dst,
                    region: self.read_region(),
                },
            );
        }
    }

    /// The formatter on a console argument that is Proxy `p` (`Inspect`):
    /// `%j` serializes it (`proxy_json`), `%s` / `%d` / `%i` / `%f` run
    /// ToPrimitive (`proxy_to_primitive`), and the value is shown unwrapped
    /// (`proxy_inspect_shown`).
    pub(crate) fn proxy_inspect(&mut self, p: u32, at: InspectAt, reason: u32, region: NodeId) {
        self.shared_scope(|m| m.proxy_json(p, reason, Protocol::Json, region));
        self.shared_scope(|m| m.proxy_to_primitive(p, reason, region));
        self.shared_scope(|m| m.proxy_inspect_shown(p, at, reason, region));
    }

    /// The runtime's formatter showing Proxy `p` (`InspectShown`: a console
    /// argument or a value it shows; perry-runtime builtins/formatting.rs
    /// `format_proxy_value`, Node lib/internal/util/inspect.js `formatValue`).
    /// The Proxy is unwrapped first (`getProxyDetails`): no internal method
    /// of the Proxy runs, so no trap. The `[util.inspect.custom]` hook is an
    /// ordinary [[Get]] of the TARGET, called with `this` = the Proxy and
    /// primitive arguments; what it returns is shown in turn. Without one the
    /// target's own values are shown (`Protocol::InspectTarget`). Once per
    /// Proxy.
    /// Rule R2 (format_proxy_value, formatting.rs:940): no limit check; the
    /// hook and the target are at the Proxy's own depth `at`.
    pub(crate) fn proxy_inspect_shown(
        &mut self,
        p: u32,
        at: InspectAt,
        reason: u32,
        region: NodeId,
    ) {
        if at.depth > INSPECT_HARD_CAP {
            return;
        }
        let t = self.tok(TokKind::Proxy(p));
        let Some(throw) = self.implicit_throw(t, Protocol::InspectShown(at), region) else {
            return;
        };
        let target = self.proxies[p as usize].target;
        let ret = self.node_l("implicit-ret");
        self.nodes[ret as usize].sink = true;
        let args = self.inspect_hook_args(0);
        let call = self.calls.len() as CallId;
        self.calls.push(CallSite {
            arg_list: crate::model::ArgList::Unstated,
            ordered_spreads: Vec::new(),
            first_arg_fixed: false,
            spread_pos: None,
            this: ThisArg::Tok(t),
            args,
            spread: vec![],
            ret,
            site: 0,
            region: throw,
            fwd_of: None,
            own_to: None,
        });
        self.protocol_calls.insert(call);
        self.inspect_hook_calls.insert(call);
        self.why_mint(call, Some(t), reason);
        let hook = self.node_l("proxy-method");
        let a = self.atom(crate::model::INSPECT_CUSTOM_METHOD);
        self.cons(
            target,
            Cons::Load {
                key: Key::Named(a),
                dst: hook,
                region: self.read_region(),
            },
        );
        self.cons(hook, Cons::Call { call });
        self.cons(
            ret,
            Cons::Implicit {
                reason,
                proto: Protocol::InspectShown(at),
                region: throw,
            },
        );
        self.cons(
            target,
            Cons::Implicit {
                reason,
                proto: Protocol::InspectTarget(at),
                region: throw,
            },
        );
    }

    /// Rule PXCALL: the callee node `n` of a call or `new` (rule `c`, or
    /// one of the relays of a method call through a receiver, rule
    /// PXCALLR: `ThisTo`, `CallArgs`, `BuiltinCallee`) holds Proxy `p`.
    /// ProxyCreate (10.5.14 step 7) gives `p` a [[Call]] and [[Construct]]
    /// only when its target is callable (a constructor); otherwise the
    /// call is that of an ordinary object without [[Call]] (7.3.14 Call
    /// step 2, a TypeError): no trap runs, nothing flows. The decision is
    /// the target node's rule (`Cons::ProxyCallee`), re-made as its tokens
    /// grow; until a callable value reaches it, the call waits.
    pub(crate) fn proxy_call(&mut self, n: NodeId, c: Cons, p: u32) {
        if self.proxies[p as usize].callable {
            return self.proxy_call_run(c, p);
        }
        // Array.prototype.toString (23.1.3.36 step 3) on a non-callable
        // `join`: the String of Object.prototype.toString, as for any
        // object without [[Call]] (`call_tok`).
        if let Cons::Call { call } | Cons::CallThis { call, .. } = c
            && self.tostring_join_calls.contains(&call)
        {
            let ret = self.calls[call as usize].ret;
            self.add_prim(ret, prim::STR);
        }
        self.proxies[p as usize].on_callable.push((n, c));
        self.proxy_callee_rule(p, p);
    }

    /// Rule PXAPPLY: one call rule `c` of callable Proxy `p`: [[Call]]
    /// (`proxy_invoke`) with the call's `this` (`Call`: the call site's;
    /// `CallThis`: the receiver; `CallArgs`: the receivers its relay's
    /// `ThisTo` gave, `proxy_this_to`), or [[Construct]]
    /// (`proxy_construct`). `BuiltinCallee` runs a builtin namespace value
    /// per receiver: a Proxy is none, its call is the `CallArgs` rule.
    fn proxy_call_run(&mut self, c: Cons, p: u32) {
        match c {
            Cons::CallableValues { dst } => {
                let t = self.tok(TokKind::Proxy(p));
                self.add_tok(dst, t);
            }
            Cons::Call { call } => {
                let this = self.calls[call as usize].this.clone();
                self.proxy_invoke(p, call, this);
            }
            Cons::CallThis { call, this } => self.proxy_invoke(p, call, ThisArg::Tok(this)),
            Cons::CallArgs { call } => {
                let th = self.proxy_this_to(p);
                self.proxy_invoke(p, call, ThisArg::Node(th));
            }
            Cons::ThisTo { origin } => {
                let th = self.proxy_this_to(p);
                self.add_tok(th, origin);
            }
            Cons::New { call } | Cons::NewProgram { call, .. } => {
                self.proxy_construct(p, call, NO_NODE)
            }
            Cons::NewViewSpecies { call, view } => {
                let pt = self.tok(TokKind::Proxy(p));
                self.view_species(call, view, pt);
            }
            // Reflect.construct( p, args, newTarget ) (28.1.2):
            // p.[[Construct]]( args, newTarget ).
            Cons::ReflectNew { call, new_target } => self.proxy_construct(p, call, new_target),
            // Reflect.construct( T, args, p ): the Proxy is the newTarget
            // (IsConstructor(p): its target is a constructor).
            Cons::ReflectNewTarget { call, target } => {
                let pt = self.tok(TokKind::Proxy(p));
                self.reflect_construct(call, target, pt);
            }
            _ => {}
        }
    }

    /// Rule PXAPPLY: the receivers the `ThisTo` relays of Proxy `p` bind
    /// (the `this` of its calls through a receiver's lookup).
    fn proxy_this_to(&mut self, p: u32) -> NodeId {
        if let Some(&th) = self.proxies[p as usize].ops.get(&ProxyOp::ThisTo) {
            return th;
        }
        let th = self.node_l("proxy-this-to");
        self.proxies[p as usize].ops.insert(ProxyOp::ThisTo, th);
        th
    }

    /// Rule PXAPPLY: CreateArrayFromList(argumentsList) (7.3.16) of call
    /// `call`: a new Array per call site whose elements are the arguments
    /// and the elements of its spread arguments.
    fn proxy_args_array(&mut self, call: CallId) -> NodeId {
        let c = self.calls[call as usize].clone();
        let arr = self.node_l("proxy-args");
        let at = builtins::trap_args_array(self, call);
        self.add_tok(arr, at);
        let fa = self.field_any(at);
        for &a in &c.args {
            self.edge(a, fa);
        }
        for &s in &c.spread {
            let key = self.elem_key();
            self.cons(
                s,
                Cons::Load {
                    key,
                    dst: fa,
                    region: self.read_region(),
                },
            );
        }
        arr
    }

    /// A call site the solver makes for a forward of `call`: its
    /// arguments, `this` and result `ret`.
    fn proxy_fwd_call(&mut self, call: CallId, this: ThisArg, ret: NodeId) -> CallId {
        // The negative control ends its cycle at `PROXY_FWD_CUT_CALLS`.
        let cut = self.proxy_fwd_sabotage && self.calls.len() < PROXY_FWD_CUT_CALLS;
        let c = self.calls[call as usize].clone();
        let call2 = self.calls.len() as CallId;
        self.calls.push(CallSite {
            arg_list: c.arg_list,
            ordered_spreads: Vec::new(),
            first_arg_fixed: c.first_arg_fixed,
            spread_pos: c.spread_pos,
            this,
            args: c.args,
            spread: c.spread,
            ret,
            site: c.site,
            region: c.region,
            fwd_of: (!cut).then(|| c.fwd_of.unwrap_or(call)),
            own_to: None,
        });
        self.why_mint(call2, None, u32::MAX);
        call2
    }

    /// Rule PXAPPLY: p.[[Call]](thisArgument, argumentsList) (10.5.12) of
    /// call `call`: trap `apply( target, thisArg, argArray )` with `this` =
    /// the handler (step 7, argArray = CreateArrayFromList, a new Array),
    /// its result the call's, its throw the call's region; without a trap
    /// (step 6) Call(target, thisArgument, argumentsList), the forward: a
    /// call of the target with the same `this`, arguments and result.
    /// One class per call (`ProxyOp::Apply`: its `this` node, which every
    /// `this` the call binds joins).
    fn proxy_invoke(&mut self, p: u32, call: CallId, this: ThisArg) {
        // A forward reaching a Proxy of its chain is its root call's [[Call]].
        let call = self.calls[call as usize].fwd_of.unwrap_or(call);
        let th = match self.proxies[p as usize].ops.get(&ProxyOp::Apply(call)) {
            Some(&th) => th,
            None => {
                let th = self.node_l("proxy-apply-this");
                self.proxies[p as usize]
                    .ops
                    .insert(ProxyOp::Apply(call), th);
                let t = self.proxies[p as usize].target;
                let (ret, region) = (
                    self.calls[call as usize].ret,
                    self.calls[call as usize].region,
                );
                let arr = self.proxy_args_array(call);
                self.proxy_trap_in(p, "apply", None, vec![t, th, arr], ret, region);
                let call2 = self.proxy_fwd_call(call, ThisArg::Node(th), ret);
                let fwd = self.proxy_forward(p, "apply", None);
                self.cons(fwd, Cons::Call { call: call2 });
                th
            }
        };
        match this {
            ThisArg::Node(n) => self.edge(n, th),
            ThisArg::Tok(x) => self.add_tok(th, x),
            ThisArg::Undef => self.add_prim(th, prim::UNDEF),
        }
    }

    /// Rule PXAPPLY / PXNEWT: p.[[Construct]](argumentsList, newTarget)
    /// (10.5.13) of call `call`: trap `construct( target, argArray,
    /// newTarget )` with `this` = the handler, only an Object result the
    /// call's (step 11); without a trap (step 6) Construct(target,
    /// argumentsList, newTarget), the forward: `Cons::ReflectNew` on the
    /// target with the same newTarget, so a Proxy target runs its own
    /// [[Construct]] with it and an ordinary target makes its object with
    /// newTarget's prototype (`reflect_construct`, `proxy_nt_inst`); the
    /// forward's result is the call's as made. `given`: the newTarget node
    /// of `Reflect.construct( p, args, newTarget )`, whose omitted
    /// argument (undefined) is p itself (28.1.2 step 2); `NO_NODE` for
    /// `new p(...)`, whose newTarget is p. Once per (call, given).
    fn proxy_construct(&mut self, p: u32, call: CallId, mut given: NodeId) {
        // A forward reaching a Proxy of its chain joins the one [[Construct]]
        // its root call makes here; only its newTarget is new.
        if let Some(root) = self.calls[call as usize].fwd_of {
            let fresh = !self.proxies[p as usize]
                .ops
                .contains_key(&ProxyOp::ConstructFwd(root));
            let nts = match self.proxies[p as usize]
                .ops
                .get(&ProxyOp::ConstructFwd(root))
            {
                Some(&g) => g,
                None => {
                    let g = self.node_l("proxy-fwd-new-target");
                    self.proxies[p as usize]
                        .ops
                        .insert(ProxyOp::ConstructFwd(root), g);
                    g
                }
            };
            match given {
                NO_NODE => {
                    let pt = self.tok(TokKind::Proxy(p));
                    self.add_tok(nts, pt);
                }
                g => self.edge(g, nts),
            }
            if !fresh {
                return;
            }
            given = nts;
        }
        if self.proxy_made(p, ProxyOp::Construct(call, given)) {
            return;
        }
        let t = self.proxies[p as usize].target;
        let (ret, region) = (
            self.calls[call as usize].ret,
            self.calls[call as usize].region,
        );
        let arr = self.proxy_args_array(call);
        let pt = self.tok(TokKind::Proxy(p));
        let nt = self.node_l("proxy-new-target");
        if given == NO_NODE {
            self.add_tok(nt, pt);
        } else {
            self.cons(given, Cons::Objects { dst: nt });
            let omitted = self.node_l("proxy-new-target-omitted");
            self.cons(
                given,
                Cons::TypeIs {
                    mask: prim::UNDEF,
                    unknown: true,
                    dst: omitted,
                },
            );
            let own = self.node_l("proxy-new-target-self");
            self.add_tok(own, pt);
            self.cons(
                omitted,
                Cons::TopIfAny {
                    dst: nt,
                    from: own,
                    reason: None,
                },
            );
        }
        let tr = self.node_l("proxy-construct-ret");
        self.proxy_trap_in(p, "construct", None, vec![t, arr, nt], tr, region);
        self.cons(tr, Cons::Objects { dst: ret });
        let fr = self.node_l("proxy-construct-fwd");
        let call2 = self.proxy_fwd_call(call, ThisArg::Undef, fr);
        let fwd = self.proxy_forward(p, "construct", None);
        self.cons(
            fwd,
            Cons::ReflectNew {
                call: call2,
                new_target: nt,
            },
        );
        self.edge(fr, ret);
    }
}

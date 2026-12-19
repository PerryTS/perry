//! R-UI-ROW (owner 2026-12-18): a perry/ui call by its dispatch row.
//!
//! Premise P-UI: the perry/ui runtime is the compiler's own code, trusted as
//! the realm is. An entry touches program values only as its row
//! (`perry_dispatch::MethodRow`) says:
//! - `Widget`, `Str`, `F64` and `I64Raw` arguments are read as their bits
//!   (an unboxed handle, `js_get_string_pointer_unified`, a number): no
//!   program code runs and nothing is kept.
//! - `Text` is converted with ToString during the call.
//! - `Held` is kept as it is and handed back to callbacks (`CbArg::Held`).
//! - `Callback` is called by the runtime with the row's declared values,
//!   any number of times, during the call or after it returns. A runtime
//!   that traps the throw reports it as uncaught (`Model::host_report`);
//!   otherwise it unwinds into what runs the event loop: a perry/ui call
//!   (App's run loop, a modal one) or the report (`Model::ui_loop_region`).
//! - `Config` is an object literal codegen destructures at compile time.
//! - `Widgets` (a stack's children): an array literal's elements are read as
//!   handles; any other value is walked by element [[Get]].
//! - The result is by `ReturnKind`: a handle or a promise is a native-born
//!   value (R-EXT-RESULT); the others are the matching primitive.
//! A perry/ui name without a row keeps the sink and the unknown result.
//! Codegen lowers some calls by hand (`perry_dispatch::PERRY_UI_HAND_TABLE`
//! declares those, and is consulted first, as codegen's branches are).
use super::*;
use perry_dispatch::{ArgKind, CbArg, CbResult, MethodRow, ReturnKind};

impl<'a> Gen<'a> {
    /// The row codegen lowers `method` by, receiver-less or on a handle.
    fn ui_row(recv: bool, method: &str) -> Option<&'static MethodRow> {
        match recv {
            false => perry_dispatch::perry_ui_hand_lookup(method)
                .or_else(|| perry_dispatch::perry_ui_lookup(method)),
            true => perry_dispatch::perry_ui_instance_lookup(method),
        }
    }

    /// A call of perry/ui `method` by its row; `None` without a row.
    pub(super) fn ui_row_call(
        &mut self,
        fx: &Fx,
        recv: Option<NodeId>,
        method: &str,
        args: &[Expr],
        a: &[NodeId],
    ) -> Option<NodeId> {
        if self.m.unit_mode {
            return None;
        }
        let row = Self::ui_row(recv.is_some(), method)?;
        // A callback this call is handed may run inside it (a run loop),
        // and any callback of the module may run in a loop this call runs.
        let loop_region = self.m.ui_loop_region();
        let here = self.region();
        self.m.edge(loop_region, here);
        let why = format!("argument of native module perry/ui.{method}");
        // A stack's children in first place (`ArgKind::Widgets`).
        let kinds = match (row.args, args.first()) {
            (
                [ArgKind::F64, ArgKind::Widgets, ..],
                Some(Expr::Array(..) | Expr::ArraySpread(_)),
            ) => &row.args[1..],
            _ => row.args,
        };
        for (i, &n) in a.iter().enumerate() {
            match kinds.get(i) {
                Some(&kind) => self.ui_arg(fx, kind, n, args.get(i), &why),
                // Codegen lowers no argument past the row's.
                None => {}
            }
        }
        Some(match row.ret {
            ReturnKind::Widget | ReturnKind::Promise => {
                let t = self.native_value_tok(fx.module);
                self.tok_node(t)
            }
            // The raw bits of what the runtime returns: a Number, a value
            // native code made, or one the module holds (`stateGet`).
            ReturnKind::F64 => {
                let n = self.tmp("ui-f64-result");
                let num = self.prim_node(prim::NUM);
                self.m.edge(num, n);
                let t = self.native_value_tok(fx.module);
                self.m.add_tok(n, t);
                let held = self.m.ui_held_node();
                self.m.edge(held, n);
                n
            }
            ReturnKind::I64AsF64 => self.prim_node(prim::NUM),
            // LLVM gives the 0 sentinel, JS and WASM undefined.
            ReturnKind::Void => self.prim_node(prim::NUM | prim::UNDEF),
            ReturnKind::Str => self.prim_node(prim::STR),
            ReturnKind::I64AsBool => self.prim_node(prim::BOOL),
        })
    }

    fn ui_arg(&mut self, fx: &Fx, kind: ArgKind, n: NodeId, arg: Option<&Expr>, why: &str) {
        match kind {
            // `Bytes` is read during the call, copied, never written or kept
            // (TypeError otherwise): nothing escapes and the view keeps its
            // element facts.
            ArgKind::Widget | ArgKind::Str | ArgKind::F64 | ArgKind::I64Raw | ArgKind::Bytes => {}
            ArgKind::Text => {
                let r = self.m.reason(why);
                let region = self.sync_region();
                self.m.cons(
                    n,
                    Cons::Implicit {
                        reason: r,
                        proto: Protocol::ToPrimitive,
                        region,
                    },
                );
            }
            // The items' ToString is not modeled here: the argument keeps
            // its sink.
            ArgKind::TextItems => self.to_sink(n, why),
            // An array literal is never made: each element is read as a
            // handle. Any other value is walked by element [[Get]], whose
            // values are read as handles.
            ArgKind::Widgets => {
                if !matches!(arg, Some(Expr::Array(..))) && !self.ui_stack_sabotage {
                    self.elem_load(n);
                }
            }
            // The style keys are not modeled here: the argument keeps its
            // sink.
            ArgKind::Style => self.to_sink(n, why),
            ArgKind::Held => {
                let held = self.m.ui_held_node();
                self.m.edge(n, held);
            }
            ArgKind::Callback(cb) => {
                let params: Vec<NodeId> =
                    cb.params.iter().map(|p| self.ui_cb_arg(fx, *p)).collect();
                let params = match self.ui_row_sabotage {
                    true => Vec::new(),
                    false => params,
                };
                let (call, ret) = self.new_call(ThisArg::Undef, params, vec![]);
                let region = match cb.reported {
                    true => self.m.host_report,
                    false => self.m.ui_loop_region(),
                };
                self.m.calls[call as usize].region = region;
                self.m.cons(n, Cons::Call { call });
                match cb.result {
                    CbResult::Ignored | CbResult::Bits => {}
                    CbResult::Text => {
                        let r = self.m.reason(why);
                        self.m.cons(
                            ret,
                            Cons::Implicit {
                                reason: r,
                                proto: Protocol::ToPrimitive,
                                region,
                            },
                        );
                    }
                    CbResult::Held => {
                        let held = self.m.ui_held_node();
                        self.m.edge(ret, held);
                    }
                    // A `then` the runtime calls is not modeled here.
                    CbResult::Promise => self.to_sink(ret, why),
                }
            }
            // Codegen requires an object literal and reads each listed key's
            // value by its kind (`extract_options_fields`): the literal itself,
            // or the layout class HIR gave it, whose constructor parameters
            // pair with the arguments. A local bound to a literal and any
            // other shape keep the sink here.
            ArgKind::Config(keys) => {
                let props: Option<Vec<(&str, &Expr)>> = match arg {
                    Some(Expr::Object(props)) => {
                        Some(props.iter().map(|(k, v)| (k.as_str(), v)).collect())
                    }
                    Some(Expr::New {
                        class_name, args, ..
                    }) if class_name.starts_with("__AnonShape_") => {
                        let module = self.modules[fx.module as usize].1;
                        module
                            .classes
                            .iter()
                            .find(|c| &c.name == class_name)
                            .and_then(|c| c.constructor.as_ref())
                            .filter(|k| k.params.len() == args.len())
                            .map(|k| {
                                k.params
                                    .iter()
                                    .map(|p| p.name.as_str())
                                    .zip(args.iter())
                                    .collect()
                            })
                    }
                    _ => None,
                };
                let Some(props) = props else {
                    self.to_sink(n, why);
                    return;
                };
                for (key, value) in props {
                    let Some((_, k)) = keys.iter().find(|(name, _)| *name == key) else {
                        continue;
                    };
                    let v = self.ui_literal_value(n, key);
                    self.ui_arg(fx, *k, v, Some(value), why);
                }
            }
        }
    }

    /// What literal `n` holds under `key`.
    fn ui_literal_value(&mut self, n: NodeId, key: &str) -> NodeId {
        let dst = self.tmp("ui-config-value");
        let key = Key::Named(self.m.atom(key));
        let region = self.region();
        self.m.cons(n, Cons::Load { key, dst, region });
        dst
    }

    /// The node of one value the runtime passes a callback.
    fn ui_cb_arg(&mut self, fx: &Fx, p: CbArg) -> NodeId {
        match p {
            CbArg::Num => self.prim_node(prim::NUM),
            CbArg::Str => self.prim_node(prim::STR),
            CbArg::Bool => self.prim_node(prim::BOOL),
            CbArg::Undef => self.prim_node(prim::UNDEF),
            CbArg::Either(ps) => {
                let n = self.tmp("ui-callback-arg");
                for q in ps {
                    let v = self.ui_cb_arg(fx, *q);
                    self.m.edge(v, n);
                }
                n
            }
            CbArg::Record(fields) => {
                let tm = self.new_bobj_template(fx.module, "perry/ui record");
                let t = self.m.tok(TokKind::Obj(tm, NO_CTX));
                let mut keys = Vec::with_capacity(fields.len());
                for (key, kind) in fields {
                    let k = self.m.atom(key);
                    let at = self.m.field(t, k);
                    let v = self.ui_cb_arg(fx, *kind);
                    self.m.edge(v, at);
                    keys.push(k);
                }
                self.m.realm_born.insert(tm);
                let tp = &mut self.m.tmpls[tm as usize];
                tp.definite = keys.clone();
                tp.birth_keys = keys;
                self.tok_node(t)
            }
            CbArg::Native => {
                let t = self.native_value_tok(fx.module);
                self.tok_node(t)
            }
            CbArg::Held => self.m.ui_held_node(),
        }
    }
}

impl Model {
    /// The node of the program values the perry/ui runtime keeps
    /// (`Model::ui_held`).
    pub(crate) fn ui_held_node(&mut self) -> NodeId {
        match self.ui_held {
            Some(n) => n,
            None => {
                let n = self.node_l("perry/ui held");
                self.ui_held = Some(n);
                n
            }
        }
    }

    /// The region of the perry/ui callbacks whose throw the runtime does not
    /// trap (`Model::ui_loop`): it unwinds into a perry/ui call that runs the
    /// event loop, or is reported as uncaught. Each perry/ui call site adds
    /// the edge to its own region.
    pub(crate) fn ui_loop_region(&mut self) -> NodeId {
        match self.ui_loop {
            Some(n) => n,
            None => {
                let n = self.node_l("perry/ui loop raise");
                let report = self.host_report;
                self.edge(n, report);
                self.ui_loop = Some(n);
                n
            }
        }
    }
}

//! Node helpers shared by every expression module: temporaries, sinks,
//! primitive operations, loads and the fail-closed fallback.

use crate::r#gen::{Fx, Gen};
use crate::model::*;
use perry_hir::Expr;

/// The sink reason of an unmodeled construct's operands (`Gen::fail_closed`).
pub(crate) const UNMODELED_OPERAND: &str = "operand of unmodeled HIR construct";

/// The sink reason of a WebAssembly construct's operands (`Gen::wasm_construct`).
pub(crate) const WASM_OPERAND: &str = "operand of a WebAssembly construct";

impl<'a> Gen<'a> {
    pub(crate) fn tmp(&mut self, what: &'static str) -> NodeId {
        let n = self.m.node_l(what);
        self.m.own(n);
        n
    }

    pub(crate) fn tok_node(&mut self, t: Tok) -> NodeId {
        let n = self.m.node_l("tok");
        self.m.own(n);
        self.m.add_tok(n, t);
        n
    }

    /// An eval-like source site runs interpreted code when its body runs
    /// (`Cons::InterpRuns`), not from the start of the solve.
    pub(crate) fn interp_site(&mut self, why: &str) {
        let gt = self.m.tok(TokKind::Builtin(BuiltinNs::GlobalThis));
        let n = self.tok_node(gt);
        let r = self.m.reason(why);
        self.m.cons(n, Cons::InterpRuns { reason: r });
    }

    pub(crate) fn send_to_sink(&mut self, v: NodeId, why: &str) {
        let r = self.m.reason(why);
        self.m.sink_node(v, r);
    }

    /// Operands only ever read as primitives by the runtime: objects get the
    /// protocol touch (ToPrimitive / toString …), functions escape (the
    /// runtime may call them back).
    pub(crate) fn prim_op(
        &mut self,
        fx: &Fx,
        operands: &[&Expr],
        result: u16,
        why: &str,
        proto: Protocol,
    ) -> NodeId {
        // Negative control (`PERRY_FACTS_SABOTAGE=bytesoperand`): every
        // `Any` operand is a `BytesOperand`, whatever it holds.
        let proto = match proto {
            Protocol::Any if self.m.bytes_operand_sabotage => Protocol::BytesOperand,
            p => p,
        };
        let each: Vec<(&Expr, Protocol)> = operands.iter().map(|&o| (o, proto)).collect();
        self.prim_op_each(fx, &each, result, why)
    }

    /// `prim_op` with a protocol per operand.
    pub(crate) fn prim_op_each(
        &mut self,
        fx: &Fx,
        operands: &[(&Expr, Protocol)],
        result: u16,
        why: &str,
    ) -> NodeId {
        let r = self.m.reason(why);
        for &(o, proto) in operands {
            let v = self.expr(fx, o);
            let ext = self.sync_region();
            self.m.cons(
                v,
                Cons::Implicit {
                    reason: r,
                    proto,
                    region: ext,
                },
            );
        }
        let out = self.tmp("primop");
        self.m.add_prim(out, result);
        out
    }

    /// A primitive operation whose result may be a runtime container of
    /// primitives (path.parse, process.memoryUsage …), or (`nested`) of
    /// such containers (os.cpus, os.networkInterfaces, a template object).
    pub(crate) fn prim_box_op(
        &mut self,
        fx: &Fx,
        operands: &[&Expr],
        why: &str,
        proto: Protocol,
        nested: bool,
    ) -> NodeId {
        let out = self.prim_op(fx, operands, prim::ALL, why, proto);
        let tm = self.new_bobj_template(fx.module, "primbox");
        let t = self.m.tok(TokKind::Obj(tm, NO_CTX));
        let fa = self.m.field_any(t);
        self.m.add_prim(fa, prim::ALL);
        // Nested containers (os.cpus() elements ...) are the site's own.
        if nested {
            self.m.add_tok(fa, t);
        }
        self.m.add_tok(out, t);
        out
    }

    /// Fail closed: every operand escapes, the result is ⊤.
    pub(crate) fn fail_closed(&mut self, fx: &Fx, e: &Expr, name: &str) -> NodeId {
        let why = format!("{UNMODELED_OPERAND} {name}");
        let mut kids: Vec<&Expr> = Vec::new();
        perry_hir::walker::walk_expr_children(e, &mut |c| kids.push(c));
        for c in kids {
            let v = self.expr(fx, c);
            self.send_to_sink(v, &why);
        }
        self.m
            .top_val(&format!("result of unmodeled HIR construct {name}"))
    }

    /// A WebAssembly JS API construct (`WebAssembly.compile`, `new
    /// WebAssembly.Module`, `instantiate`, a module's `exports`, `imports`
    /// and `customSections`, perry's `callExport`). It reads its operands:
    /// the bytes, the module, and the import object's `[module][name]`
    /// members (a getter there is program code); the module's code calls
    /// the imported functions (WebAssembly JS API, "read the imports",
    /// "instantiate the core of a WebAssembly module"). It writes no object,
    /// so no member of an intrinsic either: unlike `fail_closed`, a builtin
    /// prototype on an operand's chain is not written (`Model::escape`).
    /// Every operand still escapes and the result is ⊤.
    pub(crate) fn wasm_construct(&mut self, fx: &Fx, e: &Expr) -> NodeId {
        let mut kids: Vec<&Expr> = Vec::new();
        perry_hir::walker::walk_expr_children(e, &mut |c| kids.push(c));
        for c in kids {
            let v = self.expr(fx, c);
            self.send_to_sink(v, WASM_OPERAND);
        }
        self.m.top_val("result of a WebAssembly construct")
    }

    pub(crate) fn load(&mut self, recv: NodeId, key: Key) -> NodeId {
        let dst = self.tmp("load");
        self.m.cons(
            recv,
            Cons::Load {
                key,
                dst,
                region: self.region(),
            },
        );
        dst
    }

    /// `load` of a read R-EXPORTS-KEY ties to one `require_x()`
    /// (`Cons::ExportsLoad`).
    pub(crate) fn exports_load(&mut self, recv: NodeId, key: Key) -> NodeId {
        let dst = self.tmp("load");
        self.m.cons(
            recv,
            Cons::ExportsLoad {
                key,
                dst,
                region: self.region(),
            },
        );
        dst
    }

    /// The values `Object.values` / `Object.entries` read from `recv`:
    /// EnumerableOwnProperties takes the keys of `[[OwnPropertyKeys]]` and
    /// `[[Get]]`s each one, so an inherited member (Object.prototype's
    /// `constructor` and methods) is never among them (`Cons::OwnValues`).
    pub(crate) fn own_values(&mut self, recv: NodeId) -> NodeId {
        let dst = self.tmp("ownvalues");
        self.m.cons(
            recv,
            Cons::OwnValues {
                dst,
                region: self.region(),
            },
        );
        dst
    }

    /// The keys `Object.entries` reads from `recv` (`Cons::OwnKeys`).
    pub(crate) fn own_keys(&mut self, recv: NodeId) -> NodeId {
        let dst = self.tmp("ownkeys");
        self.m.cons(recv, Cons::OwnKeys { dst });
        dst
    }

    /// `GetIterator(v)`; `noted`: the source is kept for the rules that read
    /// through it (`Model::get_iterator_src`).
    pub(crate) fn get_iterator_node(&mut self, mi: u32, v: NodeId, noted: bool) -> NodeId {
        // The iterator yields what iterating `v` yields (holes
        // included, `Model::hole` of `v`), and nothing else.
        let (it, returned) = self.iterate_closed_with_iterator(v);
        let (tm, out) = self.new_dense_arr_tmpl(mi, "iterator", &[it]);
        if noted {
            self.m.get_iterator_src.insert(tm, v);
        }
        // R-ITER-SELF (`Cons::IterSelf`): the iterator is what `v`'s
        // `@@iterator` returned (`iterate_with` calls it), and `v`
        // itself only where that read may find no function (the
        // runtime then steps `v`, `js_get_iterator`). A record's
        // payload (`arrayRecordPayload`) is that iterator too: its
        // steps read `next` off it (`Cons::IterNext`).
        let own = self.tmp("get-iterator-self");
        self.m.cons(v, crate::model::Cons::IterSelf { dst: own });
        self.m.edge(own, out);
        self.m.edge(returned, out);
        out
    }

    /// Rule RP2: what the protocol arm of a guarded iterator record sees of
    /// `v` (`Cons::RecordEntry`).
    pub(crate) fn record_entry(&mut self, v: NodeId, of: RecordOf) -> NodeId {
        let dst = self.tmp("recordentry");
        self.m.cons(v, Cons::RecordEntry { dst, of });
        dst
    }
}

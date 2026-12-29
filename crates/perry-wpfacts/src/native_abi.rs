//! Manifest calls. Arguments have already been evaluated in source order.
use crate::r#gen::{Fx, Gen};
use crate::model::*;
use perry_hir::{Export, Import, ImportSpecifier};
use std::collections::BTreeMap;

use crate::{NativeParam, NativePayload, NativeRejection, NativeResult, NativeSignature};

/// The birth-template name of a native-born value (R-EXT-RESULT).
pub(crate) const NATIVE_VALUE: &str = "native value";

/// (package, export), or ("", symbol) for the unaliased link symbol.
pub type NativeExterns = BTreeMap<(String, String), NativeSignature>;

impl Gen<'_> {
    pub(crate) fn native_import(
        &self,
        imp: &Import,
        target: u32,
        name: &str,
    ) -> Option<&NativeSignature> {
        let catalog = &self.m.native_externs;
        if catalog.is_empty() || !self.declares_extern(target, name) {
            return None;
        }
        let sig = catalog
            .get(&(imp.source.clone(), name.to_owned()))
            .or_else(|| catalog.get(&(String::new(), name.to_owned())))?;
        // A real export (including one reached through a barrel) takes
        // precedence over a derived alias in import_routes/native.rs.
        if sig.symbol != name
            && (imp.module_kind != perry_hir::ModuleKind::NativeCompiled
                || self.exports_of(target as usize).iter().any(|e| match e {
                    Export::Named { exported, .. } | Export::ReExport { exported, .. } => {
                        exported == name
                    }
                    Export::NamespaceReExport { name: n, .. } => n == name,
                    Export::ExportAll { .. } => true,
                }))
        {
            return None;
        }
        Some(sig)
    }

    pub(crate) fn native_signature(&self, mi: u32, name: &str) -> Option<NativeSignature> {
        if self.m.native_externs.is_empty() || self.mods[mi as usize].scope.contains_key(name) {
            return None;
        }
        if !self.is_import(mi, name) {
            return self
                .m
                .native_externs
                .get(&(String::new(), name.to_owned()))
                .cloned();
        }
        for imp in self.imports_of(mi as usize) {
            if imp.type_only {
                continue;
            }
            for spec in &imp.specifiers {
                if let ImportSpecifier::Named { imported, local } = spec {
                    if local == name {
                        let t = *self.path_index.get(imp.resolved_path.as_ref()?)?;
                        return self.native_import(imp, t, imported).cloned();
                    }
                }
            }
        }
        None
    }

    /// R-EXT-RESULT: a fresh native-born token (`Model::is_native_value`),
    /// one per manifest call site or per extern read as a value.
    pub(crate) fn native_value_tok(&mut self, mi: u32) -> Tok {
        let tm = self.new_bobj_template(mi, NATIVE_VALUE);
        let t = self.m.tok(TokKind::Obj(tm, NO_CTX));
        self.m.native_value_born(t);
        t
    }

    /// A manifest extern read as a value: the function value born for its
    /// link symbol (`Gen::extern_births`). A call of it is a foreign call
    /// (R-EXT-CALLEE).
    pub(crate) fn native_fn_value(&mut self, mi: u32, symbol: &str) -> NodeId {
        let t = match self.extern_births.get(symbol) {
            Some(&t) => t,
            None => {
                let t = self.native_value_tok(mi);
                self.extern_births.insert(symbol.to_owned(), t);
                t
            }
        };
        self.tok_node(t)
    }

    /// A manifest call of a library that declares the premise
    /// (`NativeSignature::handed`): its callee is the site's native-born
    /// token, so the call is foreign by its callee and by `foreign_calls`;
    /// the result and the throw are that token, the primitives and what
    /// foreign code was handed (`Model::foreign_call`). A library that
    /// declares nothing is unknown code: the callee is the unknown value.
    pub(crate) fn native_foreign(
        &mut self,
        mi: u32,
        sig: &NativeSignature,
        args: Vec<NodeId>,
        spread: Vec<NodeId>,
    ) -> NodeId {
        let callee = if sig.handed {
            let t = self.native_value_tok(mi);
            self.tok_node(t)
        } else {
            self.m.foreign_fn_value = true;
            self.m
                .top_val(&format!("runtime extern value {}", sig.symbol))
        };
        let (call, ret) = self.new_call(ThisArg::Undef, args, spread);
        self.m.foreign_calls.insert(call);
        self.m.cons(callee, Cons::Call { call });
        ret
    }

    /// R-EXT-BYTES: the `bytes` result of a manifest call. The boundary
    /// (`js_native_abi_bytes_result`) makes it: `new Uint8Array(n)` of an
    /// unknown `n` holding the library's bytes, so a plain Uint8Array over
    /// its own ArrayBuffer (ECMA-262 23.2.5.1.6 AllocateTypedArrayBuffer),
    /// with no own property. The library holds neither.
    fn native_bytes(&mut self, mi: u32) -> NodeId {
        let (t, n) = self.bobj_view(mi, "TypedArray");
        let (buffer, _) = self.bobj_view(mi, "ArrayBuffer");
        let viewed = crate::builtins::viewed_buffer(&mut self.m, t);
        self.m.add_tok(viewed, buffer);
        if let TokKind::Obj(tm, _) = self.m.toks[t as usize] {
            crate::ta_slice::site_kind_of(&mut self.m, tm, perry_hir::ir::TYPED_ARRAY_KIND_UINT8);
        }
        let elements = self.m.field_any(t);
        self.m.add_prim(elements, prim::NUM);
        n
    }

    pub(crate) fn native_call(
        &mut self,
        fx: &Fx,
        args: Vec<NodeId>,
        offset: Option<u32>,
        sig: NativeSignature,
    ) -> NodeId {
        self.zs_observe(&args);
        let mut exposed = Vec::new();
        for (arg, param) in args.into_iter().zip(&sig.params) {
            match param {
                // A read-only span: the elements are read during the call,
                // nothing is written or kept, so nothing is handed.
                NativeParam::Checked | NativeParam::Bytes => {}
                NativeParam::Json => {
                    let reason = self.m.reason("JSON.stringify value");
                    let region = self.sync_region();
                    self.m.cons(
                        arg,
                        Cons::Implicit {
                            reason,
                            proto: Protocol::Json,
                            region,
                        },
                    );
                }
                NativeParam::Numbers => {
                    let index = self.prim_node(prim::NUM);
                    let written = self.prim_node(prim::NUM | prim::BIGINT);
                    self.store_elem(fx, arg, Key::any(), index, written, "native write");
                }
                NativeParam::Foreign => exposed.push(arg),
            }
        }
        // Only raw slots can carry references. Keep the foreign callback,
        // mutation and exception effects even when the return is scalar.
        let foreign = if !exposed.is_empty()
            || match sig.result {
                NativeResult::Foreign => true,
                // A declared payload and a declared rejection leave no value
                // of the library's. Without the premise both are claims of
                // unknown code.
                NativeResult::Promise(payload, rejection) => {
                    !sig.handed
                        || payload == NativePayload::Foreign
                        || rejection == NativeRejection::Foreign
                }
                _ => false,
            } {
            Some(self.native_foreign(fx.module, &sig, exposed, vec![]))
        } else {
            None
        };
        // Negative control `extresult`: an unconverted result is claimed a
        // number (the verifier's result check then stops the program).
        let mut sig = sig;
        if self.ext_result_sabotage && sig.result == NativeResult::Foreign {
            sig.result = NativeResult::Number;
        }
        // Negative control `extbytes`: it is claimed a `bytes` result.
        if self.ext_bytes_sabotage && sig.result == NativeResult::Foreign {
            sig.result = NativeResult::Bytes;
        }
        let result = sig.result;
        let handed = sig.handed;
        self.m.native_extern_fired.push((fx.module, offset, sig));
        match result {
            NativeResult::Foreign => foreign.unwrap(),
            NativeResult::Promise(payload, rejection) => {
                // The runtime stores the completion JSValue verbatim. The
                // rejection is a native-born value, or the declared Error
                // (`rejects: "error"`); the fulfillment is the declared
                // payload (`promise<T>`).
                let rejection = match rejection {
                    // Or the TypeError the runtime makes of any other reason
                    // (`js_native_abi_promise_rejects_error`).
                    NativeRejection::Error if handed => {
                        let declared = self.error_obj(fx.module, None);
                        let made = self.m.runtime_error();
                        self.m.add_tok(declared, made);
                        declared
                    }
                    _ => foreign.unwrap(),
                };
                let value = match payload {
                    // Without the premise the payload kind is a claim of
                    // unknown code.
                    _ if !handed => foreign.unwrap(),
                    NativePayload::Foreign => foreign.unwrap(),
                    NativePayload::Number => self.prim_node(prim::NUM),
                    NativePayload::String => self.prim_node(prim::STR),
                    NativePayload::Boolean => self.prim_node(prim::BOOL),
                    NativePayload::Undefined => self.prim_node(prim::UNDEF),
                    NativePayload::Json => self.json_value(fx.module, false, false),
                };
                let tm = self.new_bobj_template(fx.module, "Promise");
                let t = self.m.tok(TokKind::Obj(tm, NO_CTX));
                let key = crate::builtins::promise_result_atom(&mut self.m);
                let fulfilled = self.m.field(t, key);
                let rejected = crate::builtins::promise_reason(&mut self.m, t);
                self.m.edge(value, fulfilled);
                self.m.edge(rejection, rejected);
                self.tok_node(t)
            }
            NativeResult::Bytes => self.native_bytes(fx.module),
            NativeResult::Number => self.prim_node(prim::NUM),
            NativeResult::String => self.prim_node(prim::STR),
            NativeResult::Boolean => self.prim_node(prim::BOOL),
            NativeResult::BigInt => self.prim_node(prim::BIGINT),
            NativeResult::Undefined => self.prim_node(prim::UNDEF),
        }
    }
}

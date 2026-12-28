//! Runtime transfers for error_capture_stack.rs and the structured frame factory.

use super::*;
use crate::builtins::collections::cb_call;
use perry_realm_table::{STACK_FRAME_METHODS, StackMethodResult};

pub(crate) fn capture_stack_on(m: &mut Model, call: CallId, t: Tok) {
    let literal = matches!(m.toks[t as usize], TokKind::Obj(tm, _) if
        matches!(m.tmpls[tm as usize].kind, TmplKind::Lit { .. } | TmplKind::Class { literal_shape: true, .. }));
    let reason = m.reason("Error.captureStackTrace installs an own stack getter");
    let known = !m.is_marker(t) && (literal || global_object(m, t));
    let target = m.node_l("stack-target");
    m.add_tok(target, t);
    let key = m.atom("stack");
    m.add_accessor_atom(key);
    let f = m.tok(TokKind::BuiltinFn(Native::StackGetter(
        m.calls[call as usize].site,
    )));
    if !known {
        // The token does not establish a pointer accepted by is_valid_obj_ptr.
        // Join the abrupt completion and keep its existing property alternatives.
        //
        // CASCADE F1: whatever the target is, the runtime
        // (`js_error_capture_stack_trace` -> `install_lazy_stack_accessor`)
        // throws or changes its own `stack` alone: `ensure_key_in_keys_array`
        // and `set_builtin_accessor_descriptor` of that one key, and it holds
        // no reference to the target. That is the `DefineKey` of `stack` with
        // its `AccessorInstall` below, applied per token kind (rules D1 / D3,
        // `solve/apply/define.rs`): no definition under any key, which on a
        // builtin namespace or prototype was a write of every member.
        let error = m.runtime_error();
        m.add_tok(m.calls[call as usize].region, error);
        // Unknown-code reads of the possible descriptor may invoke its getter.
        stack_hook_escape(m, reason);
    }
    m.cons(
        target,
        Cons::DefineKey {
            key,
            data: false,
            reason,
            en: NO_NODE,
        },
    );
    m.cons(
        target,
        Cons::AccessorInstall {
            key,
            f,
            setter: false,
            from: NO_NODE,
        },
    );
}

/// The constructor is held by the runtime independently of the global binding.
/// A load observes stored/redefined hooks and later additions. Only an override
/// can be called; the original function pointer selects the string result.
///
/// One node for the program: the load reads the one `Error` constructor's
/// `prepareStackTrace`, the same for every getter run. A node per run was
/// a new callee node per run, so the getter's hook call (`cb_call`, keyed
/// by its target node) was a new call per run, and the calls never settled.
fn stack_hook(m: &mut Model) -> NodeId {
    if let Some(n) = m.stack_hook {
        return n;
    }
    let ctor = m.tok(TokKind::Builtin(BuiltinNs::Error));
    let root = m.node_l("stack-error-constructor");
    m.add_tok(root, ctor);
    let key = Key::Named(m.atom("prepareStackTrace"));
    let value = m.node_l("stack-hook");
    m.cons(
        root,
        Cons::Load {
            key,
            dst: value,
            region: m.thrown,
        },
    );
    let callee = m.node_l("stack-override");
    m.cons(value, Cons::StackOverride { dst: callee });
    m.stack_hook = Some(callee);
    callee
}

pub(crate) fn stack_hook_escape(m: &mut Model, reason: u32) {
    let hook = stack_hook(m);
    m.sink_node(hook, reason);
}

pub(crate) fn stack_get(m: &mut Model, call: CallId, actual: Option<Tok>) {
    ret_prim(m, call, prim::STR);
    let receiver = match actual
        .map(ThisArg::Tok)
        .unwrap_or_else(|| m.calls[call as usize].this.clone())
    {
        ThisArg::Node(n) => n,
        this => {
            let n = m.node_l("stack-getter-receiver");
            if let ThisArg::Tok(t) = this {
                m.add_tok(n, t);
            } else {
                m.add_prim(n, prim::UNDEF);
            }
            n
        }
    };
    let frame = site_tmpl(m, call, "hostrecord");
    for &(key, body, _) in STACK_FRAME_METHODS {
        // The runtime's permanent singleton belongs to the method body.
        let i = STACK_FRAME_METHODS
            .iter()
            .position(|v| v.1 == body)
            .expect("frame method body");
        let value = m.tok(TokKind::BuiltinFn(Native::StackFrameMethod(i)));
        let a = m.atom(key);
        let field = m.field(frame, a);
        m.add_tok(field, value);
    }
    let frames = site_dense_arr(m, call);
    let elements = m.field_any(frames);
    m.add_tok(elements, frame);
    let structured = m.node_l("structured-stack");
    m.add_tok(structured, frames);
    let hook = stack_hook(m);
    let result = cb_call(
        m,
        call,
        hook,
        ThisArg::Undef,
        vec![receiver, structured],
        ArgList::Complete,
    );
    m.edge(result, m.calls[call as usize].ret);
}

pub(crate) fn stack_frame_result(m: &mut Model, call: CallId, i: usize) {
    let p = match STACK_FRAME_METHODS[i].2 {
        StackMethodResult::Undefined => prim::UNDEF,
        StackMethodResult::Null => prim::NULL,
        StackMethodResult::Bool(_) => prim::BOOL,
        StackMethodResult::Number(_) => prim::NUM,
        StackMethodResult::String(s) => {
            let a = m.atom(s);
            let strs = m.str_set(&[a]);
            m.add_s(m.calls[call as usize].ret, &[], prim::STR, strs);
            return;
        }
    };
    ret_prim(m, call, p);
}

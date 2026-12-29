//! A call of a built-in that no description covers, through the token the
//! caller holds: the reason is kept per token and names a cause.
use crate::model::{ArgList, BuiltinNs, CallSite, ThisArg, TokKind};

#[test]
fn an_undescribed_builtin_call_keeps_one_reason_per_token() {
    let mut m = crate::r#gen::Gen::new(Vec::new(), false, false).m;
    for _ in 0..2 {
        let ret = m.node_l("return");
        m.calls.push(CallSite {
            arg_list: ArgList::Complete,
            ordered_spreads: Vec::new(),
            first_arg_fixed: false,
            spread_pos: None,
            this: ThisArg::Undef,
            args: Vec::new(),
            spread: Vec::new(),
            ret,
            site: 0,
            region: m.thrown,
            fwd_of: None,
            own_to: None,
        });
    }
    let t = m.tok(TokKind::Builtin(BuiltinNs::Console));
    assert_eq!(
        m.toks.family(t),
        Some(crate::builtins::members::ns_chain(BuiltinNs::Console))
    );
    crate::builtins::call_builtin_tok(&mut m, t, BuiltinNs::Console, 0);
    let (why, reason) = m.ns_call_why[&t].clone();
    assert_eq!(&*why, "call of builtin Console");
    assert_eq!(m.reasons[reason as usize], &*why);
    let reasons = m.reasons.len();
    crate::builtins::call_builtin_tok(&mut m, t, BuiltinNs::Console, 1);
    assert_eq!(m.reasons.len(), reasons);
    assert_eq!(m.ns_call_why[&t].1, reason);
    assert!(crate::ledger::route(&why).is_some());
}

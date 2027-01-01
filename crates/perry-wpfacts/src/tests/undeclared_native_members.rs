//! A member of a native object that has no effects declaration is an unknown
//! value of the host: never `undefined`, and never "a builtin function or a
//! primitive". (That every member the runtime installs has a declaration at
//! all is `perry/tests/realm_live_prototypes.rs`.)
use super::*;
use crate::model::prim;

/// What `read` of `x = {birth}` holds.
fn value(birth: &str, read: &str) -> crate::derive::KindFact {
    let pf = facts(&format!(
        r#"import {{ createHash, createCipheriv }} from "node:crypto";
        import {{ AsyncLocalStorage }} from "node:async_hooks";
        import * as net from "node:net";
        class R {{ v: any; constructor(v: any) {{ this.v = v; }} }}
        const x: any = {birth};
        const r = new R({read});
        console.log(r.v);
    "#
    ));
    field(tmpl(&pf, "R"), "v").kind.clone()
}

const ALS: &str = "new AsyncLocalStorage()";
const HASH: &str = r#"createHash("sha256")"#;

#[test]
fn an_accessor_without_effects_reads_any_value() {
    for key in ["_readableState", "_writableState"] {
        let v = value(HASH, &format!("x.{key}"));
        assert!(v.top, "{key}: {v:?}");
    }
}

#[test]
fn a_member_the_payload_installer_adds_is_not_absent() {
    for key in ["name", "withScope"] {
        let v = value(ALS, &format!("x.{key}"));
        assert!(v.top || v.prims != prim::UNDEF, "{key}: {v:?}");
    }
}

/// Control: a key neither the runtime nor its declaration has.
#[test]
fn a_key_no_declaration_has_stays_undefined() {
    for birth in [ALS, HASH] {
        let v = value(birth, "x.noSuchMember");
        assert!(!v.top && v.prims == prim::UNDEF, "{birth}: {v:?}");
    }
}

/// Fetch 5.4 step 29: a Request without `init.signal` has its own signal.
#[test]
fn a_request_without_a_signal_option_has_a_signal() {
    let v = value(r#"new Request("http://a.b/")"#, "x.signal");
    assert!(v.top || v.builtin_objs != 0, "{v:?}");
}

/// A Socket's own members are its prototype's, not Duplex's of the same
/// name, and each getter has its declared kind.
#[test]
fn the_socket_prototype_declares_its_members() {
    let own = |key: &str| {
        let proto = crate::builtins::members::realm_entry("node:net.Socket.prototype").unwrap();
        match crate::builtins::members::realm_chain_find(proto, key) {
            crate::builtins::members::RealmFind::Own(p, holder) if holder.name == proto.name => {
                p.value
            }
            found => panic!("{key}: {found:?}"),
        }
    };
    use perry_hir::realm_manifest::RealmOwnValue as V;
    assert_eq!(own("setNoDelay"), V::Function);
    assert_eq!(own("cork"), V::Function);
    assert_eq!(own("getFinished"), V::Function);
    assert_eq!(own("remoteAddress"), V::Primitive);
    assert_eq!(own("_readableState"), V::Any);
    assert_eq!(own("bytesRead"), V::Number);
    assert_eq!(own("connecting"), V::Boolean);
    assert_eq!(own("readableDidRead"), V::Boolean);
    assert_eq!(own("errored"), V::Any);
    assert_eq!(own("readyState"), V::String);
}

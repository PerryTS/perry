//! The v8 `Serializer` and `Deserializer` exports own prototype objects that
//! hold the methods perry-runtime attaches there (node_v8/serde_prototypes.rs
//! `attach`); `DefaultSerializer.prototype` and `DefaultDeserializer.prototype`
//! inherit from them (`link_parent`). The realm listed `prototype` without a
//! value, so the solver read `undefined` there and claimed what runs on a
//! member of it dead.
use super::*;

/// A site some value reaches (or ⊤): it is not claimed dead.
fn reached(pf: &ProgramFacts, key: &str) -> bool {
    let s = site(pf, key);
    s.top || !s.receivers.is_empty()
}

#[test]
fn serde_prototype_members_are_the_runtime_methods() {
    let pf = facts(
        r#"
        import v8 from "node:v8";
        const s: any = v8.Serializer.prototype;
        console.log(s.writeHeader.aa);
        const d: any = v8.DefaultDeserializer.prototype;
        console.log(d.readHeader.bb);
        const plain = { zz: 1 };
        console.log(plain.zz);
    "#,
    );
    assert!(reached(&pf, "aa"), "{}", pf.dump_text());
    assert!(reached(&pf, "bb"), "{}", pf.dump_text());
    // Negative control: an unrelated program object keeps its facts.
    assert!(!site(&pf, "zz").top, "{}", pf.dump_text());
}

//! `crypto.Certificate` is the runtime's bound native function (perry-runtime
//! `nm_attach_crypto`: own `verifySpkac`, `exportPublicKey`, `exportChallenge`;
//! a call or `new` of it gives the `crypto.Certificate` native namespace), not
//! a namespace object with only `__module__`: a member the realm did not
//! declare read `undefined`, a call of it gave no value, and code after it was
//! claimed dead (DFREALM1).
use super::*;

/// A site some value reaches (or ⊤): it is not claimed dead.
fn reached(pf: &ProgramFacts, key: &str) -> bool {
    let s = site(pf, key);
    s.top || !s.receivers.is_empty()
}

/// The static and the instance form of `exportChallenge` give a value
/// whose members are read.
#[test]
fn certificate_export_challenge_result_is_reached() {
    let pf = facts(
        r#"
        import * as crypto from "node:crypto";
        const C = crypto.Certificate;
        console.log(C.exportChallenge(process.argv[1]).aa);
        const i = new (crypto as any).Certificate();
        console.log(i.exportChallenge(process.argv[1]).bb);
        const plain = { zz: 1 };
        console.log(plain.zz);
    "#,
    );
    assert!(reached(&pf, "aa"), "{}", pf.dump_text());
    assert!(reached(&pf, "bb"), "{}", pf.dump_text());
    // Negative control: an unrelated program object keeps its facts.
    assert!(!site(&pf, "zz").top, "{}", pf.dump_text());
}

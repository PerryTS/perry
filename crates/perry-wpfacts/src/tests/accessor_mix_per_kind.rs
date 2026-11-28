//! STATIC1 (2026-11-28): a read whose receivers resolve the key to a getter
//! for some and to own data or an absent key for others. OrdinaryGet
//! (ECMA-262 10.1.8.1) decides each receiver by its own chain: the getter
//! arm calls the one accessor function the chain holds (step 3-7), the data
//! arm is the own slot (step 1-2), the absent arm is `undefined` (step 3,
//! a null parent). When every arm is decided the site is decided per kind
//! (`Verdict::PerKind`): no claim, the emitted read stays the generic
//! [[Get]], which runs the getter where the receiver holds one. A receiver
//! whose arm is not decided keeps the site unproven.
use super::*;

fn verdicts(pf: &ProgramFacts, key: &str) -> Vec<String> {
    let v: Vec<String> = pf
        .sites
        .iter()
        .filter(|s| s.key == key && !s.access.is_store())
        .map(|s| format!("{:?}", s.verdict))
        .collect();
    eprintln!("STATIC1 .{key} verdicts={v:?}");
    v
}

const SRC: &str = r#"
    class Img { _w = 4; get width(): number { return this._w; } }
    const plain: any = { width: 3 };
    const bare: any = { height: 2 };
    function r(o: any) { return o.width; }
    console.log(r(new Img()), r(plain), r(bare));
"#;

#[test]
fn a_getter_beside_data_and_absent_arms_is_decided_per_kind() {
    let pf = facts(SRC);
    assert_eq!(verdicts(&pf, "width"), ["PerKind"], "{}", pf.dump_text());
    // The getter runs at the generic read: its `this._w` read sees Img.
    let w = verdicts(&pf, "_w");
    assert!(
        !w.is_empty() && w.iter().all(|v| !v.starts_with("No") && v != "Dead"),
        "{}",
        pf.dump_text()
    );
}

#[test]
fn a_getter_beside_an_undecided_arm_stays_unproven() {
    // `bare` may gain an accessor under any key (a computed-key
    // defineProperty): its arm is not decided, so the site is no PerKind.
    // (A computed-key data store is still decided: own data or absent.)
    let src = SRC.replace(
        "console.log(",
        "Object.defineProperty(bare, String(process.argv[2]), { get() { return 1; } }); console.log(",
    );
    let pf = facts(&src);
    let v = verdicts(&pf, "width");
    assert!(
        !v.is_empty() && v.iter().all(|x| x.starts_with("No")),
        "{}",
        pf.dump_text()
    );
}

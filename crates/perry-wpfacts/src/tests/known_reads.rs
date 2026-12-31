//! Rule R-KNOWN-READ (`derive::known_read`): a read of a key no object of the
//! chain has is `undefined`, a read of a key a prototype has from the start
//! is the one integer the program stores there, also when the program writes
//! other keys onto that prototype. `PERRY_FACTS_SABOTAGE=knownread-<x>` drops
//! one condition each.
use super::*;
use crate::{KnownRead, known_reads_of};

fn known(src: &str, sabotage: &str, key: &str) -> Vec<(KnownRead, bool)> {
    let vars = [("PERRY_FACTS_SABOTAGE", sabotage)];
    crate::provenance::with_env(&vars, || {
        let reads = known_reads_of(&facts(src), 0);
        reads
            .into_iter()
            .filter(|((_, k), _)| k == key)
            .map(|(_, v)| v)
            .collect()
    })
}

const N26: KnownRead = KnownRead::Number(26);

/// Two instances of `D` in an array, with `body` between.
fn with_class(body: &str) -> String {
    format!(
        "class D {{ a: number; constructor(v: number) {{ this.a = v; }} m() {{ return 1; }} }}
         {body}"
    )
}

const READ: &str = "const l: any[] = [new D(1), new D(2)];
    const read = () => { for (let i = 0; i < 3; i++) { const o = l[i]; console.log(o.DB, o.$u); } };
    read();";

#[test]
fn a_written_prototype_gives_its_constant_and_lacks_the_rest() {
    let class = with_class(&format!("(D.prototype as any).DB = 26; {READ}"));
    assert_eq!(known(&class, "", "DB"), [(N26, true)]);
    assert_eq!(known(&class, "", "$u"), [(KnownRead::Undefined, true)]);
    let function = format!(
        "function D(this: any, v: number) {{ this.a = v; }}
         (D as any).prototype.m = function () {{ return 1; }};
         (D as any).prototype.DB = 26;
         {}",
        READ.replace("new D(", "new (D as any)(")
    );
    assert_eq!(known(&function, "", "DB"), [(N26, true)]);
    assert_eq!(known(&function, "", "$u"), [(KnownRead::Undefined, true)]);
}

/// Refused, and folded to `wrong` once condition `x` is off.
#[track_caller]
fn needs(x: &str, src: &str, key: &str, wrong: KnownRead) {
    assert_eq!(known(src, "", key), [], ".{key} is known in\n{src}");
    let off = known(src, &format!("knownread-{x}"), key);
    assert!(
        off.iter().any(|(v, _)| *v == wrong),
        "knownread-{x}: .{key}: {off:?} in\n{src}"
    );
}

#[test]
fn a_store_a_read_may_run_before_is_not_there_from_the_start() {
    let late = with_class(&format!("{READ} (D.prototype as any).DB = 26; read();"));
    needs("present", &late, "DB", N26);
    let maybe = with_class(&format!(
        "if (Math.random() < 0.5) (D.prototype as any).DB = 26; {READ}"
    ));
    needs("present", &maybe, "DB", N26);
}

#[test]
fn a_second_value_is_no_constant() {
    let src = with_class(&format!(
        "(D.prototype as any).DB = 26; {READ} (D.prototype as any).DB = 27; read();"
    ));
    needs("point", &src, "DB", N26);
}

#[test]
fn receivers_that_disagree_have_no_one_value() {
    let two = "class A { a = 1; } class B { b = 1; }
        (A.prototype as any).DB = 26; (B.prototype as any).DB = 27;
        const l: any[] = [new A(), new B()];
        for (let i = 0; i < 2; i++) { const o = l[i]; console.log(o.DB); }";
    assert_eq!(known(two, "", "DB"), []);
    assert!(!known(two, "knownread-agree", "DB").is_empty());
}

#[test]
fn a_primitive_receiver_reads_its_own_prototype() {
    let src = with_class(
        "(D.prototype as any).DB = 26; const l: any[] = [new D(1), 'text', 5];
         for (let i = 0; i < 3; i++) { const o = l[i]; console.log(o.DB); }",
    );
    needs("prims", &src, "DB", N26);
}

#[test]
fn other_values_and_changes_are_refused() {
    for store in ["-0", "0.5", "NaN", "'s'", "{}", "() => 1"] {
        let src = with_class(&format!("(D.prototype as any).DB = {store}; {READ}"));
        assert_eq!(known(&src, "", "DB"), [], "{store}");
    }
    for change in [
        "l[1].DB = 5;",
        "l[1].$u = 5; (D.prototype as any).DB = 27;",
        "delete (D.prototype as any).DB;",
        "Object.defineProperty(D.prototype, 'DB', { get() { return 1; } });",
        "Object.setPrototypeOf(l[1], { DB: 1 });",
        "for (const k of ['D' + 'B']) (D.prototype as any)[k] = 3;",
        "Object.assign(D.prototype, { DB: 1 });",
        "const p: any = D.prototype; [p].forEach((q) => { q.DB = 28; });",
    ] {
        let src = with_class(&format!(
            "(D.prototype as any).DB = 26; {READ} {change} read();"
        ));
        assert_eq!(known(&src, "", "DB"), [], "{change}");
    }
}

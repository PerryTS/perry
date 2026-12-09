//! Rule CASE-TYPEOF (`Gen::case_narrow`): a clause of `switch (typeof x)`
//! (x a local) that only `case "string"` tests select holds only the
//! Strings of `x` (ECMA-262 14.12.2 CaseClauseIsSelected, 13.5.3 typeof
//! table), as rule T6 narrows `typeof x === "string"`. pino tools.js asJson:
//! `switch (typeof value) { case "string": asString(value) }`, where the
//! `str.slice(last, i)` of `_asString` ran String.prototype.slice on a redact
//! clone whose prototype may be `String.prototype`, and handed the clone to
//! unknown code. `PERRY_FACTS_CASE_TYPEOF=0` fails the first test.
use super::*;

fn src(clauses: &str) -> String {
    format!(
        r#"
        class Cell {{ witness = 1; }}
        const o: any = Object.create(String.prototype);
        o.cell = new Cell();
        let v: any = process.argv.length > 5 ? "abc" : o;
        let n = 0;
        switch (typeof v) {{
            {clauses}
        }}
        console.log((o.cell as Cell).witness, n);
    "#
    )
}

fn witness_escapes(pf: &ProgramFacts) -> bool {
    let sites: Vec<_> = pf.sites.iter().filter(|s| s.key == "witness").collect();
    assert_eq!(sites.len(), 1, "{sites:?}");
    matches!(sites[0].verdict, Verdict::No(_))
}

/// The "string" clause holds only the String: the slice of the object
/// (its chain String.prototype) never runs there, nothing is handed.
#[test]
fn string_clause_of_switch_typeof_holds_no_object() {
    let pf = facts(&src(r#"case "number": n++; break;
            case "string": n = v.slice(0, 1).length; break;"#));
    assert!(!witness_escapes(&pf));
}

/// Soundness (control, passes with the rule off too): a clause entered by
/// the fallthrough of another keeps the object, whose slice hands it.
#[test]
fn clause_entered_by_fallthrough_keeps_the_object() {
    let pf = facts(&src(r#"case "object": n++;
            case "string": n = v.slice(0, 1).length; break;"#));
    assert!(witness_escapes(&pf));
}

/// The pino asJson shape (both rules: the switch runs in an outlined
/// for-in body, rule FORIN-NARROW): the "string" clause hands the String
/// alone to `asString`, whose `str.slice` never runs on the object.
#[test]
fn pino_as_json_shape_hands_no_object() {
    let pf = facts(
        r#"
        class Cell { witness = 1; }
        const o: any = Object.create(String.prototype);
        o.cell = new Cell();
        function asString(str: any) { return str.slice(0, 1); }
        function redact(x: any) { return "r"; }
        const stringifiers: any = { a: redact };
        function asJson(obj: any) {
            let value;
            let propStr = "";
            for (const key in obj) {
                value = obj[key];
                if (Object.prototype.hasOwnProperty.call(obj, key) && value !== undefined) {
                    const stringifier = stringifiers[key];
                    switch (typeof value) {
                        case "undefined":
                        case "function":
                            continue;
                        case "number":
                            if (Number.isFinite(value) === false) { value = null; }
                        case "boolean":
                            if (stringifier) value = stringifier(value);
                            break;
                        case "string":
                            value = (stringifier || asString)(value);
                            break;
                        default:
                            value = "d";
                    }
                    if (value === undefined) continue;
                    propStr += key;
                }
            }
            return propStr;
        }
        console.log(asJson({ a: process.argv[2], b: o }), (o.cell as Cell).witness);
    "#,
    );
    assert!(!witness_escapes(&pf));
}

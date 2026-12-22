//! R-FORIN-OWN-GET: `dst[k] = s[k]` in `for (k in s)`, for a key the loop
//! found on the subject itself. EnumerateObjectProperties (ECMA-262
//! 14.7.5.9) yields a key only while the object has it, and OrdinaryGet
//! (10.1.8.1 step 1-3) returns an own property before it looks at the
//! prototype. So the copy of an own key takes the subject's own value,
//! never the built-in member of the same name on its chain
//! (three.js GLTFLoader: `gltfExtensions[name] = objectDef.extensions[name]`
//! copied `Function.prototype.call` for a key the program reads by name).
use super::*;

fn whole(src: &str, sabotage: Option<&str>) -> ProgramFacts {
    facts_with(
        src,
        FactsConfig {
            sabotage: sabotage.map(str::to_string),
            ..FactsConfig::default()
        },
    )
}

fn escape_with_field(pf: &ProgramFacts, key: &str) -> Option<String> {
    pf.templates
        .iter()
        .filter(|t| t.display.starts_with("t.ts"))
        .find(|t| t.fields.iter().any(|f| f.key == key))
        .unwrap_or_else(|| panic!("no t.ts template with field {key}\n{}", pf.dump_text()))
        .escape
        .clone()
}

/// `e` is a parsed object whose prototype is a built-in function and whose
/// key `call` the program reads by name (`pre`), so the copy handles `call`
/// as a named key. `dst.call.call(unknown, kept)`: were `dst.call`
/// `Function.prototype.call`, it would call `unknown` with this = `kept`.
fn src(pre: &str, lp: &str) -> String {
    format!(
        "const unknown: any = (globalThis as any)[process.argv[2]];
         const kept = {{ keptmark: 1 }};
         const j: any = JSON.parse(process.argv[3]);
         const e: any = j.ext;
         Object.setPrototypeOf(e, Object.prototype.valueOf);
         const seen = typeof e.call;
         {pre}
         const dst: any = Object.create(null);
         {lp}
         const f: any = dst.call;
         try {{ f.call(unknown, kept); }} catch (x) {{ console.log(seen); }}"
    )
}

const COPY: &str = "for (const name in e) { dst[name] = e[name]; }";

#[test]
fn the_copy_of_an_own_key_takes_no_builtin_member_of_that_name() {
    let pf = whole(&src("", COPY), None);
    assert_eq!(
        escape_with_field(&pf, "keptmark"),
        None,
        "{}",
        pf.dump_text()
    );
}

/// Negative control: the copy reads the key through the whole chain.
#[test]
fn sabotage_the_chain_read_takes_the_builtin_member() {
    let pf = whole(&src("", COPY), Some("forinownget"));
    assert!(
        escape_with_field(&pf, "keptmark").is_some(),
        "{}",
        pf.dump_text()
    );
}

/// A key deleted after the loop listed it is read from the chain.
#[test]
fn control_a_deleted_own_key_reads_the_chain() {
    let pf = whole(
        &src(
            "",
            "for (const name in e) { delete e[process.argv[4]]; dst[name] = e[name]; }",
        ),
        None,
    );
    assert!(
        escape_with_field(&pf, "keptmark").is_some(),
        "{}",
        pf.dump_text()
    );
}

/// The read of ANOTHER object under the loop key may miss the own key.
#[test]
fn control_another_object_reads_the_chain() {
    let pf = whole(
        &src(
            "const other: any = j.other;\n Object.setPrototypeOf(other, Object.prototype.valueOf);",
            "for (const name in e) { dst[name] = other[name]; }",
        ),
        None,
    );
    assert!(
        escape_with_field(&pf, "keptmark").is_some(),
        "{}",
        pf.dump_text()
    );
}

/// An enumerable member the program put on the chain is still copied.
#[test]
fn control_a_program_member_on_the_chain_is_copied() {
    let pf = whole(
        &src(
            "(Object.prototype as any).call = Function.prototype.call;",
            COPY,
        ),
        None,
    );
    assert!(
        escape_with_field(&pf, "keptmark").is_some(),
        "{}",
        pf.dump_text()
    );
}

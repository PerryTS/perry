//! ENUM3 and definitions: a descriptor whose `enumerable` may be true makes
//! an enumerable own key of its target (ECMA-262 10.1.6.3
//! ValidateAndApplyPropertyDescriptor), whatever it holds under `value`,
//! `get` and `set`, and a for-in over an object whose chain passes the target
//! yields it (14.7.5.9): `seen[k] = v` in the loop stores under it.
//! `PERRY_FACTS_SABOTAGE=enumdefine`: no definition makes a key enumerable.
use super::*;

/// `decl` declares the enumerated object `o`; `event` runs before the loop,
/// or (`late`) after it, and the loop runs again.
fn program(decl: &str, event: &str, late: bool) -> String {
    let (before, after) = if late { ("", event) } else { (event, "") };
    format!(
        "class Seen {{ sx = 4; }}
class First {{ q = 1; }}
{decl}
const seen: any = {{}};
function walk(x: any) {{ for (const k in x) {{ seen[k] = new Seen(); }} }}
{before}
walk(new First());
walk(o);
{after}
walk(o);
const v: any = seen.late; if (v) console.log(v.sx);
"
    )
}

/// Does `seen.late` hold what the loop stored?
fn stored(src: &str, sabotage: Option<&str>) -> bool {
    let pf = facts_with(
        src,
        FactsConfig {
            sabotage: sabotage.map(Into::into),
            ..Default::default()
        },
    );
    let sites: Vec<_> = pf
        .sites
        .iter()
        .filter(|s| s.key == "sx" && !s.is_call)
        .collect();
    assert_eq!(sites.len(), 1, "{src}");
    sites[0].top
        || objects_of(&sites[0].receivers)
            .iter()
            .any(|r| r.contains("Seen"))
}

/// (what declares `o`, the holder a definition is made on)
const HOLDERS: [(&str, &str); 7] = [
    (
        "class P { f1 = 1; } const o: any = new P();",
        "(P.prototype as any)",
    ),
    (
        "class B { b = 1; } class P extends B { f1 = 1; } const o: any = new P();",
        "(B.prototype as any)",
    ),
    (
        "function F(this: any) { this.f1 = 1; } const o: any = new (F as any)();",
        "(F.prototype as any)",
    ),
    (
        "const L: any = { b: 1 }; const o: any = Object.create(L);",
        "L",
    ),
    ("class P { f1 = 1; } const o: any = new P();", "o"),
    ("const o: any = { f1: 1 };", "o"),
    ("class P { static s = 1; } const o: any = P;", "o"),
];

const DESCRIPTORS: [&str; 5] = [
    "{ enumerable: true, value: 1 }",
    "{ enumerable: true, get() { return 1; } }",
    "{ enumerable: true, set(v: any) { } }",
    "{ enumerable: true, get() { return 1; }, set(v: any) { } }",
    "{ enumerable: true, get: undefined }",
];

#[test]
fn an_enumerable_definition_is_a_for_in_key_on_every_holder() {
    for (decl, on) in HOLDERS {
        for d in DESCRIPTORS {
            for event in [
                format!("Object.defineProperty({on}, 'late', {d});"),
                format!("Object.defineProperties({on}, {{ late: {d} }});"),
                format!("Reflect.defineProperty({on}, 'late', {d});"),
            ] {
                for late in [false, true] {
                    let src = program(decl, &event, late);
                    assert!(stored(&src, None), "{decl} {event} late={late}");
                }
            }
        }
    }
}

#[test]
fn a_legacy_accessor_definition_is_enumerable() {
    for (decl, on) in HOLDERS {
        for event in [
            format!("{on}.__defineGetter__('late', () => 1);"),
            format!("{on}.__defineSetter__('late', (v: any) => {{ }});"),
        ] {
            assert!(
                stored(&program(decl, &event, false), None),
                "{decl} {event}"
            );
        }
    }
}

#[test]
fn a_member_of_the_class_body_defined_again_is_enumerable() {
    let decl = "class P { f1 = 1; get late() { return 3; } } const o: any = new P();";
    for (event, want) in [
        ("", false),
        (
            "Object.defineProperty(P.prototype, 'late', { get() { return 1; } });",
            false,
        ),
        (
            "Object.defineProperty(P.prototype, 'late', { enumerable: true });",
            true,
        ),
        (
            "Object.defineProperty(P.prototype, 'late', { enumerable: true, get() { return 1; } });",
            true,
        ),
        (
            "(P.prototype as any).__defineGetter__('late', () => 1);",
            true,
        ),
    ] {
        assert_eq!(stored(&program(decl, event, false), None), want, "{event}");
    }
}

#[test]
fn a_definition_that_is_not_enumerable_is_no_key() {
    for (decl, on) in &HOLDERS[..3] {
        for d in [
            "{ get() { return 1; } }",
            "{ enumerable: false, get() { return 1; } }",
            "{ enumerable: undefined, set(v: any) { } }",
        ] {
            let event = format!("Object.defineProperty({on}, 'late', {d});");
            assert!(
                !stored(&program(decl, &event, false), None),
                "{decl} {event}"
            );
        }
    }
}

/// The descriptor's `enumerable` is what it holds when the definition runs,
/// a value the solve may learn after it met the definition.
#[test]
fn an_enumerable_value_known_later_counts() {
    for (decl, on) in HOLDERS {
        let event = format!(
            "const flags: any = {{ e: false }};
function def(d: any) {{ Object.defineProperty({on}, 'late', d); }}
function on2(b: any) {{ flags.e = b; }}
on2([1].length === 1);
def({{ enumerable: flags.e, get() {{ return 1; }} }});"
        );
        assert!(stored(&program(decl, &event, false), None), "{decl}");
    }
}

/// An old-style function's prototype: a loop over a class instance runs per
/// key, from a list of its own.
#[test]
fn the_control_misses_the_key() {
    let (decl, on) = HOLDERS[2];
    let event = format!(
        "Object.defineProperty({on}, 'late', {{ enumerable: true, get() {{ return 1; }} }});"
    );
    let src = program(decl, &event, false);
    assert!(stored(&src, None), "{decl}");
    assert!(!stored(&src, Some("enumdefine")), "{decl}");
}

//! PROCON7: a data descriptor under a named key of a builtin prototype the
//! realm does not declare whole (`Date.prototype`) creates or replaces that
//! one own property with the descriptor's value (ECMA-262 20.1.2.4
//! Object.defineProperty -> 7.3.8 DefinePropertyOrThrow -> 10.1.6.3
//! ValidateAndApplyPropertyDescriptor): no other key is written, no
//! accessor installed, and the value is what the descriptor holds. next's
//! Date patch (next/dist/server/node-environment-extensions/date.js
//! `createDate`: `Object.defineProperty(Date.prototype, "constructor",
//! { value: newConstructor })`) creates no unknown value: the nextjs first
//! ⊤ after PROCON6 was the array species read of `constructor`
//! (ArraySpeciesCreate, 10.4.2.3) seeing that define as a write through ⊤
//! ("member of a builtin prototype written through ⊤ [rule definekey]").

use super::*;

/// Every STOP block of a facts-only solve of `src`.
fn stop_blocks(src: &str) -> Vec<String> {
    let ast = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&ast, "t", "t.ts").expect("lowers");
    let mut cfg = FactsConfig::default();
    cfg.max_work.get_or_insert(50_000_000);
    crate::topstop::capture_on();
    let _ = compute(&[("t.ts".to_string(), &hir)], &cfg);
    crate::topstop::take_captured()
}

/// next's `createDate`: the constructor's own descriptors copied onto a
/// wrapper, and the wrapper defined as `Date.prototype.constructor`.
const PATCH: &str = r#"
class H { c: any = 0; g: any = 0; a: any = 0; }
const h = new H();
function createDate(originalConstructor: any) {
    const properties = Object.getOwnPropertyDescriptors(originalConstructor);
    const apply = Reflect.apply;
    const construct = Reflect.construct;
    const newConstructor = Object.defineProperties(function Date1(this: any) {
        if (new.target === undefined) {
            return apply(originalConstructor, undefined, arguments);
        }
        return construct(originalConstructor, arguments, new.target);
    }, properties);
    Object.defineProperty(originalConstructor.prototype, "constructor", {
        value: newConstructor
    });
    return newConstructor;
}
const D2 = createDate(Date);
"#;

/// The patch and a later array species read (`map`) create no ⊤ through
/// the definition: no read of a builtin prototype's member sees it as a
/// write of an unnamed value. (The defined function itself is stored on a
/// builtin prototype, where the runtime reads `constructor` by name: E20,
/// a separate rule.)
#[test]
fn date_constructor_define_creates_no_top() {
    let src = format!(
        "{PATCH}const a = [1, 2, 3].map((x) => x + 1);\nconsole.log(a.length, typeof D2);\n"
    );
    let stops: Vec<String> = stop_blocks(&src)
        .into_iter()
        .filter(|b| b.contains("written through") || b.contains("definekey"))
        .collect();
    assert!(stops.is_empty(), "{stops:#?}");
}

/// `constructor` read off a Date is the defined wrapper or the realm's
/// `Date`; a Date method read after the define stays the realm's method;
/// nothing unknown. What a `map` made is not in that list: the chain of an
/// Array is read through the collapsed builtin prototype, so its species is
/// the wrapper too, whose `@@species` unknown code may have written (it is
/// stored on a builtin prototype: E20), and `new` of that is unknown
/// (10.4.2.3 step 8). The Array itself stays one of the results.
#[test]
fn date_constructor_define_reads_its_value() {
    let pf = facts(&format!(
        "{PATCH}h.c = new Date(0).constructor;\nh.g = new Date(0).getTime;\nh.a = [1].map((x) => x);\nconsole.log(h.c, h.g, h.a);\n"
    ));
    for f in ["c", "g"] {
        let v = field(tmpl(&pf, "H"), f);
        assert!(!v.kind.top, "{f}: {:?}\n{}", v.kind, pf.dump_text());
    }
    let c = field(tmpl(&pf, "H"), "c");
    assert!(c.kind.funcs > 0, "{:?}\n{}", c.kind, pf.dump_text());
}

/// The definition changes `Date.prototype` alone (ECMA-262 10.1.6.3): a
/// read of `constructor` on the global object, whose chain reaches
/// `%Object.prototype%` and not `Date.prototype`, sees no write (the
/// nextjs first ⊤ after the define fix: "globalThis.constructor written by
/// unmodeled code [rule idxkey]").
#[test]
fn date_constructor_define_is_no_write_of_the_global_chain() {
    for form in [
        "(globalThis as any).constructor",
        "(globalThis as any)[[\"constructor\", \"x\"][h.a ? 0 : 1]]",
    ] {
        let pf = facts(&format!("{PATCH}h.c = {form};\nconsole.log(h.c);\n"));
        let c = field(tmpl(&pf, "H"), "c");
        assert!(!c.kind.top, "{form}: {:?}\n{}", c.kind, pf.dump_text());
    }
}

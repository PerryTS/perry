//! R-SYM-DEFINE: `Object.defineProperty(f, <known well-known Symbol>, d)` on
//! a program function defines that one key (ECMA-262 10.2: the
//! [[DefineOwnProperty]] of a function is the ordinary one; 7.1.19
//! ToPropertyKey keeps a Symbol). Before, it was a define under any key, so
//! every read of every key of `f` could return the defined value.
use super::*;

fn facts_with(src: &str, cfg: FactsConfig) -> crate::ProgramFacts {
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let pf = crate::compute(&[("t.ts".to_string(), &hir)], &cfg);
    assert!(pf.body_reach.complete, "activated");
    pf
}

fn program(key: &str) -> String {
    format!(
        "class Marker {{ m = 1; }}
class Other {{ v: any; constructor(v: any) {{ this.v = v; }} }}
const F: any = function () {{ return 0; }};
Object.defineProperty(F, {key}, {{ value: new Marker() }});
F.init = 5;
console.log(new Other(F.zzz).v);
"
    )
}

fn other_v(pf: &ProgramFacts) -> crate::KindFact {
    field(tmpl(pf, "Other"), "v").kind.clone()
}

fn marker(pf: &ProgramFacts) -> bool {
    let v = other_v(pf);
    v.top || v.objs.iter().any(|o| o.ends_with(":Marker"))
}

/// A define under a known well-known Symbol (zod `$constructor`:
/// `Symbol.hasInstance`) writes that key alone: `F.zzz` does not see it.
#[test]
fn a_symbol_define_on_a_function_writes_that_key_alone() {
    for key in [
        "Symbol.hasInstance",
        "Symbol.iterator",
        "Symbol.toPrimitive",
    ] {
        let pf = facts(&program(key));
        assert!(
            !marker(&pf),
            "{key}: {:?}\n{}",
            other_v(&pf),
            pf.dump_text()
        );
    }
}

/// Negative control: with the rule off (sabotage `symdef`) the define is an
/// any-key define and `F.zzz` may be the defined value.
#[test]
fn sabotage_symdef_makes_the_define_an_any_key_define() {
    let pf = facts_with(
        &program("Symbol.hasInstance"),
        FactsConfig {
            sabotage: Some("symdef".into()),
            ..Default::default()
        },
    );
    assert!(marker(&pf), "{:?}", other_v(&pf));
}

/// A define under a Symbol of unknown identity (a registry Symbol of a runtime name)
/// stays an any-key define: `F.zzz` may be the defined value.
#[test]
fn a_define_under_an_unknown_symbol_stays_any_key() {
    let pf = facts(&program("Symbol.for(process.argv[2])"));
    assert!(marker(&pf), "{:?}", other_v(&pf));
}

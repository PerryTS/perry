//! A getter under a Symbol of unknown identity that reads a Symbol key of its
//! own receiver (`Object.prototype.toString` reads `@@toStringTag`, ECMA-262
//! 20.1.3.6 step 15): the read is an access of the same accessor, so a call per
//! access has no end. One call per (holder, receiver layout) serves them all
//! (rule R-ACC-RECV).
use super::*;

fn solved(define: &str, read: &str) -> ProgramFacts {
    let src = format!(
        r#"class Mark {{ m = 1; }}
        class Out {{ v: any; constructor(v: any) {{ this.v = v; }} }}
        function make(): any {{ return new Mark(); }}
        const key: any = Symbol.toStringTag.valueOf();
        const o: any = {{ a: 1 }};
        {define}
        console.log({read});"#
    );
    let module = perry_parser::parse_typescript(&src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let cfg = FactsConfig {
        max_work: Some(500_000),
        ..FactsConfig::default()
    };
    crate::compute(&[("t.ts".to_string(), &hir)], &cfg)
}

#[test]
fn a_symbol_getter_that_reads_a_symbol_of_its_receiver_ends() {
    for define in [
        "o.__defineGetter__(key, Object.prototype.toString);",
        "Object.defineProperty(o, key, { get: Object.prototype.toString });",
    ] {
        let pf = solved(define, "Object.prototype.toString.call(o)");
        assert!(!pf.stats.aborted, "{define}: work {}", pf.stats.work);
    }
}

#[test]
fn every_symbol_read_gets_what_the_getter_returns() {
    let read = "new Out(o[Symbol.iterator]).v, o[Symbol.toStringTag]";
    for define in [
        "o.__defineGetter__(key, make);",
        "Object.defineProperty(o, key, { get: make });",
    ] {
        let pf = solved(define, read);
        assert!(!pf.stats.aborted, "{define}: work {}", pf.stats.work);
        let v = &field(tmpl(&pf, "Out"), "v").kind;
        assert!(
            v.top || v.objs.iter().any(|o| o.ends_with(":Mark")),
            "{define}: {v:?}"
        );
    }
}

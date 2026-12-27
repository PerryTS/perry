//! RTOBJ34: `process.chdir` runs the runtime's declaration
//! (perry-runtime process/exec_env.rs, `js_process_chdir_jsv`): a non-string
//! argument is inspected for its ERR_INVALID_ARG_TYPE message, a string names
//! the host's new working directory, nothing is kept or called and the
//! result is undefined. Called through its function value or as a method of
//! the process object (`process.chdir(__dirname)`, next standalone server.js)
//! it creates no unknown value (the nextjs first ⊤ after RTOBJ33: "argument
//! of builtin Process.chdir [rule builtincallee]").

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

const CALLS: &[(&str, &str)] = &[
    ("method_alias", "const p: any = process; p.chdir(X);"),
    ("value", "const f: any = process.chdir; f(X);"),
    ("comma", "(0, process.chdir)(X);"),
    ("optional", "process.chdir?.(X);"),
];

/// A string operand: no ⊤, the result is undefined.
#[test]
fn process_chdir_value_calls_create_no_top() {
    for (name, call) in CALLS {
        let src = format!(
            "class H {{ v: any = 0; }}\nconst h = new H();\nconst d: string = \"/tmp\";\n{}\nconsole.log(h.v);\n",
            call.replace("X);", "d);")
                .replacen("f(d);", "h.v = f(d);", 1)
        );
        let stops = stop_blocks(&src);
        assert!(stops.is_empty(), "{name}: {stops:#?}");
        let pf = facts(&src);
        let v = field(tmpl(&pf, "H"), "v");
        assert!(!v.kind.top, "{name}: {:?}\n{}", v.kind, pf.dump_text());
    }
}

/// An object operand is inspected for the error message only: the object and
/// what it holds stay known (no store into it, no escape).
#[test]
fn process_chdir_object_operand_stays_known() {
    for (name, call) in CALLS {
        let src = format!(
            "class P {{ n: number = 1; }}\nclass H {{ p: any = new P(); }}\nconst h = new H();\ntry {{ {} }} catch (e) {{}}\nconsole.log(h.p.n);\n",
            call.replace("X);", "h);")
        );
        let stops = stop_blocks(&src);
        assert!(stops.is_empty(), "{name}: {stops:#?}");
        let pf = facts(&src);
        let p = field(tmpl(&pf, "H"), "p");
        assert!(!p.kind.top, "{name}: {:?}\n{}", p.kind, pf.dump_text());
    }
}

//! RTOBJ34: the `path` methods of `node:path` (the default family) run
//! the runtime's declarations (perry-runtime path.rs): a string operand is
//! read as its text only, another value throws a fresh TypeError that names
//! no operand, `format` reads the five descriptor keys and ToString of each,
//! `parse` returns a fresh record of strings. Called as methods of the
//! module object (`path.relative(RUNTIME_PUBLIC_PATH, '.')`, next
//! [turbopack]_runtime.js) they create no unknown value (the nextjs first ⊤
//! after process.chdir: "argument of builtin Module(\"node:path\").relative
//! [rule builtincallee]").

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

const RECV: &[(&str, &str)] = &[
    ("module", "const p: any = path;"),
    ("require", "const p: any = require(\"path\");"),
];

const CALLS: &[&str] = &[
    "p.relative(X, \".\")",
    "p.join(X, \"a\")",
    "p.resolve(\"/r\", X)",
    "p.dirname(X)",
    "p.basename(X, \".js\")",
    "p.extname(X)",
    "p.normalize(X)",
    "p.isAbsolute(X)",
    "p.toNamespacedPath(X)",
    "p.parse(X).base",
    "p.format({ dir: X, base: \"b\" })",
    "p.matchesGlob(X, \"*.js\")",
];

/// A string operand: no ⊤, and the result is known.
#[test]
fn path_methods_create_no_top() {
    for (rn, recv) in RECV {
        for call in CALLS {
            let src = format!(
                "import * as path from \"path\";\nclass H {{ v: any = 0; }}\nconst h = new H();\nconst d: string = \"/tmp/x.js\";\n{recv}\nh.v = {};\nconsole.log(h.v);\n",
                call.replace('X', "d")
            );
            let stops = stop_blocks(&src);
            assert!(stops.is_empty(), "{rn} {call}: {stops:#?}");
            let pf = facts(&src);
            let v = field(tmpl(&pf, "H"), "v");
            assert!(!v.kind.top, "{rn} {call}: {:?}\n{}", v.kind, pf.dump_text());
        }
    }
}

/// An object operand is not read (or, for `format`, only read): it and what
/// it holds stay known.
#[test]
fn path_methods_object_operand_stays_known() {
    for (rn, recv) in RECV {
        for call in CALLS {
            let src = format!(
                "import * as path from \"path\";\nclass P {{ n: number = 1; }}\nclass H {{ p: any = new P(); }}\nconst h = new H();\n{recv}\ntry {{ {}; }} catch (e) {{}}\nconsole.log(h.p.n);\n",
                call.replace('X', "h")
            );
            let stops = stop_blocks(&src);
            assert!(stops.is_empty(), "{rn} {call}: {stops:#?}");
            let pf = facts(&src);
            let p = field(tmpl(&pf, "H"), "p");
            assert!(!p.kind.top, "{rn} {call}: {:?}\n{}", p.kind, pf.dump_text());
        }
    }
}

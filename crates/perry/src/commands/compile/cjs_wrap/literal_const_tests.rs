//! R-LITCONST (CJSGAP C1): a CommonJS factory's literal `const` is copied to
//! module scope, so the classes and helpers that read it hoist.

use std::path::PathBuf;

use super::hoist_classes::extract_top_level_class_decls;
use super::wrap_commonjs;

#[test]
fn a_literal_const_read_by_a_class_is_copied_and_the_class_hoists() {
    let src = r#"const INITIAL_SIZE = 10;
const NAME = 'v"\'1';
const NOTHING = null;
const MISSING = undefined;
const ON = true;
class Vector {
  constructor(size = INITIAL_SIZE) { this.size = size; this.name = NAME; this.n = NOTHING; this.m = MISSING; this.on = ON; }
}
exports.Vector = Vector;
"#;
    let (block, names, rest) = extract_top_level_class_decls(src);
    assert_eq!(names, ["Vector"]);
    assert!(
        block.starts_with(
            "const INITIAL_SIZE = 10;\nconst NAME = 'v\"\\'1';\nconst NOTHING = null;\nconst MISSING = undefined;\nconst ON = true;\nclass Vector"
        ),
        "{block}"
    );
    // The original stays in the factory.
    assert!(rest.contains("const INITIAL_SIZE = 10;"));
    assert!(!rest.contains("class Vector"));
}

#[test]
fn numeric_arithmetic_of_literals_and_earlier_consts_is_computed() {
    let src = r#"const MAXNONBACKPREDS = (32 * 1024); // safeguard
const PROXIMITY_RADIUS = 1;
const GOOD_VOXEL_SIZE = PROXIMITY_RADIUS * 2;
const HEX = 0xff_ff;
const NEG = -(3 % 2) + 1e-1;
class A {
  m() { return MAXNONBACKPREDS + GOOD_VOXEL_SIZE + HEX + NEG; }
}
exports.A = A;
"#;
    let (block, names, _) = extract_top_level_class_decls(src);
    assert_eq!(names, ["A"]);
    assert!(block.contains("const MAXNONBACKPREDS = 32768;"), "{block}");
    assert!(block.contains("const GOOD_VOXEL_SIZE = 2;"), "{block}");
    assert!(block.contains("const HEX = 65535;"), "{block}");
    assert!(block.contains("const NEG = -0.9;"), "{block}");
    // Not read by any hoisted code: no copy.
    assert!(!block.contains("const PROXIMITY_RADIUS"), "{block}");
}

#[test]
fn a_non_literal_let_destructured_or_later_const_keeps_its_reader_in_the_factory() {
    for src in [
        // not a literal (identity differs per evaluation)
        "const REQUIRED = new Sym(1);\nclass S { m() { return REQUIRED; } }\nexports.S = S;\n",
        // `let` is not admitted
        "let K = 1;\nclass S { m() { return K; } }\nexports.S = S;\n",
        // written const (throws in Node; never copied)
        "const K = 1;\nclass S { m() { K = 2; return K; } }\nexports.S = S;\n",
        // destructuring
        "const { K } = { K: 1 };\nclass S { m() { return K; } }\nexports.S = S;\n",
        // declared after a class that reads it (TDZ parity)
        "class S { m() { return K; } }\nconst K = 1;\nexports.S = S;\n",
        // declared after a helper that reads it, which the class calls
        "class S { m() { return h(); } }\nfunction h() { return K; }\nconst K = 1;\nexports.S = S;\n",
        // string concatenation / template / regex / bigint / octal escape
        "const K = 'a' + 1;\nclass S { m() { return K; } }\nexports.S = S;\n",
        "const K = `a`;\nclass S { m() { return K; } }\nexports.S = S;\n",
        "const K = /a/;\nclass S { m() { return K; } }\nexports.S = S;\n",
        "const K = 10n;\nclass S { m() { return K; } }\nexports.S = S;\n",
        "const K = '\\07';\nclass S { m() { return K; } }\nexports.S = S;\n",
        // declared after a helper that reaches a reader through another one
        "function g() { return h(); }\nconst K = 1;\nfunction h() { return K; }\nclass S { m() { return g(); } }\nexports.S = S;\n",
        // division by zero is not a finite number
        "const K = 1 / 0;\nclass S { m() { return K; } }\nexports.S = S;\n",
    ] {
        let (block, names, rest) = extract_top_level_class_decls(src);
        assert!(names.is_empty(), "{src}\n=> {block}");
        assert!(rest.contains("class S"), "{src}");
    }
}

#[test]
fn the_parsed_value_is_copied_whatever_way_the_declaration_is_written() {
    for (declaration, copy) in [
        ("const J = 2, K = J + 1;", "const K = 3;"),
        ("const K = 1\n+ 2;", "const K = 3;"),
        ("f(); const K = 1;", "const K = 1;"),
        ("const\n  K = /* a */ 'b';", "const K = 'b';"),
        ("const K = 017;", "const K = 15;"),
    ] {
        let src = format!("{declaration}\nclass S {{ m() {{ return K; }} }}\nexports.S = S;\n");
        let (block, names, _) = extract_top_level_class_decls(&src);
        assert_eq!(names, ["S"], "{src}");
        assert!(block.starts_with(&format!("{copy}\nclass S")), "{block}");
    }
}

#[test]
fn eval_or_with_in_the_factory_admits_nothing() {
    for src in [
        "const K = 1;\neval('0');\nclass S { m() { return K; } }\nexports.S = S;\n",
        "const K = 1;\nwith ({}) {}\nclass S { m() { return K; } }\nexports.S = S;\n",
    ] {
        let (_, names, _) = extract_top_level_class_decls(src);
        assert!(names.is_empty(), "{src}");
    }
    // A member named `with` / `eval` is not either.
    let src = "const K = 1;\nx.with(1); y.eval;\nclass S { m() { return K; } }\nexports.S = S;\n";
    let (_, names, _) = extract_top_level_class_decls(src);
    assert_eq!(names, ["S"]);
    // A class method named `with` (SOM's `static with(elem)`) is no statement.
    let src = "const K = 1;\nclass S { static with(e) { return K + e; } }\nexports.S = S;\n";
    let (block, names, _) = extract_top_level_class_decls(src);
    assert_eq!(names, ["S"], "{block}");
}

#[test]
fn a_helper_reading_a_literal_const_is_duplicated_with_its_class() {
    let src = r#"const prefix = "local:";
class Formatter {
  run(value) { return format(value); }
}
function format(value) { return prefix + value; }
exports.Formatter = Formatter;
"#;
    let (block, names, rest) = extract_top_level_class_decls(src);
    assert_eq!(names, ["Formatter"]);
    assert!(
        block.starts_with("const prefix = \"local:\";\nfunction format"),
        "{block}"
    );
    assert!(rest.contains("function format"));
}

#[test]
fn an_exported_copied_const_is_surfaced_under_a_mangled_binding() {
    let src = r#"const K = 7;
class S { m() { return K; } }
exports.S = S;
exports.K = K;
"#;
    let wrapped = wrap_commonjs(src, &PathBuf::from("/tmp/litconst/k.js"));
    assert!(wrapped.contains("const K = 7;\nclass S"), "{wrapped}");
    assert!(
        wrapped.contains("const __cjsexp_K = _cjs.K;\nexport { __cjsexp_K as K };"),
        "{wrapped}"
    );
    assert!(!wrapped.contains("export const K ="), "{wrapped}");
}

#[test]
fn the_flat_emission_declares_no_copy() {
    // `module.exports = Stack` whose class reads a non-literal local takes the
    // flat path (#4933): the body runs at module scope, so a copy of `K`
    // would redeclare it.
    let src = r#"const K = 1;
const natives = [].concat(K);
class Helper { m() { return K; } }
class Stack { m() { return natives; } }
module.exports = Stack;
"#;
    let wrapped = wrap_commonjs(src, &PathBuf::from("/tmp/litconst/flat.js"));
    assert!(wrapped.contains("export default Stack;"), "{wrapped}");
    assert_eq!(wrapped.matches("const K = 1;").count(), 1, "{wrapped}");
}

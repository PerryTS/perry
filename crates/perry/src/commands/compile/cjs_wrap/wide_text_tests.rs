//! The edits of a wrapped body are at byte positions of the source, also when
//! a class or an alias blanked before them has characters of several bytes.
use super::wrap::{WrapOptions, wrap_commonjs_with_addon_paths};

const WIDE: [&str; 3] = ["\u{e9}", "\u{2026}", "\u{1f600}"];

fn wrapped(source: &str, reloads: bool) -> String {
    let dir = tempfile::tempdir().unwrap();
    for name in ["x", WIDE[0], WIDE[1], WIDE[2]] {
        let file = dir.path().join(format!("{name}.cjs"));
        std::fs::write(file, "module.exports = { value: 1 };").unwrap();
    }
    let (result, _) = wrap_commonjs_with_addon_paths(
        source,
        &dir.path().join("entry.cjs"),
        WrapOptions {
            reloads,
            ..WrapOptions::default()
        },
        &mut Vec::new(),
        None,
    );
    if let Err(error) = perry_parser::parse_typescript(&result, "wrapped.ts") {
        panic!("{error:?}\n{result}");
    }
    result
}

#[test]
fn a_class_with_wide_text_moves_nothing_after_it() {
    for wide in WIDE {
        for (before, inside, after) in [
            (wide, "", ""),
            ("", wide, ""),
            ("", "", wide),
            (wide, wide, wide),
        ] {
            let source = format!(
                "const before = '{before}';\n\
                 class First {{ text() {{ return '{inside}{inside}'; }} }}\n\
                 function between() {{ return '{after}'; }}\n\
                 class Second {{ text() {{ return '{inside}'; }} }}\n\
                 function last() {{ return require('./x.cjs').value; }}\n\
                 exports.all = [before, First, between, Second, last];\n"
            );
            for reloads in [false, true] {
                let result = wrapped(&source, reloads);
                for line in [
                    format!("const before = '{before}';\n"),
                    format!("\nfunction between() {{ return '{after}'; }}\n"),
                    "\nfunction last() { return __perry_require_static_0().value; }\n".into(),
                    "\nexports.all = [before, First, between, Second, last];\n".into(),
                ] {
                    assert!(result.contains(&line), "{line}\n{result}");
                }
                for (name, text) in [("First", inside.repeat(2)), ("Second", inside.into())] {
                    let again = format!(
                        "\n;let {name} = __perry_cjs_again ? class {name} {{ text() {{ return '{text}'; }} }} : __perry_cjs_first_{name};\n"
                    );
                    assert_eq!(result.contains(&again), reloads, "{again}\n{result}");
                }
            }
        }
    }
}

/// The alias of a required parent is blanked too, and the name of its file may be wide.
#[test]
fn an_alias_with_wide_text_moves_nothing_after_it() {
    for wide in WIDE {
        let source = format!(
            "const Parent = require('./{wide}.cjs');\n\
             class Child extends Parent {{ text() {{ return 'plain'; }} }}\n\
             function last() {{ return require('./x.cjs').value; }}\n\
             exports.all = [Child, last];\n"
        );
        for reloads in [false, true] {
            let result = wrapped(&source, reloads);
            for line in [
                "\nfunction last() { return __perry_require_static_1().value; }\n",
                "\nexports.all = [Child, last];\n",
            ] {
                assert!(result.contains(line), "{line}\n{result}");
            }
        }
    }
}

//! `Module::module_lexical_ids`: the module-level `let` / `const` bindings,
//! by id. Every other module-level `Let` (a `var`, its hoisted placeholder,
//! the synthetic `export default <expr>` binding) is not lexical: it reads
//! `undefined` before its declarator runs (R-NS-VAR-EARLY in perry-wpfacts).

#![cfg(test)]

use super::*;
use crate::ir::{Module, Stmt};

fn lower(source: &str) -> Module {
    let parsed =
        perry_parser::parse_typescript(source, "lexical-ids.ts").expect("source should parse");
    lower_module(&parsed, "lexical-ids", "lexical-ids.ts").expect("source should lower")
}

fn lexical(module: &Module, local: &str) -> Vec<bool> {
    module
        .init
        .iter()
        .filter_map(|s| match s {
            Stmt::Let { id, name, .. } if name == local => {
                Some(module.module_lexical_ids.contains(id))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn module_let_const_are_lexical_var_and_default_are_not() {
    let m = lower(
        "export function early() { return [v, c, l, d]; }\n\
         export var v = { n: 1 };\n\
         export const c = { n: 2 };\n\
         export let l = { n: 3 };\n\
         export const { d } = { d: 4 };\n\
         { var b = 5; }\n\
         export default { n: 6 };",
    );
    assert_eq!(lexical(&m, "c"), [true]);
    assert_eq!(lexical(&m, "l"), [true]);
    assert_eq!(lexical(&m, "d"), [true]);
    let v = lexical(&m, "v");
    assert!(!v.is_empty() && v.iter().all(|x| !x), "var v: {v:?}");
    let b = lexical(&m, "b");
    assert!(!b.is_empty() && b.iter().all(|x| !x), "block var b: {b:?}");
    let d = lexical(&m, "default");
    assert!(!d.is_empty() && d.iter().all(|x| !x), "default: {d:?}");
}

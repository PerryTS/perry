//! The static-child cleanup (`expr::literal_strings::enabled`): a class-field
//! store of a static child emits no bookkeeping arm.

use crate::{compile_module, CompileOptions};

/// A class-field store of a static child (a String literal, a selection of
/// literals) emits no barrier (`write_barrier::with_static_child`) and, for
/// a pool atom, no demote: nothing is left for the pointer test and the
/// parent's remembering check to guard.
#[test]
fn a_static_child_store_has_no_bookkeeping_arm() {
    let source = "class Box {\n\
                    f: string = \"none\";\n\
                    g: any = null;\n\
                    lit(): void { this.f = \"white\"; }\n\
                    sel(c: boolean): void { this.f = c ? \"a\" : \"b\"; }\n\
                    obj(o: object): void { this.g = o; }\n\
                  }\n\
                  const b = new Box();\n\
                  b.lit(); b.sel(true); b.obj({});\n\
                  console.log(b.f, b.g);\n";
    let ast = perry_parser::parse_typescript(source, "lsb.ts").unwrap();
    let m = perry_hir::lower_module(&ast, "lsb", "lsb.ts").unwrap();
    let ir = String::from_utf8(
        compile_module(
            &m,
            CompileOptions {
                emit_ir_only: true,
                ..Default::default()
            },
        )
        .unwrap(),
    )
    .unwrap();
    // The bookkeeping arms of every body compiled for method `name`.
    let arms = |name: &str| -> usize {
        let symbol = format!("@perry_method_lsb__Box__{name}");
        let mut count = 0;
        let mut bodies = 0;
        let mut rest = ir.as_str();
        while let Some(at) = rest.find("\ndefine ") {
            let body = &rest[at + 1..];
            let end = body.find("\n}\n").map_or(body.len(), |e| e + 3);
            let head = body.lines().next().unwrap_or("");
            if head.contains(&format!("{symbol}(")) || head.contains(&format!("{symbol}$")) {
                bodies += 1;
                count += body[..end]
                    .matches("\nclass_field_set.gc_bookkeeping.")
                    .count();
            }
            rest = &body[end..];
        }
        assert!(bodies > 0, "no body for {name} in {ir}");
        count
    };
    assert_eq!(arms("lit"), 0, "{ir}");
    assert_eq!(arms("sel"), 0, "{ir}");
    // Any other value keeps its arm (and its `.done` join).
    assert!(arms("obj") > 0, "{ir}");
}

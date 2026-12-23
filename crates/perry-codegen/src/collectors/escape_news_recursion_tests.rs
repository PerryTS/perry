//! A constructor that makes a temporary of its own class: replacing the
//! temporary by scalars inlines the constructor into itself, without end.
use crate::{compile_module, CompileOptions};

/// Compile `source` on a small stack, so unbounded recursion fails at once.
fn ir(source: &'static str) -> String {
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(move || {
            let ast = perry_parser::parse_typescript(source, "self.ts").unwrap();
            let module = perry_hir::lower_module(&ast, "selfc", "self.ts").unwrap();
            let options = CompileOptions {
                emit_ir_only: true,
                ..Default::default()
            };
            String::from_utf8(compile_module(&module, options).unwrap()).unwrap()
        })
        .unwrap()
        .join()
        .unwrap()
}

fn constructor<'a>(ir: &'a str, class: &str) -> &'a str {
    let symbol = format!("__{class}_constructor(");
    let head = ir
        .lines()
        .find(|line| line.starts_with("define ") && line.contains(&symbol))
        .unwrap_or_else(|| panic!("no {class} constructor in\n{ir}"));
    let start = ir.find(head).unwrap();
    &ir[start..start + ir[start..].find("\n}").unwrap()]
}

/// The construction inside the constructor is one call of it.
fn calls(ir: &str, inside: &str, class: &str) -> usize {
    constructor(ir, inside)
        .matches(&format!("__{class}_constructor("))
        .count()
}

#[test]
fn a_temporary_of_the_class_itself_is_constructed_by_a_call() {
    let ir = ir("export class D {
           c: any;
           constructor(v: any) {
             if (typeof v === 'string') { this.c = v; }
             else { const t = new D(String(v)); this.c = t.c; }
           }
         }");
    // The body's own definition line names the symbol too.
    assert_eq!(calls(&ir, "D", "D"), 2, "{}", constructor(&ir, "D"));
}

#[test]
fn a_temporary_of_a_subclass_is_constructed_by_a_call() {
    let ir = ir("export class D {
           c: any;
           constructor(v: any) {
             if (typeof v === 'string') { this.c = v; }
             else { const t = new Leaf(String(v)); this.c = t.c; }
           }
         }
         export class Leaf extends D { constructor(v: any) { super(v); } }");
    assert_eq!(calls(&ir, "D", "Leaf"), 1, "{}", constructor(&ir, "D"));
}

#[test]
fn a_temporary_of_another_class_is_still_replaced() {
    let ir = ir(
        "class P { x: number; constructor(x: number) { this.x = x; } }
         export class Q {
           y: number;
           constructor(y: number) { const p = new P(y); this.y = p.x + 1; }
         }",
    );
    assert_eq!(calls(&ir, "Q", "P"), 0, "{}", constructor(&ir, "Q"));
}

/// The closure captures `d`; a copy of the constructor inlined there would
/// bind its own `d` under the same id.
#[test]
fn a_temporary_in_the_constructors_closure_is_constructed_by_a_call() {
    let ir = ir("export class D {
           v: any; k: any;
           constructor(d: any) {
             this.v = d;
             this.k = () => () => { const t = new D(d + 1); return t.v + d; };
           }
         }");
    let calls = ir
        .lines()
        .filter(|l| l.contains("__D_constructor(") && !l.starts_with("define "))
        .count();
    assert_eq!(calls, 1, "{ir}");
}

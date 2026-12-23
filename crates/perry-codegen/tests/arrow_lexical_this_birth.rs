//! An arrow that reads `this` keeps it in its reserved last capture slot, but
//! is born WITHOUT `CAPTURES_THIS_FLAG`: the flag says "a call with another
//! receiver must rebind this closure", which is never true for an arrow.
//!
//! The property-call site (`expr/method_site.rs`) calls a function value
//! directly exactly when the flag is clear; a flagged value leaves for the
//! by-name tower. So a flag on an arrow costs every `o.arrow()` a tower walk
//! without changing any result, and only a census of the births can see it.

use perry_codegen::{compile_module, CompileOptions};

const CAPTURES_THIS: u64 = 0x8000_0000;
const NO_THIS_REBIND: u64 = 0x4000_0000;

fn ir_of(source: &str) -> String {
    let ast = perry_parser::parse_typescript(source, "arrow_this.ts").unwrap();
    let mut hir = perry_hir::lower_module(&ast, "arrow_this", "arrow_this.ts").unwrap();
    perry_transform::lower_async_module_body(&mut hir);
    perry_transform::transform_async_to_generator(&mut hir);
    perry_transform::transform_generators_without_private_frames(&mut hir);
    let options = CompileOptions {
        is_entry_module: true,
        emit_ir_only: true,
        ..Default::default()
    };
    String::from_utf8(compile_module(&hir, options).unwrap()).unwrap()
}

/// The capture word (count and flags) of every closure birth with captures:
/// the constant OR-ed under the shape word of a birth header
/// (`%s = shl i64 %shape, 32` then `or i64 %s, <word>`).
fn birth_words(ir: &str) -> Vec<u64> {
    let mut high = "";
    let mut words = Vec::new();
    for line in ir.lines().map(str::trim) {
        if let Some((name, rest)) = line.split_once(" = ") {
            if rest.starts_with("shl i64 ") && rest.ends_with(", 32") {
                high = name;
            } else if let Some(word) = rest
                .strip_prefix("or i64 ")
                .and_then(|r| r.strip_prefix(high))
                .and_then(|r| r.strip_prefix(", "))
                .filter(|_| !high.is_empty())
                .and_then(|w| w.parse::<u64>().ok())
            {
                words.push(word);
            }
        }
    }
    words
}

#[test]
fn an_arrow_that_reads_this_is_born_without_the_rebind_flag() {
    for (what, source) in [
        (
            "class field",
            "class A { n = 1; h = (i: number) => this.n + i; } console.log(new A().h(2));",
        ),
        (
            "literal field in a method",
            "class A { n = 1; m() { return { f: () => this.n }; } } console.log(new A().m().f());",
        ),
        (
            "nested",
            "class A { n = 1; m() { return () => () => this.n; } } console.log(new A().m()()());",
        ),
        (
            "with new.target",
            "function F(this: any) { this.f = () => [this, new.target]; } console.log(new (F as any)().f());",
        ),
    ] {
        let ir = ir_of(source);
        let words = birth_words(&ir);
        assert!(
            words.iter().any(|w| w & 0x7f_ffff != 0),
            "{what}: the arrow keeps its `this` slot: {words:x?}\n{ir}"
        );
        assert!(
            words.iter().all(|w| w & CAPTURES_THIS == 0),
            "{what}: an arrow birth carries CAPTURES_THIS_FLAG: {words:x?}"
        );
    }
}

/// The flag still reaches the closures that are not arrows: the step of an
/// async method captures the method's `this` in the same slot.
#[test]
fn a_step_closure_keeps_the_flag() {
    let ir = ir_of(
        "class A { n = 1; async m(v: any) { const w = await v; return this.n + w; } }\n\
         new A().m(1).then((v: any) => console.log(v));",
    );
    let word = CAPTURES_THIS | NO_THIS_REBIND;
    assert!(
        ir.lines().any(|line| {
            line.split(|c: char| !c.is_ascii_digit() && c != '-')
                .filter_map(|t| t.parse::<i64>().ok())
                .any(|v| (v as u64) & word == word && (v as u64) & 0x3fff_0000 == 0)
        }),
        "the step closure lost its `this` flags"
    );
}

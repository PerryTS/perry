//! A local whose writes are int32s or element reads that may miss, and whose
//! every use is ToInt32 (`collectors/int_valued_ta_locals.rs`), kept in a
//! double slot because the facts give it no `I32` representation. The slot
//! may hold `undefined`, whose `fptosi` is poison: an i32 chain reads the
//! local with ToInt32.
use crate::codegen::{ElisionFacts, FactsRep, ProgramFactsView};
use perry_hir::{Module, Stmt};

const INT32_ARRAY: u8 = 4;

fn let_named(stmts: &[Stmt], wanted: &str) -> Option<u32> {
    stmts.iter().find_map(|s| match s {
        Stmt::Let { id, name, .. } if name == wanted => Some(*id),
        _ => None,
    })
}

/// The body of `f` in `source`, compiled with its local `e` in a double slot
/// and every element read site proven an `Int32Array`.
fn body(source: &str) -> String {
    let ast = perry_parser::parse_typescript(source, "miss.ts").unwrap();
    let m: Module = perry_hir::lower_module(&ast, "miss", "miss.ts").unwrap();
    let f = m.functions.iter().find(|f| f.name == "f").expect("f");
    let e = let_named(&f.body, "e").expect("let e");
    let mut elision = ElisionFacts::default();
    elision.local_reps.insert(e, FactsRep::F64);
    crate::collectors::for_each_expr_in_stmts(&f.body, &mut |e| {
        let site = crate::expr::ta_element_read::element_offset_of(e);
        if site != 0 && matches!(e, perry_hir::Expr::IndexGet { .. }) {
            elision.ta_elements.insert(site, INT32_ARRAY);
        }
    });
    let mut opts = crate::expr::class_field_barrier_tests::ir_opts();
    // The assertions read x86-64 IR: Apple arm64 converts to int32 in one
    // instruction.
    opts.target = Some("x86_64-unknown-linux-gnu".into());
    opts.program_facts = ProgramFactsView {
        elision: std::sync::Arc::new(elision),
        ..Default::default()
    };
    let ir = String::from_utf8(crate::compile_module(&m, opts).unwrap()).unwrap();
    ir.split("\ndefine ")
        .find(|d| {
            d.contains("alloca double")
                && d.lines()
                    .next()
                    .is_some_and(|l| l.contains("__f(") || l.contains("__f$"))
        })
        .unwrap_or_else(|| panic!("no body of f:\n{ir}"))
        .to_string()
}

/// How often `f` hands a value read from a double slot to an instruction
/// written `<before>%v<after>`.
fn slot_reads_into(f: &str, before: &str, after: &str) -> usize {
    f.lines()
        .filter_map(|l| l.split(before).nth(1)?.split(after).next())
        .filter(|v| {
            // A slot that may hold a pointer is loaded as one (`%v.rs4p`).
            f.contains(&format!("{v} = load double, ptr "))
                || f.contains(&format!("{v}.rs4p = load ptr addrspace(1), ptr "))
        })
        .count()
}

fn plain_conversions(f: &str) -> usize {
    slot_reads_into(f, "fptosi double ", " to i32")
}

/// The magnitude test ToInt32 starts with.
fn toint32_conversions(f: &str) -> usize {
    slot_reads_into(f, "@llvm.fabs.f64(double ", ")")
}

#[test]
fn a_slotless_read_that_may_miss_is_converted_with_toint32() {
    for value in [
        "e | 0",
        "e >> 1",
        "e >>> 0",
        "e & 255",
        "0 | e",
        "(e >> 1) + (e | 0)",
        "Math.imul(e | 0, 3)",
    ] {
        let f = body(&format!(
            "export function f(a: Int32Array, o: Uint32Array, j: number): void {{
               let e = a[9];
               if (j > 1) e = a[11];
               o[0] = {value};
             }}"
        ));
        assert_eq!(plain_conversions(&f), 0, "`{value}`:\n{f}");
        assert!(toint32_conversions(&f) > 0, "`{value}`:\n{f}");
    }
}

/// A local every write of which is an int32 needs no test.
#[test]
fn a_slotless_int32_local_keeps_the_plain_conversion() {
    let f = body(
        "export function f(j: number): number {
           let e = (j & 7) + 1;
           if (j > 1) e = (j & 3) + 2;
           return (e | 0) | 0;
         }",
    );
    assert!(plain_conversions(&f) > 0, "{f}");
    // `j & 7` and `j & 3` convert the parameter; `e` adds none.
    assert_eq!(toint32_conversions(&f), 2, "{f}");
}

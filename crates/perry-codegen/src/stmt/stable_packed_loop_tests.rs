//! #13660: rejected fast clones must not leave executable admission work.

fn compile(source: &str) -> String {
    let ast = perry_parser::parse_typescript(source, "packed_admission.ts").unwrap();
    let hir = perry_hir::lower_module(&ast, "packed_admission", "packed_admission.ts").unwrap();
    String::from_utf8(
        crate::compile_module(
            &hir,
            crate::CompileOptions {
                emit_ir_only: true,
                target: Some("aarch64-apple-darwin".into()),
                ..Default::default()
            },
        )
        .unwrap(),
    )
    .unwrap()
}

fn simplify(ir: &str) -> String {
    // Only remove unreachable CFG and dead instructions: no inlining or
    // runtime knowledge may hide an otherwise executable admission call.
    crate::inprocess::statepoint_rewritten_ir_with_passes(
        ir,
        "aarch64-apple-darwin",
        "packed_admission",
        "function(simplifycfg,dce)",
    )
    .unwrap()
}

fn probe_ir(body: &str) -> String {
    compile(&format!(
        r#"
        export function probe(steps: number[], cells: number[], origin: number): boolean {{
            for (let j = 0; j < steps.length; j++) {{ {body} }}
            return false;
        }}
        "#
    ))
}

#[test]
fn rejected_clone_has_no_live_admission_or_descriptor() {
    let ir = probe_ir(
        r#"
        const square = origin + (steps[j] ?? 0);
        if (square >= 0 && square < 128 && (square & 0x88) === 0 && (cells[square] ?? 0) === 2)
            return true;
        "#,
    );
    assert!(
        ir.contains("for.stable_packed_fast"),
        "fixture must attempt a fast clone: {ir}"
    );
    let ir = simplify(&ir);
    assert!(
        !ir.contains("call i64 @js_packed_arraylike_loop_guard_live("),
        "rejected clone left admission live: {ir}"
    );
    assert!(
        !ir.contains("alloca [7 x i64]"),
        "rejected clone left an unused descriptor: {ir}"
    );
    assert!(
        !ir.contains("for.stable_packed_fast"),
        "rejected clone survived: {ir}"
    );
    assert!(
        ir.contains("for.stable_packed_slow"),
        "fallback must survive: {ir}"
    );
}

#[test]
fn usable_clone_keeps_admission_and_descriptor() {
    // An erased receiver exercises stable-packed admission rather than the
    // earlier typed packed-f64 tier.
    let ir = compile(
        r#"
        export function probe(steps: any): boolean {
            for (let j = 0; j < steps.length; j++) {
                if ((steps[j] | 0) === 2) return true;
            }
            return false;
        }
    "#,
    );
    let ir = simplify(&ir);
    assert!(
        ir.contains("call i64 @js_packed_arraylike_loop_guard_live("),
        "usable clone lost admission: {ir}"
    );
    assert!(
        ir.contains("alloca [7 x i64]"),
        "usable clone lost its descriptor: {ir}"
    );
    assert!(
        ir.contains("for.stable_packed_fast"),
        "usable fast clone must survive: {ir}"
    );
    assert!(
        ir.contains("for.stable_packed_slow"),
        "admission failure must retain fallback: {ir}"
    );
}

/// The number of reads of `row[j]` that may take the value an earlier read of
/// the same iteration kept, in a loop over the rows of a captured array.
fn kept_reads(body: &str) -> usize {
    let ir = compile(&format!(
        r#"
        export function make(rows: any, other: any, x: any, y: any, bytes: Uint32Array) {{
            return () => {{
                let s: any = 0;
                for (let i = 0, n = rows.length; i < n; i++) {{
                    const row = rows[i];
                    const [cx, cy] = [x, y];
                    for (let j = 0, k = row.length; j < k; j++) {{ {body} }}
                }}
                return s;
            }};
        }}
        "#
    ));
    assert!(
        ir.contains("\nstable_packed.indexed_read.proof_clean")
            || ir.contains("call i64 @js_packed_ecs_u32_loop_guard("),
        "{body}: the rows have no guarded loop"
    );
    ir.matches("\nstable_packed.indexed_read.cache_hit").count()
}

#[test]
fn a_repeated_read_keeps_its_value_only_where_no_store_can_reach_the_row() {
    for body in [
        "s ^= row[j]; s ^= row[j];",
        "s += row[j]; if (j > 2) s += 1; s += row[j];",
        "s ^= row[j]; bytes[j] = 1; s ^= row[j];",
        "s += Math.abs(row[j]); if (j > 2 && other.on) s = other.f; s -= row[j] * 2;",
        "cx[row[j]] = cy[row[j]]; cy[row[j]] = cx[row[j]];",
    ] {
        assert!(kept_reads(body) > 0, "{body}");
    }
    for body in [
        "s ^= row[j]; row[j] = 2.5; s ^= row[j];",
        "s ^= row[j]; other[j] = 2.5; s ^= row[j];",
        "s ^= row[j]; if (j > 2) row[j] = 2.5; s ^= row[j];",
        "s ^= row[j]; if (j > 2) (row as number[])[j] = 2.5; s ^= row[j];",
        "s ^= row[j]; for (let q = j; q <= j; q++) row[q] = 2.5; s ^= row[j];",
        "s ^= row[j]; switch (j) { case 3: row[j] = 2.5; } s ^= row[j];",
        "s ^= row[j]; j > 2 && (row[j] = 2.5); s ^= row[j];",
        "s ^= row[j]; if (j > 2) row[j]++; s ^= row[j];",
        "s ^= row[j]; if (j > 2) row.pop(); s ^= row[j];",
    ] {
        assert_eq!(kept_reads(body), 0, "{body}");
    }
}

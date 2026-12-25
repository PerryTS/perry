//! BIGINT64: chains of BigInts proven to fit 64 bits are `i64` instructions,
//! and nothing else is.

fn compile(source: &str) -> String {
    compile_proving(source, &[])
}

/// Compiles `source` with the whole-program facts proving every call of the
/// `methods` reads its intrinsic member (`native_member_calls`).
fn compile_proving(source: &str, methods: &[&str]) -> String {
    compile_with(source, methods, &[])
}

/// [`compile_proving`], with the facts giving each named parameter `I64`
/// and its interval.
fn compile_with(source: &str, methods: &[&str], params: &[(&str, (i64, i64))]) -> String {
    let ast = perry_parser::parse_typescript(source, "big64.ts").unwrap();
    let m = perry_hir::lower_module(&ast, "big64", "big64.ts").unwrap();
    let hir = format!("{m:?}");
    let mut proven = std::collections::BTreeSet::new();
    for method in methods {
        let key = format!("property: \"{method}\", byte_offset: ");
        for (at, _) in hir.match_indices(&key) {
            let digits: String = hir[at + key.len()..]
                .chars()
                .take_while(char::is_ascii_digit)
                .collect();
            proven.insert(digits.parse::<u32>().unwrap());
        }
    }
    let mut elision = crate::ElisionFacts {
        native_member_calls: proven.into(),
        ..Default::default()
    };
    for (name, range) in params {
        let key = format!(", name: \"{name}\", ");
        let at = hir.find(&key).unwrap();
        let id = hir[..at]
            .rsplit("id: ")
            .next()
            .unwrap()
            .parse::<u32>()
            .unwrap();
        elision.local_reps.insert(id, crate::codegen::FactsRep::I64);
        elision.int64_ranges.insert(id, *range);
    }
    let opts = crate::CompileOptions {
        emit_ir_only: true,
        program_facts: crate::ProgramFactsView {
            elision: std::sync::Arc::new(elision),
            ..Default::default()
        },
        ..Default::default()
    };
    String::from_utf8(crate::compile_module(&m, opts).unwrap()).unwrap()
}

fn body<'a>(ir: &'a str, name: &str) -> &'a str {
    let at = ir
        .find(&format!("@perry_fn_big64__{name}("))
        .and_then(|p| {
            ir[..p]
                .rfind("define ")
                .filter(|d| !ir[*d..p].contains('\n'))
        })
        .unwrap_or_else(|| panic!("no body for {name}: {ir}"));
    let end = ir[at..].find("\n}\n").unwrap() + at;
    &ir[at..end]
}

/// Calls into the BigInt runtime: an allocation or a generic operator.
fn bigint_calls(body: &str) -> Vec<&str> {
    body.lines()
        .filter(|l| {
            l.contains("call ")
                && (l.contains("@js_bigint_")
                    || l.contains("@js_dynamic_")
                    || l.contains("@js_number_from_value"))
        })
        .collect()
}

const SOURCE: &str = r#"
    function hB(n: number): number {
        let h = 0xcbf29ce484222325n;
        for (let i = 0; i < n; i++) h = BigInt.asUintN(64, (h ^ BigInt(i & 255)) * 0x100000001b3n);
        return Number(h & 0xffffffn);
    }
    function masked(count: number): number {
        const P = 0x100000001b3n;
        let h = 0xcbf29ce484222325n;
        for (let i = 0; i < count; i++) h = ((h ^ BigInt(i & 255)) * P) & 0xffffffffffffffffn;
        return Number(h >> 40n);
    }
    function signed(n: number): boolean {
        let s = -5n;
        for (let i = 0; i < n; i++) s = BigInt.asIntN(64, s * 0x5851f42d4c957f2dn + BigInt(i | 0));
        return s < 0n;
    }
    function unsignedLess(n: number): boolean {
        let a = 1n;
        for (let i = 0; i < n; i++) a = BigInt.asUintN(64, a * 3n);
        return a < 0x8000000000000000n;
    }
    function unwrapped(n: number): bigint {
        let h = 3n;
        for (let i = 0; i < n; i++) h = h * 3n;
        return h;
    }
    function captured(n: number): bigint {
        let h = 1n;
        const f = () => { h = BigInt.asUintN(64, h * 3n); };
        for (let i = 0; i < n; i++) f();
        return h;
    }
    function unknownNumber(x: number): bigint {
        let h = 1n;
        h = BigInt.asUintN(64, h * BigInt(x));
        return h;
    }
    function elements(n: number): number {
        const a = new BigUint64Array(8);
        let h = 0n;
        for (let i = 0; i < n; i++) h = BigInt.asUintN(64, h ^ a[i & 7]);
        return Number(h & 0xffn);
    }
    function view(n: number): number {
        const v = new DataView(new ArrayBuffer(16));
        let h = 1n;
        for (let i = 0; i < n; i++) h = BigInt.asUintN(64, h * 3n + v.getBigUint64(0, true));
        return Number(h & 0xffn);
    }
    console.log(view(3), hB(3), masked(3), signed(3), unsignedLess(3), unwrapped(3), captured(3), unknownNumber(3), elements(3));
"#;

#[test]
fn a_wrapped_hash_loop_calls_no_bigint_runtime() {
    let ir = compile(SOURCE);
    for name in ["hB", "masked", "signed", "unsignedLess"] {
        let b = body(&ir, name);
        assert!(
            bigint_calls(b).is_empty(),
            "{name}: no BigInt allocation or generic operator: {:?}\n{b}",
            bigint_calls(b)
        );
        assert!(
            b.contains("mul i64"),
            "{name}: the product is one i64 mul: {b}"
        );
    }
    assert!(
        body(&ir, "hB").contains("uitofp i64"),
        "Number(u64) converts unsigned"
    );
    assert!(
        body(&ir, "signed").contains("icmp slt i64"),
        "signed carrier compares signed"
    );
    assert!(
        body(&ir, "unsignedLess").contains("icmp ult i64"),
        "unsigned carrier compares unsigned"
    );
}

#[test]
fn values_that_do_not_fit_keep_the_exact_runtime() {
    let ir = compile(SOURCE);
    let b = body(&ir, "unwrapped");
    assert!(
        b.contains("@js_dynamic_mul("),
        "an unbounded product stays exact: {b}"
    );
    let b = body(&ir, "captured");
    assert!(
        !bigint_calls(b).is_empty(),
        "a local a closure writes keeps its boxed BigInt: {b}"
    );
    let b = body(&ir, "unknownNumber");
    assert!(
        b.contains("@js_bigint_from_f64("),
        "BigInt(x) of an unproven Number keeps its conversion (RangeError, TypeError): {b}"
    );
}

#[test]
fn a_bigint_element_read_is_an_i64_load_with_a_cold_runtime_exit() {
    let ir = compile(SOURCE);
    let b = body(&ir, "elements");
    assert!(b.contains("load i64"), "{b}");
    assert!(
        b.contains("@js_dyn_index_get("),
        "the exit is the complete [[Get]]: {b}"
    );
    assert!(
        !b.contains("@js_dynamic_bitxor(double %"),
        "the xor itself is native; only the cold throw names the operator: {b}"
    );
}

#[test]
fn a_dataview_bigint_read_joins_the_chain_as_its_low_bits() {
    let b = body(&compile(SOURCE), "view").to_owned();
    assert!(
        b.contains("@js_dynamic_mul("),
        "an unproven getter may be replaced: its value is any value: {b}"
    );
    let ir = compile_proving(SOURCE, &["getBigUint64"]);
    let b = body(&ir, "view");
    assert!(
        !b.contains("@js_dynamic_"),
        "the read's BigInt is unboxed; its sum and product are i64: {b}"
    );
    assert!(b.contains("mul i64"), "{b}");
}

#[test]
fn bigint_of_a_number_the_program_facts_bound_fits() {
    let source = r#"
        function seeded(count: number, seed: number): bigint {
            let h = 0xcbf29ce484222325n ^ BigInt(seed);
            for (let i = 0; i < count; i++) h = ((h ^ BigInt(i & 255)) * 0x100000001b3n) & 0xffffffffffffffffn;
            return h;
        }
        console.log(seeded(3, Number(process.argv[2]) >>> 0));
    "#;
    // Every variant of the body (the specialized clones and the generic).
    let variants = |ir: &str| -> String {
        ir.split("\ndefine ")
            .filter(|d| {
                d.lines()
                    .next()
                    .is_some_and(|l| l.contains("@perry_fn_big64__seeded"))
            })
            .map(|d| d.split("\n}\n").next().unwrap().to_owned())
            .collect()
    };
    let b = variants(&compile(source));
    assert!(
        b.contains("@js_dynamic_mul("),
        "an unbounded seed keeps the runtime: {b}"
    );
    let b = variants(&compile_with(
        source,
        &[],
        &[("seed", (0, u32::MAX.into()))],
    ));
    assert!(!b.contains("@js_dynamic_"), "{b}");
    assert!(b.contains("mul i64"), "{b}");
}

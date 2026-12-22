//! Rule R-PFX-COMMON-HEAD (ECMA-262 13.15.3, 7.1.19) through the whole
//! pass: a key `"C:" + id + sep` whose product passes the prefix limit still
//! starts with `C:`, so it is never the key `"node:"`.

/// `id` is one of 256 two-digit constants after a free part (the shape of
/// three.js `generateUUID`), `sep` one of two, so the last `+` has more
/// products than the limit.
fn program() -> String {
    let lut: Vec<String> = (0..256).map(|i| format!("\"{i:02x}\"")).collect();
    format!(
        "function sink(m: number): number {{ return m & 7; }}\n\
         const lut = [{}];\n\
         const r = process.argv.length;\n\
         const id = String(process.argv[2]) + lut[r & 255];\n\
         const sep = r & 1 ? \":\" : \";\";\n\
         const table: any = {{}};\n\
         table[\"node:\"] = 5;\n\
         table[\"C:\" + id + sep] = \"text\";\n\
         console.log(sink(table[\"node:\"]));\n",
        lut.join(", ")
    )
}

fn sink_is_int(sabotage: Option<&str>) -> (bool, String) {
    let cfg = crate::FactsConfig {
        sabotage: sabotage.map(str::to_owned),
        ..Default::default()
    };
    let src = program();
    let module = perry_parser::parse_typescript(&src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let d = crate::compute(&[("t.ts".to_string(), &hir)], &cfg).dump_text();
    let int = d
        .lines()
        .any(|l| l.starts_with("# signature module=0 func=0 params=(i32"));
    (int, d)
}

/// `PERRY_FACTS_SABOTAGE` in the environment reaches this test: with
/// `pfxhead` it is red.
#[test]
fn a_headed_product_key_keeps_its_store_off_another_head() {
    let env = std::env::var("PERRY_FACTS_SABOTAGE").ok();
    let (int, d) = sink_is_int(env.as_deref());
    assert!(int, "{d}");
}

/// Negative control `pfxhead`: the product keeps no head, `(X, ":")` may
/// spell `"node:"`, and the read sees the stored text.
#[test]
fn the_sabotage_loses_the_head() {
    let (int, d) = sink_is_int(Some("pfxhead"));
    assert!(!int, "{d}");
}

//! R-CONCAT at the HIR boundary, including the two operand wake-ups.
use crate::model::{STRS_SET0, prim};

fn result(body: &str) -> Option<Vec<String>> {
    let source = format!("function result() {{ {body} }} console.log(result());");
    let ast = perry_parser::parse_typescript(&source, "t.ts").unwrap();
    let hir = perry_hir::lower_module(&ast, "t", "t.ts").unwrap();
    let mut g = crate::r#gen::Gen::new(vec![("t.ts", &hir)], false, false);
    g.m.max_work = 50_000_000;
    g.register_all();
    g.link_exports();
    g.walk_all();
    g.m.solve();
    let mut m = g.m;
    assert!(!m.aborted && !m.work_exceeded());
    let ret = m
        .funcs
        .iter()
        .find(|f| f.name.ends_with(":result"))
        .unwrap()
        .ret;
    let n = &m.nodes[ret as usize];
    assert_ne!(n.prim & prim::STR, 0, "{body}");
    let s = n.strs;
    if s < STRS_SET0 {
        return None;
    }
    let atoms = m.flat_atoms(s);
    if atoms.iter().any(|&a| m.atom_is_mark(a)) {
        return None;
    }
    let mut out: Vec<_> = atoms.iter().map(|&a| m.atoms[a as usize].clone()).collect();
    out.sort();
    Some(out)
}

#[test]
fn nested_sums_and_template_parts() {
    let start = r#"const a = Math.random() ? "x" : "y";
                   const b = Math.random() ? "1" : "2";
                   const c = Math.random() ? "p" : "q";"#;
    for expr in [
        "a+b+c",
        "(a+b)+c",
        "a+(b+c)",
        "`${a}${b}${c}`",
        "`${a+b}${c}`",
    ] {
        let v = result(&format!("{start} return {expr};"));
        assert_eq!(
            v.unwrap(),
            ["x1p", "x1q", "x2p", "x2q", "y1p", "y1q", "y2p", "y2q"],
            "{expr}"
        );
    }
    assert!(result(&format!("{start} const s = a+b; return s+c;")).is_none());
    assert!(result(r#"let s = ""; while (Math.random()) s = s+"x"; return s;"#).is_none());
}

fn choices(n: usize) -> String {
    (1..n).fold("'0'".to_string(), |rest, i| {
        format!("Math.random() ? '{i}' : {rest}")
    })
}

#[test]
fn product_guard_applies_to_each_sum() {
    for n in [16, 17] {
        let body = format!(
            "const a = {}; const b = {}; return ('a'+a)+('b'+b);",
            choices(n),
            choices(16)
        );
        assert_eq!(result(&body).map(|v| v.len()), (n == 16).then_some(256));
    }
}

#[test]
fn swizzle_loop_defines_all_four_letter_names() {
    let src = r#"
        const swizzleA = ['x', 'y', 'z', 'w'];
        const map: any = {};
        function setSwizzle(k: string) { map[k] = { get() { return 1; } }; }
        for (let a = 0; a < 4; ++a)
          for (let b = 0; b < 4; ++b)
            for (let c = 0; c < 4; ++c)
              for (let d = 0; d < 4; ++d)
                setSwizzle(swizzleA[a]+swizzleA[b]+swizzleA[c]+swizzleA[d]);
        const target: any = {};
        Object.defineProperties(target, map);
        console.log(target.xyzw);
    "#;
    let ast = perry_parser::parse_typescript(src, "t.ts").unwrap();
    let hir = perry_hir::lower_module(&ast, "t", "t.ts").unwrap();
    let mut cfg = crate::FactsConfig::default();
    cfg.max_work = Some(50_000_000);
    let (mut g, _, _) = crate::generate(
        &[("t.ts", &hir)],
        &cfg,
        None,
        None,
        None,
        crate::Hold::Midway,
        std::time::Instant::now(),
        0,
    );
    g.m.solve();
    let m = &g.m;
    assert!(!m.aborted && !m.work_exceeded());
    assert!(m.define_any.is_empty());
    let keys: std::collections::BTreeSet<_> = m
        .define_map_done
        .iter()
        .map(|&(_, _, _, a)| m.atoms[a as usize].as_str())
        .collect();
    assert_eq!(keys.len(), 256);
    assert!(keys.contains("xyzw") && keys.contains("wwww"));
}

#[test]
fn uuid_table_and_pg_delta_templates_stay_open() {
    let lut = (0..256)
        .map(|i| format!("'{i:02x}'"))
        .collect::<Vec<_>>()
        .join(",");
    let uuid = (0..16)
        .map(|i| format!("lut[(d >> {}) & 255]", 8 * (i % 4)))
        .collect::<Vec<_>>()
        .join("+");
    assert!(
        result(&format!(
            "const lut=[{lut}]; const d=Math.random()*4294967296|0; return {uuid};"
        ))
        .is_none()
    );

    // pg-delta extract/scope.ts, in substitution order. Only the sizes of
    // the sets and the intervening constant parts matter for this test.
    for sizes in [
        &[7, 8, 7, 7, 8, 8, 7, 8, 8, 7, 8, 7, 8, 8, 7, 7, 8, 7][..],
        &[4, 5, 4, 4, 4, 5, 4],
    ] {
        let mut sql = String::from("return `SELECT ");
        for &n in sizes {
            sql.push_str(&format!("${{{}}}, ", choices(n)));
        }
        sql.push_str("1`;");
        assert!(result(&sql).is_none());
    }
}

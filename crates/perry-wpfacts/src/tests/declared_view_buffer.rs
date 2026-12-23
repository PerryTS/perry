//! A typed array, Buffer or DataView that a realm declaration makes
//! (`fresh(Uint8Array.prototype)`) views an ArrayBuffer: a new view over its
//! `.buffer` is no owner of its bytes (R-TA-SITE).

use crate::FactsConfig;

/// Expressions whose value one declaration makes, one view kind or more each.
const VIEWS: &[&str] = &[
    "(await new ReadableStream({ type: 'bytes' } as any).getReader({ mode: 'byob' } as any).read(new Uint8Array(new ArrayBuffer(16)))).value",
    "await (new Blob(['a']) as any).bytes()",
    "await (new Response('a') as any).bytes()",
    "fs.readFileSync('f')",
    "fs.readlinkSync('f', { encoding: 'buffer' } as any)",
    "cp.execSync('echo')",
    "cp.spawnSync('echo').stdout",
    "cp.execFileSync('echo')",
    "new Uint8Array(4)",
    "Buffer.alloc(4)",
];

/// The facts' verdict on `all[0]`, by its dump line.
fn site(view: &str) -> String {
    let src = format!(
        "import fs from 'node:fs'; import cp from 'node:child_process';\n\
         const value: any = {view};\n\
         const all = new Uint8Array(value.buffer);\nconsole.log(all[0]);\n"
    );
    let module = perry_parser::parse_typescript(&src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let cfg = FactsConfig {
        diagnostics: true,
        max_work: Some(50_000_000),
        ..FactsConfig::default()
    };
    let facts = crate::compute(&[("t.ts".to_string(), &hir)], &cfg);
    assert!(!facts.stats.aborted);
    let offset = src.find("all[0]").unwrap() + 1;
    let head = format!("# ta_element module=0 offset={offset} ");
    let mut lines = facts.rep_probe.iter().filter(|l| l.starts_with(&head));
    let line = lines
        .next()
        .unwrap_or_else(|| panic!("{view}: no `{head}`"));
    line[head.len()..].to_string()
}

#[test]
fn a_view_over_a_declared_views_buffer_is_no_owner() {
    for view in VIEWS {
        assert_eq!(site(view), "refused=receiver:not-owner", "{view}");
    }
}

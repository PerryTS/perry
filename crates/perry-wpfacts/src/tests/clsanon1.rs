//! CLSANON1: a capture refresh of a class that keeps per-instance capture
//! snapshots (`RefreshClassExprCaptures` without a class environment) writes
//! the evaluated class object's capture array: the template's capture slots,
//! the ones its members read. No unknown code (the nextjs first ⊤ after
//! CLSENV1: commander's `Command`, a factory-local class with a dynamic
//! parent that constructs itself and captures the factory's bindings).

use super::*;

/// Every STOP block of a facts-only solve of `src`.
fn stop_blocks(src: &str) -> Vec<String> {
    let ast = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&ast, "t", "t.ts").expect("lowers");
    let mut cfg = FactsConfig::default();
    cfg.max_work.get_or_insert(50_000_000);
    crate::topstop::capture_on();
    let _ = compute(&[("t.ts".to_string(), &hir)], &cfg);
    crate::topstop::take_captured()
}

/// The commander shape: a module factory's class extends a required parent,
/// constructs itself in a member and captures an object literal of the
/// factory; the factory runs twice, each class value instantiated.
const COMMAND: &str = "const mods: any = {\n\
  175: (e: any, t: any, i: any) => {\n\
    const n: any = i(1).Base;\n\
    const cfg: any = { flag: true };\n\
    class Command extends n {\n\
      cfg: any; x: any;\n\
      constructor(x: any) { super(); this.cfg = cfg; this.x = x; }\n\
      createCommand(x: any): any { return new Command(x); }\n\
      flag(): any { return cfg.flag; }\n\
    }\n\
    t.Command = Command;\n\
  },\n\
  1: (e: any, t: any, i: any) => { class Base {} t.Base = Base; },\n\
};\n\
function req(id: number): any { const m: any = { exports: {} }; mods[id](m, m.exports, req); return m.exports; }\n\
const A: any = req(175).Command;\n\
const B: any = req(175).Command;\n\
const p: any = new A(\"a\");\n\
console.log(p.createCommand(\"b\").flag(), new B(\"c\").flag(), p.cfg.flag);\n";

#[test]
fn clsanon1_instance_capture_refresh_no_top() {
    let b = stop_blocks(COMMAND);
    assert!(b.is_empty(), "STOP blocks:\n{}", b.join("\n"));
}

/// The captured literal stays the program's: the member's read of its field
/// is no ⊤ read.
#[test]
fn clsanon1_captured_literal_field_read_is_known() {
    let pf = facts(COMMAND);
    for s in pf.sites.iter().filter(|s| s.key == "flag") {
        assert!(!s.top, "{s:?}\n{}", pf.dump_text());
    }
}

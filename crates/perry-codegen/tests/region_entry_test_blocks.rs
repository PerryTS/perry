//! A body region's entry tests (`emit_number_entry_tests`) read loop-carried
//! locals, and a read of a possibly-String slot used to open `str_addref`
//! blocks. The entry branch was then written into the block saved before the
//! tests, leaving the last block without a terminator (invalid IR), and the
//! test's addref was never released. The test reads only the tag: it must
//! open no block and take no reference.
use perry_codegen::{compile_module, CompileOptions};
use perry_diagnostics::SourceCache;
use perry_hir::lower_module;
use perry_parser::parse_typescript_with_cache;

fn layouts() -> perry_codegen::ProgramLayouts {
    let mut l = perry_codegen::ProgramLayouts::default();
    for (i, k) in ["p", "name", "ex"].iter().enumerate() {
        l.colored.insert((*k).into(), (i as u32, i as u32));
    }
    l.mask_words = 1;
    l
}

fn ir_of(source: &str) -> String {
    let mut cache = SourceCache::new();
    let parsed = parse_typescript_with_cache(source, "entry_tests.ts", &mut cache).unwrap();
    let module = lower_module(&parsed.module, "entry_tests", "entry_tests.ts").unwrap();
    let options = CompileOptions {
        emit_ir_only: true,
        output_type: "executable".into(),
        target: Some("x86_64-unknown-linux-gnu".into()),
        program_layouts: std::sync::Arc::new(layouts()),
        ..Default::default()
    };
    String::from_utf8(compile_module(&module, options).unwrap()).unwrap()
}

/// Every basic block of every function ends in a terminator.
fn unterminated_blocks(ir: &str) -> Vec<String> {
    fn close(label: &str, last: &str, bad: &mut Vec<String>) {
        let stmt = last.split_once(" = ").map_or(last, |(_, r)| r);
        let op = stmt.split_whitespace().next().unwrap_or("");
        if !label.is_empty()
            && !last.is_empty()
            && !matches!(
                op,
                "br" | "ret" | "switch" | "unreachable" | "invoke" | "resume"
            )
        {
            bad.push(format!("{label}: ends with `{last}`"));
        }
    }
    let mut bad = Vec::new();
    let mut label = String::new();
    let mut last = String::new();
    let mut in_fn = false;
    for line in ir.lines() {
        if line.starts_with("define ") {
            in_fn = true;
            label = "entry".into();
            last.clear();
        } else if line == "}" {
            if in_fn {
                close(&label, &last, &mut bad);
            }
            in_fn = false;
            label.clear();
        } else if in_fn {
            if !line.starts_with(' ') && line.ends_with(':') {
                close(&label, &last, &mut bad);
                label = line.trim_end_matches(':').to_string();
                last.clear();
            } else if !line.trim().is_empty() && !line.trim().starts_with(';') {
                last = line.trim().to_string();
            }
        }
    }
    bad
}

const SRC: &str = r#"
function f(ps: any, n: any) {
  let s = "";
  const ns: any[] = [];
  for (const { p: pp, name } of ps) {
    s += pp;
    ns.push({ name, ex: n.ex });
  }
  return s + ns.length;
}
console.log(f([{ p: "a", name: "q" }], { ex: 1 }));
"#;

#[test]
fn entry_tests_of_a_string_local_leave_every_block_terminated() {
    let ir = ir_of(SRC);
    let bad = unterminated_blocks(&ir);
    assert!(bad.is_empty(), "unterminated blocks: {bad:?}");
}

#[test]
fn entry_tests_take_no_string_reference() {
    // The only string addref of the fixture is the read of `s` after the
    // loop; none belongs to a guard / entry-test block.
    let ir = ir_of(SRC);
    let mut prev = String::new();
    for l in ir.lines() {
        if !l.starts_with(' ') && l.ends_with(':') {
            assert!(
                !(l.starts_with("str_addref.call") && prev.starts_with("rloop.")),
                "entry test took a string reference: {prev} -> {l}"
            );
            prev = l.to_string();
        }
    }
}

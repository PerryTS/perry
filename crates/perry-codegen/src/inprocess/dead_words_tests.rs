//! `dead_words.cpp`: what a mark empties, and what it leaves alone.

use super::*;

/// `%source` lives across a call inside the loop and is dead behind it, `%kept`
/// lives across the mark. `MARK` stands for the mark.
const WALK: &str = r#"
declare void @step(i64, i64)
declare i64 @make()
declare void @later()
define i64 @walk(i64 %n) "frame-pointer"="non-leaf" {
entry:
  %source = call i64 @make()
  %kept = call i64 @make()
  br label %loop
loop:
  %i = phi i64 [ 0, %entry ], [ %next, %loop ]
  call void @step(i64 %source, i64 %i)
  %next = add i64 %i, 1
  %more = icmp ult i64 %next, %n
  br i1 %more, label %loop, label %exit
exit:
  MARK
  call void @later()
  ret i64 %kept
}
"#;

fn assembly(ir: &str, triple: &str, clobbers: &str) -> String {
    let mark = format!(
        "call void asm sideeffect \"${{:comment}} {}\", \"{clobbers}\"()",
        crate::stmt::walk_end::MARK
    );
    let context = Context::create();
    let module = parse_ir_text(&context, &ir.replace("MARK", &mark), "dead_words").unwrap();
    let asm = optimize_and_emit_module(&module, triple, &["-O1", "-S"].map(String::from), true)
        .map(single_piece)
        .unwrap();
    String::from_utf8(asm).unwrap()
}

/// The instructions between the mark and the call behind it.
fn behind_the_mark(asm: &str) -> Vec<String> {
    let (_, after) = asm.split_once(crate::stmt::walk_end::MARK).expect("a mark");
    after
        .lines()
        .skip(1)
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
        .take_while(|l| !l.contains("later"))
        .filter(|l| !l.is_empty() && !l.starts_with(['#', '/', ';', '.']))
        .collect()
}

/// The source, the counter and the bound are dead behind the loop: three
/// registers emptied. The value the function returns is not touched.
#[test]
fn a_mark_empties_the_dead_registers_of_the_walk() {
    for (triple, clobbers, zero) in [
        (
            "x86_64-unknown-linux-gnu",
            "~{dirflag},~{fpsr},~{flags}",
            "xorl",
        ),
        ("aarch64-unknown-linux-gnu", "~{cc}", "#0"),
    ] {
        let asm = assembly(WALK, triple, clobbers);
        let emptied = behind_the_mark(&asm);
        assert_eq!(emptied.len(), 3, "{triple}: {emptied:?}\n{asm}");
        assert!(emptied.iter().all(|l| l.contains(zero)), "{emptied:?}");
    }
}

/// More values than registers: the spill slots of the dead ones are emptied
/// as well, and none a later read needs.
#[test]
fn a_mark_empties_dead_spill_slots_only() {
    let names = 0..12;
    let made: String = names
        .clone()
        .map(|i| format!("  %s{i} = call i64 @make()\n"))
        .collect();
    let used: String = names
        .map(|i| format!("  call void @step(i64 %s{i}, i64 %i)\n"))
        .collect();
    let ir = WALK
        .replace("  br label %loop\n", &format!("{made}  br label %loop\n"))
        .replace("  %next =", &format!("{used}  %next ="));
    let asm = assembly(
        &ir,
        "x86_64-unknown-linux-gnu",
        "~{dirflag},~{fpsr},~{flags}",
    );
    // `movq %rax, -48(%rbp)` stores; `movq -48(%rbp), %rdi` reads.
    let slot = |l: &str| {
        l.strip_prefix("movq %")
            .and_then(|l| l.split_once(", "))
            .filter(|(_, to)| to.ends_with("(%rbp)"))
            .map(|(_, to)| to.to_string())
    };
    let emptied: std::collections::BTreeSet<_> = behind_the_mark(&asm)
        .iter()
        .filter_map(|l| slot(l))
        .collect();
    let (before, after) = asm.split_once(crate::stmt::walk_end::MARK).unwrap();
    let written: std::collections::BTreeSet<_> = before
        .lines()
        .filter_map(|l| slot(&l.split_whitespace().collect::<Vec<_>>().join(" ")))
        .collect();
    let read: std::collections::BTreeSet<_> = written
        .iter()
        .filter(|s| after.contains(&format!("movq\t{s}, %rax")))
        .cloned()
        .collect();
    assert!(emptied.len() >= 8, "{emptied:?}\n{asm}");
    assert_eq!(&written - &read, emptied, "{asm}");
}

//! `dead_words.cpp`: what a mark empties, and what it leaves alone.

use super::*;
use std::collections::BTreeSet;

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

/// The source, the counter and the bound are dead behind the loop, and so is
/// any copy of them. The register of the value the function returns stays.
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
        assert!(emptied.len() >= 3, "{triple}: {emptied:?}\n{asm}");
        assert!(emptied.iter().all(|l| l.contains(zero)), "{emptied:?}");
        // `movq %r15, %rax` or `mov x0, x21`: the register's number.
        let returned = asm
            .split_once("later")
            .unwrap()
            .1
            .lines()
            .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
            .find_map(|l| {
                l.strip_prefix("mov x0, x")
                    .or_else(|| l.strip_prefix("movq %r")?.strip_suffix(", %rax"))
                    .map(str::to_string)
            })
            .unwrap_or_else(|| panic!("{triple}: no returned value\n{asm}"));
        let name = |l: &str| {
            l.split([' ', ',', '%'])
                .filter_map(|word| word.strip_prefix(['x', 'r', 'e']))
                .any(|word| word.trim_end_matches('d') == returned)
        };
        assert!(!emptied.iter().any(|l| name(l)), "{triple}: {asm}");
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
    let emptied = stored(&behind_the_mark(&asm));
    let (before, after) = asm.split_once(crate::stmt::walk_end::MARK).unwrap();
    let written = stored(&instructions(before));
    // `movq -48(%rbp), %rax` behind the mark reads.
    let read: BTreeSet<_> = written
        .iter()
        .filter(|s| after.contains(&format!("movq\t{s}(%rbp), %rax")))
        .copied()
        .collect();
    assert!(emptied.len() >= 8, "{emptied:?}\n{asm}");
    assert!((&written - &read).is_subset(&emptied), "{asm}");
    assert!(emptied.is_disjoint(&read), "{asm}");
}

fn instructions(asm: &str) -> Vec<String> {
    asm.lines()
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect()
}

/// The displacements from `%rbp` the lines store a register to
/// (`movsd %xmm0, -48(%rbp)`).
fn stored(lines: &[String]) -> BTreeSet<i64> {
    lines
        .iter()
        .filter(|l| l.starts_with("mov"))
        .filter_map(|l| {
            l.split_once(" %")?
                .1
                .split_once(", ")?
                .1
                .strip_suffix("(%rbp)")
        })
        .map(|at| at.parse().unwrap())
        .collect()
}

/// A walk, then as many values as fill the frame. `BEFORE` stands in front of
/// the loop, `INSIDE` in it, `BEHIND` directly behind it.
fn late(before: &str, inside: &str, behind: &str) -> String {
    let made: String = (0..9)
        .map(|i| format!("  %v{i} = call i64 @make()\n"))
        .collect();
    let used: String = (0..9)
        .map(|i| format!("  call void @step(i64 %v{i}, i64 0)\n"))
        .collect();
    format!(
        r#"
declare void @step(i64, i64)
declare i64 @make()
declare i32 @count()
declare void @take(i32)
declare void @fill(ptr)
declare void @later()
define void @late(i64 %n) "frame-pointer"="non-leaf" {{
entry:
  %buffer = alloca [3 x i64], align 8
  {before}
  br label %loop
loop:
  %i = phi i64 [ 0, %entry ], [ %next, %loop ]
  %source = call i64 @make()
  call void @step(i64 %source, i64 %i)
  {inside}
  %next = add i64 %i, 1
  %more = icmp ult i64 %next, %n
  br i1 %more, label %loop, label %exit
exit:
  {behind}
{made}  %small = call i32 @count()
  call void @fill(ptr %buffer)
{used}  call void @take(i32 %small)
  ret void
}}
"#
    )
}

const LATE: &str = "MARK\n  call void @later()";

/// Every word between the saved registers and the stack pointer.
fn frame(asm: &str) -> BTreeSet<i64> {
    let lines = instructions(asm);
    let pushed = lines.iter().filter(|l| l.starts_with("pushq")).count() as i64;
    let size: i64 = lines
        .iter()
        .find_map(|l| l.strip_prefix("subq $")?.strip_suffix(", %rsp"))
        .expect("a frame")
        .parse()
        .unwrap();
    // `%rbp` itself is the first register pushed.
    (1..=size / 8).map(|at| -8 * (pushed - 1 + at)).collect()
}

fn linux(ir: &str) -> String {
    assembly(
        ir,
        "x86_64-unknown-linux-gnu",
        "~{dirflag},~{fpsr},~{flags}",
    )
}

/// Slots written only later, one of them four bytes wide, a buffer nothing has
/// named yet and the word that aligns the frame: all show what an older callee
/// left there, and all are emptied.
#[test]
fn a_mark_empties_the_words_the_activation_has_not_written() {
    let asm = linux(&late("", "", LATE));
    assert_eq!(stored(&behind_the_mark(&asm)), frame(&asm), "{asm}");
}

/// Behind the first use of a buffer its address may be known to anyone.
#[test]
fn a_mark_leaves_a_buffer_in_use_alone() {
    let asm = linux(&late("call void @fill(ptr %buffer)", "", LATE));
    let buffer: i64 = instructions(&asm)
        .iter()
        .find_map(|l| l.strip_prefix("leaq ")?.strip_suffix("(%rbp), %rdi"))
        .expect("the address of the buffer")
        .parse()
        .unwrap();
    let buffer: BTreeSet<i64> = (0..3).map(|word| buffer + 8 * word).collect();
    assert_eq!(
        stored(&behind_the_mark(&asm)),
        &frame(&asm) - &buffer,
        "{asm}"
    );
}

/// The words of a mark in a loop are emptied in front of the loop, not in
/// every step.
#[test]
fn a_mark_in_a_loop_empties_unwritten_words_in_front_of_it() {
    let asm = linux(&late("", LATE, ""));
    assert_eq!(stored(&behind_the_mark(&asm)), BTreeSet::new(), "{asm}");
    let front = asm.split_once("make").unwrap().0;
    assert_eq!(stored(&instructions(front)), frame(&asm), "{asm}");
}

/// A frame that only returns behind the walk takes its words along.
#[test]
fn a_mark_no_call_follows_is_no_work() {
    let asm = linux(&WALK.replace("  call void @later()\n", ""));
    let behind = behind_the_mark(&asm);
    assert!(behind.iter().any(|l| l.starts_with("ret")), "{asm}");
    assert!(!behind.iter().any(|l| l.contains("xor")), "{asm}");
}

/// The first object of the frame is out of a store's reach from the frame
/// pointer and, above a large one, from the stack pointer too; a gap above it
/// is in reach. It is emptied without a new register for the address: every
/// register is assigned by then, and one more crashed the compiler. The number
/// of values decides whether the saved registers leave a gap.
#[test]
fn a_gap_of_a_large_frame_needs_no_new_register() {
    let mut emptied = 0;
    for values in 0..12 {
        let kept: String = (0..values)
            .map(|i| format!("  %k{i} = call i64 @make()\n"))
            .collect();
        let used: String = (0..values)
            .map(|i| format!("  call void @step(i64 %k{i}, i64 1)\n"))
            .collect();
        let ir = late(
            &format!("call void @fill(ptr %buffer)\n  call void @fill(ptr %large)\n{kept}"),
            "",
            &format!("{LATE}\n{used}"),
        )
        .replace(
            "%buffer = alloca [3 x i64], align 8",
            "%buffer = alloca [64 x i64], align 16\n  %large = alloca [5000 x i64], align 16",
        );
        assert!(ir.contains("%large = alloca"));
        for triple in ["aarch64-unknown-linux-gnu", "arm64-apple-macosx11.0.0"] {
            let asm = assembly(&ir, triple, "~{cc}");
            emptied += behind_the_mark(&asm)
                .iter()
                .filter(|l| l.starts_with("st"))
                .count();
        }
    }
    assert!(emptied > 0);
}

/// In a large frame AArch64 reaches several objects through one register, and
/// the stores to them no longer name them. Each object holds a value across the
/// loop here, so none is emptied in front of it.
#[test]
fn objects_behind_a_shared_base_register_are_left_alone() {
    let objects = ["above", "record", "second", "third", "below"];
    let each = |line: &dyn Fn(&str) -> String| -> String { objects.map(line).concat() };
    let allocas = each(&|o| {
        let words = if ["above", "below"].contains(&o) {
            64
        } else {
            6
        };
        format!("  %{o} = alloca [{words} x i64], align 8\n")
    });
    // Sixteen bytes at an odd word: a store with a short reach.
    let stores = each(&|o| {
        format!(
            "  %{o}1 = getelementptr i64, ptr %{o}, i64 1\n  \
             store volatile <2 x i64> %pair, ptr %{o}1, align 8\n"
        )
    });
    let uses = each(&|o| format!("  call void @fill(ptr %{o})\n"));
    let ir = format!(
        r#"
declare void @later()
declare void @fill(ptr)
define void @walk(i64 %n, <2 x i64> %pair) "frame-pointer"="non-leaf" {{
entry:
{allocas}{stores}  br label %loop
loop:
  %i = phi i64 [ 0, %entry ], [ %next, %loop ]
  MARK
  call void @later()
{uses}  %next = add i64 %i, 1
  %more = icmp ult i64 %next, %n
  br i1 %more, label %loop, label %exit
exit:
  ret void
}}
"#
    );
    for triple in ["aarch64-unknown-linux-gnu", "arm64-apple-macosx11.0.0"] {
        let asm = assembly(&ir, triple, "~{cc}");
        let stored: Vec<_> = instructions(&asm)
            .into_iter()
            .filter(|l| l.starts_with("st") && (l.contains(" q") || l.contains(" d")))
            .collect();
        // The stores above, and at most one for the words that align the frame.
        assert!(
            stored.len() <= objects.len() + 1,
            "{triple}: {stored:?}\n{asm}"
        );
    }
}

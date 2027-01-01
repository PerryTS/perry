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

/// The frame words (from `sp`) the lines store an AArch64 vector register to:
/// `str d0, [sp, #8]`, `stp d0, d0, [x29, #-120]`.
fn stored_aarch64(lines: &[String], x29: i64) -> BTreeSet<i64> {
    let mut words = BTreeSet::new();
    for line in lines.iter().filter(|l| l.starts_with("st")) {
        let (what, place) = line.split_once(" [").expect("an address");
        let value = what.split_once(' ').unwrap().1;
        let bytes = match value.as_bytes()[0] {
            b'd' => 8,
            b'q' => 16,
            _ => continue,
        };
        let count = if what.starts_with("stp") { 2 } else { 1 };
        let (base, at) = place
            .trim_end_matches(']')
            .split_once(", #")
            .unwrap_or((place.trim_end_matches(']'), "0"));
        let base = match base {
            "sp" => 0,
            "x29" => x29,
            _ => panic!("another base register: {line}"),
        };
        let from = base + at.parse::<i64>().unwrap();
        words.extend((0..bytes * count / 8).map(|word| from + 8 * word));
    }
    words
}

/// A record written in front of the walk and read behind it, and `%other`
/// written only later, in a frame a short displacement does not span. LLVM's
/// slot allocation writes both through one register made from the address of
/// `%other`. The record is in use all the same, and the mark leaves it alone;
/// the two objects nothing has written yet are emptied.
#[test]
fn a_mark_leaves_an_object_written_through_another_address_alone() {
    let ir = WALK
        .replace(
            "entry:\n",
            "entry:
  %record = alloca [6 x i64], align 8
  %other = alloca [3 x i64], align 8
  %large = alloca [64 x i64], align 8
  %first = getelementptr i8, ptr %record, i64 8
  %second = getelementptr i8, ptr %record, i64 24
  %late = getelementptr i8, ptr %other, i64 8
  store volatile <2 x i64> <i64 1, i64 2>, ptr %first, align 8
  store volatile <2 x i64> <i64 1, i64 2>, ptr %second, align 8\n",
        )
        .replace(
            "declare void @later()",
            "declare void @later()\ndeclare void @fill(ptr)",
        )
        .replace(
            "  ret i64 %kept",
            "  store volatile <2 x i64> <i64 1, i64 2>, ptr %late, align 8
  call void @fill(ptr %record)
  call void @fill(ptr %other)
  call void @fill(ptr %large)
  ret i64 %kept",
        );
    for triple in ["aarch64-unknown-linux-gnu", "aarch64-apple-macosx14.0.0"] {
        leaves_the_record_alone(&assembly(&ir, triple, "~{cc}"));
    }
}

fn leaves_the_record_alone(asm: &str) {
    let lines = instructions(asm);
    let number = |l: &str| l.parse::<i64>().unwrap();
    // `x29` is set before the rest of the frame is taken off `sp`.
    let x29: i64 = ["add x29, sp, #", "sub sp, sp, #"]
        .iter()
        .filter_map(|what| lines.iter().find_map(|l| l.strip_prefix(what)))
        .map(number)
        .sum();
    // The arguments of the three calls, in order.
    let objects: Vec<i64> = lines
        .iter()
        .filter_map(|l| {
            if l == "mov x0, sp" {
                return Some(0);
            }
            l.strip_prefix("add x0, sp, #")
                .map(number)
                .or_else(|| Some(x29 - number(l.strip_prefix("sub x0, x29, #")?)))
        })
        .collect();
    let [record, other, large] = objects[..] else {
        panic!("{objects:?}\n{asm}");
    };
    let words = |from: i64, count: i64| (0..count).map(move |word| from + 8 * word);
    let emptied = stored_aarch64(&behind_the_mark(asm), x29);
    assert!(
        words(record, 6).all(|word| !emptied.contains(&word)),
        "{asm}"
    );
    assert!(
        words(other, 3)
            .chain(words(large, 64))
            .all(|word| emptied.contains(&word)),
        "{asm}"
    );
}

/// A call behind the mark may throw into a handler of the same function. What
/// only the handler reads, in a register or in a slot, is live at the mark; the
/// result of the loop's last step is not.
#[test]
fn a_mark_leaves_the_words_of_a_handler_alone() {
    let one = words_of_a_handler(1);
    assert!(one.iter().all(|word| word.starts_with('%')), "{one:?}");
    let many = words_of_a_handler(12);
    assert!(many.iter().any(|word| word.contains("(%rbp)")), "{many:?}");
}

/// The words a handler reads `values` values from, none of them emptied at a
/// mark in front of the call that throws.
fn words_of_a_handler(values: usize) -> BTreeSet<String> {
    let each = |line: &dyn Fn(usize) -> String| (0..values).map(line).collect::<String>();
    let made = each(&|i| format!("  %h{i} = call i64 @make()\n"));
    let read = each(&|i| format!("  call void @handled(i64 %h{i})\n"));
    let ir = format!(
        r#"
declare i64 @make()
declare i64 @parse(i64)
declare void @step(i64)
declare void @handled(i64)
declare i32 @perry_eh_personality(...)
define i64 @walk() "frame-pointer"="non-leaf" personality ptr @perry_eh_personality {{
entry:
{made}  br label %loop
loop:
  %i = phi i64 [ 0, %entry ], [ %next, %parsed ]
  MARK
  %tree = invoke i64 @parse(i64 %i) to label %parsed unwind label %pad
parsed:
  call void @step(i64 %tree)
  call void @step(i64 %tree)
  %next = add i64 %i, 1
  %more = icmp ult i64 %next, 1000
  br i1 %more, label %loop, label %exit
exit:
  ret i64 0
pad:
  %caught = landingpad {{ ptr, i32 }} catch ptr null
{read}  ret i64 1
}}
"#
    );
    let asm = linux(&ir);
    let lines = instructions(&asm);
    let behind = until(&asm, "parse");
    // `xorl %ebx, %ebx` and `movsd %xmm0, -48(%rbp)`, as the operand a read names.
    let mut emptied: BTreeSet<String> = stored(&behind)
        .iter()
        .map(|at| format!("{at}(%rbp)"))
        .collect();
    emptied.extend(behind.iter().filter_map(|l| {
        let reg = l.strip_prefix("xorl %")?.split_once(", ")?.0;
        Some(match reg.strip_suffix('d') {
            Some(numbered) => format!("%{numbered}"),
            None => format!("%r{}", reg.strip_prefix('e')?),
        })
    }));
    // `movq %rbx, %rdi` or `movq -48(%rbp), %rdi` in front of `callq handled`.
    let handler: BTreeSet<String> = lines
        .windows(2)
        .filter(|l| l[1].starts_with("callq handled"))
        .map(|l| {
            l[0].strip_prefix("movq ")
                .and_then(|l| l.strip_suffix(", %rdi"))
                .unwrap_or_else(|| panic!("{}\n{asm}", l[0]))
                .to_string()
        })
        .collect();
    assert_eq!(handler.len(), values, "{asm}");
    assert!(!emptied.is_empty(), "the last result is emptied\n{asm}");
    assert!(
        emptied.is_disjoint(&handler),
        "{emptied:?} {handler:?}\n{asm}"
    );
    handler
}

/// The lines between the mark and the call of `name` behind it.
fn until(asm: &str, name: &str) -> Vec<String> {
    let lines = instructions(asm);
    let mark = lines
        .iter()
        .position(|l| l.contains(crate::stmt::walk_end::MARK))
        .expect("a mark");
    let behind = &lines[mark + 1..];
    let call = behind
        .iter()
        .position(|l| l.starts_with("callq") && l.contains(name))
        .expect("the call");
    behind[..call].to_vec()
}

/// Two values that do not live together may share a spill slot, and the wider
/// one sizes it. A store of the narrow one is no read of the slot: the result
/// of the last step is emptied there.
#[test]
fn a_mark_empties_a_narrow_word_in_a_wide_slot() {
    let asm = linux(SHARED);
    let lines = instructions(&asm);
    let spilled = |from: &str| -> BTreeSet<String> {
        lines
            .iter()
            .filter_map(|l| l.strip_prefix(from)?.split_once("(%rbp)"))
            .map(|(at, _)| at.to_string())
            .collect()
    };
    let shared: BTreeSet<i64> = spilled("movq %rax, ")
        .intersection(&spilled("movaps %xmm0, "))
        .map(|at| at.parse().unwrap())
        .collect();
    assert!(!shared.is_empty(), "the values share a slot\n{asm}");
    let emptied = stored(&until(&asm, "parse"));
    assert!(
        emptied.is_superset(&shared),
        "{emptied:?} {shared:?}\n{asm}"
    );
}

/// The registers are taken, so both values are spilled.
const SHARED: &str = r#"
declare i64 @parse()
declare void @step(i64)
declare <2 x double> @wide()
declare void @show(<2 x double>)
define void @walk() "frame-pointer"="non-leaf" {
entry:
  br label %loop
loop:
  MARK
  %tree = call i64 @parse()
  call void @step(i64 %tree)
  call void asm sideeffect "", "~{rbx},~{r12},~{r13},~{r14},~{r15},~{dirflag},~{fpsr},~{flags}"()
  call void @step(i64 %tree)
  %again = load volatile i1, ptr @flag
  br i1 %again, label %loop, label %behind
behind:
  %pair = call <2 x double> @wide()
  call void @step(i64 0)
  call void @show(<2 x double> %pair)
  call void @show(<2 x double> %pair)
  ret void
}
@flag = external global i1
"#;

/// A reload folded into its user may read from the middle of the slot, and its
/// memory operand still names the start. The word it reads stays.
#[test]
fn a_mark_leaves_the_word_of_a_displaced_reload_alone() {
    let asm = linux(DISPLACED);
    let lines = instructions(&asm);
    let slot: i64 = lines
        .iter()
        .find_map(|l| l.strip_prefix("movaps %xmm0, ")?.split_once("(%rbp)"))
        .unwrap_or_else(|| panic!("a spill\n{asm}"))
        .0
        .parse()
        .unwrap();
    let read = format!("movlps {}(%rbp), ", slot + 8);
    assert!(lines.iter().any(|l| l.starts_with(&read)), "{read}\n{asm}");
    let emptied = stored(&until(&asm, "other"));
    assert!(!emptied.contains(&(slot + 8)), "{emptied:?}\n{asm}");
}

const DISPLACED: &str = r#"
declare <4 x float> @wide()
declare <4 x float> @other()
declare void @show(<4 x float>)
define void @walk() "frame-pointer"="non-leaf" {
  %kept = call <4 x float> @wide()
  MARK
  %low = call <4 x float> @other()
  %both = shufflevector <4 x float> %low, <4 x float> %kept, <4 x i32> <i32 6, i32 7, i32 2, i32 3>
  call void @show(<4 x float> %both)
  ret void
}
"#;

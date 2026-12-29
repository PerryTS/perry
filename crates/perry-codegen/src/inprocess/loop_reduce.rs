//! Loop strength reduction for the loops that hold no address.
//!
//! LLVM's own `loop-reduce` is off for a scan target
//! (`linker::base_rewrite_off_options`): it may leave a value outside an object
//! as the only word that leads to it. It is also the one pass that folds the
//! recurrence of an unrolled integer loop. This runs the same pass on exactly
//! the loops in which no expression contains an address; the rule and why it
//! is enough are in `loop_reduce.cpp`.

use inkwell::module::Module;
use inkwell::targets::TargetMachine;

/// Runs the pass on `module`; returns on how many loops.
#[cfg(not(windows))]
pub(super) fn apply(module: &Module<'_>, machine: &TargetMachine) -> u32 {
    unsafe extern "C" {
        fn perry_llvm_reduce_address_free_loops(
            machine: *mut core::ffi::c_void,
            module: llvm_sys::prelude::LLVMModuleRef,
        ) -> u32;
    }
    unsafe {
        perry_llvm_reduce_address_free_loops(machine.as_mut_ptr().cast(), module.as_mut_ptr())
    }
}

/// A Windows host links LLVM-C.dll, which has no way to run a loop pass on
/// one loop: every loop stays as it is there.
#[cfg(windows)]
pub(super) fn apply(_module: &Module<'_>, _machine: &TargetMachine) -> u32 {
    0
}

#[cfg(all(test, not(windows)))]
mod tests {
    use super::*;
    use crate::inprocess::{global_init, optimize_and_emit_module, parse_ir_text, single_piece};
    use inkwell::OptimizationLevel;
    use inkwell::context::Context;
    use inkwell::targets::{CodeModel, RelocMode, Target, TargetTriple};

    /// `for (j = 0; j < 100000; j++) h = (h * 31 + j) | 0`
    const HASH: &str = r#"
define i32 @hash(i32 %seed) optsize {
entry:
  br label %loop
loop:
  %h = phi i32 [ %seed, %entry ], [ %sum, %loop ]
  %j = phi i32 [ 0, %entry ], [ %next, %loop ]
  %step = mul i32 %h, 31
  %sum = add i32 %step, %j
  %next = add nuw nsw i32 %j, 1
  %done = icmp eq i32 %next, 100000
  br i1 %done, label %exit, label %loop
exit:
  ret i32 %sum
}
"#;
    /// 31^16 modulo 2^32: the sixteen unrolled steps in one.
    const FOLDED: &str = "1353309697";
    const CHILD: &str = "PERRY_LOOP_REDUCE_CHILD";
    const NAME: &str = "inprocess::loop_reduce::tests::an_unrolled_integer_recurrence_is_folded";

    /// Through the whole pipeline with the option a scan target sets. In a
    /// child process: the options of LLVM are the process's, set once.
    #[test]
    fn an_unrolled_integer_recurrence_is_folded() {
        if std::env::var_os(CHILD).is_some() {
            let context = Context::create();
            let module = parse_ir_text(&context, HASH, "loop_reduce").unwrap();
            let args =
                ["-Os", "-S", "-march=x86-64-v3", "-mllvm", "-disable-lsr"].map(String::from);
            let asm = optimize_and_emit_module(&module, "x86_64-unknown-linux-gnu", &args, true)
                .map(single_piece)
                .unwrap();
            println!("{}", String::from_utf8(asm).unwrap());
            return;
        }
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", NAME, "--nocapture", "--test-threads=1"])
            .env(CHILD, "1")
            .output()
            .unwrap();
        let asm = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success() && asm.contains("hash:"), "{asm}");
        assert!(asm.contains(FOLDED), "sixteen steps are left:\n{asm}");
    }

    /// The module before and after the pass alone, and the number of loops.
    fn reduce(ir: &str) -> (String, String, u32) {
        global_init(&[]);
        let context = Context::create();
        let module = parse_ir_text(&context, ir, "loop_reduce").unwrap();
        let triple = TargetTriple::create("x86_64-unknown-linux-gnu");
        let machine = Target::from_triple(&triple)
            .unwrap()
            .create_target_machine(
                &triple,
                "x86-64-v3",
                "",
                OptimizationLevel::Aggressive,
                RelocMode::PIC,
                CodeModel::Default,
            )
            .unwrap();
        module.set_triple(&triple);
        module.set_data_layout(&machine.get_target_data().get_data_layout());
        let before = module.print_to_string().to_string();
        let loops = apply(&module, &machine);
        module.verify().unwrap();
        (before, module.print_to_string().to_string(), loops)
    }

    /// One counted loop with `body` in it and `after` behind it; `%p` is an
    /// address, `%derived` one inside the same object, `%box` a boxed one,
    /// `%n` a number.
    fn counted(body: &str, after: &str) -> String {
        format!(
            "@flag = external global i32\n\
             define i64 @f(ptr %p, i64 %box, i32 %n, double %d) {{\n\
             entry:\n  %whole = fptosi double %d to i64\n\
             \x20 %derived = getelementptr i8, ptr %p, i64 16\n  br label %loop\n\
             loop:\n  %i = phi i64 [ 3, %entry ], [ %next, %loop ]\n\
             \x20 %acc = phi i64 [ 0, %entry ], [ %sum, %loop ]\n{body}\
             \x20 %next = add nuw nsw i64 %i, 1\n\
             \x20 %done = icmp eq i64 %next, 1000\n\
             \x20 br i1 %done, label %exit, label %loop\n\
             exit:\n{after}  ret i64 %sum\n}}\n"
        )
    }

    /// The rule both ways: an address in any expression of the loop, in any
    /// of the forms the compiler emits, keeps the pass away from it.
    #[test]
    fn a_loop_with_an_address_is_not_touched() {
        for (what, body) in [
            (
                "an element behind the base",
                "  %k = sub i64 %i, 3\n  %e = getelementptr i64, ptr %p, i64 %k\n  \
                 %v = load i64, ptr %e\n  %sum = add i64 0, 0\n",
            ),
            (
                "a boxed base",
                "  %a = and i64 %box, 281474976710655\n  %o = shl i64 %i, 3\n  \
                 %s = add i64 %a, %o\n  %e = inttoptr i64 %s to ptr\n  \
                 store i32 0, ptr %e\n  %sum = add i64 0, 0\n",
            ),
            (
                "a base that is live as a derived pointer alone",
                "  %k = sub i64 %i, 3\n  %e = getelementptr i64, ptr %derived, i64 %k\n  \
                 %v = load i64, ptr %e\n  %sum = add i64 0, 0\n",
            ),
            (
                "a box carried as a double",
                "  %b = bitcast double %d to i64\n  %o = shl i64 %i, 3\n  \
                 %sum = add i64 %b, %o\n",
            ),
            (
                "an address as a plain integer",
                "  %o = shl i64 %i, 3\n  %sum = add i64 %box, %o\n",
            ),
            (
                "a word read from memory",
                "  %w = load i64, ptr @flag\n  %sum = add i64 %w, %i\n",
            ),
        ] {
            let (before, after, loops) = reduce(&counted(body, ""));
            assert_eq!(loops, 0, "{what}:\n{after}");
            assert_eq!(before, after, "{what}");
        }
        for (what, body) in [
            (
                "a narrow number, widened",
                "  %w = sext i32 %n to i64\n  %o = mul i64 %i, 5\n  %sum = add i64 %w, %o\n",
            ),
            (
                "a converted number",
                "  %o = mul i64 %i, 5\n  %sum = add i64 %whole, %o\n",
            ),
            (
                "the interrupt poll's read of a global",
                "  %armed = load volatile i32, ptr @flag\n  %w = sext i32 %armed to i64\n  \
                 %sum = add i64 %w, %i\n",
            ),
        ] {
            let ir = counted(body, "").replace("%acc = phi i64 [ 0, %entry ], [ %sum, %loop ]", "");
            let (_, after, loops) = reduce(&ir);
            assert_eq!(loops, 1, "{what}:\n{after}");
        }
    }

    /// An address computed from the counter behind the loop is an expression
    /// of the loop's recurrence too. It must not enter the loop.
    #[test]
    fn an_address_behind_the_loop_stays_there() {
        let ir = counted(
            "  %o = mul i64 %i, 5\n  %sum = add i64 %o, 1\n",
            "  %back = sub i64 %i, 3\n  %e = getelementptr i64, ptr %p, i64 %back\n  \
             store i64 0, ptr %e\n",
        )
        .replace("%acc = phi i64 [ 0, %entry ], [ %sum, %loop ]", "");
        let (_, after, loops) = reduce(&ir);
        assert_eq!(loops, 1, "{after}");
        // Exactly the counter is in the loop, and nothing new before it.
        let block = |label: &str| -> Vec<String> {
            let body = after.split(&format!("\n{label}:")).nth(1).unwrap();
            body.lines()
                .skip(1)
                .take_while(|line| !line.is_empty())
                .map(|line| line.trim().to_string())
                .collect()
        };
        assert_eq!(
            block("loop"),
            [
                "%lsr.iv = phi i64 [ %lsr.iv.next, %loop ], [ 2, %entry ]",
                "%lsr.iv.next = add nuw nsw i64 %lsr.iv, 1",
                "%done = icmp eq i64 %lsr.iv.next, 999",
                "br i1 %done, label %exit, label %loop",
            ],
            "{after}"
        );
        assert_eq!(
            block("entry"),
            [
                "%whole = fptosi double %d to i64",
                "%derived = getelementptr i8, ptr %p, i64 16",
                "br label %loop",
            ],
            "{after}"
        );
    }
}

//! Minimal entries. Only a proved program can produce their output table, and
//! neither consumer of it allocates or calls the managed runtime: `output.c`
//! for a native executable, the loop in [`WASI_START`] for a wasm module.
use std::fmt::Write;

use super::analysis::ProvenProgram;

fn constants(program: &ProvenProgram) -> String {
    let mut ir = String::from("; Perry proven constant-string program: no managed runtime\n");
    for (index, output) in program.outputs().iter().enumerate() {
        let bytes: String = output.bytes.iter().map(|b| format!("\\{b:02X}")).collect();
        writeln!(ir, "@perry_tiny_text_{index} = private unnamed_addr constant [{} x i8] c\"{bytes}\", align 1", output.bytes.len()).unwrap();
    }
    ir
}

/// Each record starts with the `iovec` `fd_write` takes, which the loop
/// advances past a partial write. As in the runtime's console, an interrupted
/// write is retried and any other error drops the rest of that line only.
#[cfg(feature = "target-wasi")]
const WASI_START: &str = r#"@perry_tiny_written = internal global i32 0
declare i32 @fd_write(i32, ptr, i32, ptr) #0
attributes #0 = { "wasm-import-module"="wasi_snapshot_preview1" "wasm-import-name"="fd_write" }
define void @_start() {
entry:
  br label %write
write:
  %record = phi ptr [ @perry_tiny_outputs, %entry ], [ %record, %failed ], [ %record, %advance ], [ %next, %done ]
  %fd_field = getelementptr inbounds %perry.tiny.output, ptr %record, i32 0, i32 2
  %fd = load i32, ptr %fd_field
  %errno = call i32 @fd_write(i32 %fd, ptr %record, i32 1, ptr @perry_tiny_written)
  %ok = icmp eq i32 %errno, 0
  br i1 %ok, label %wrote, label %failed
failed:
  %interrupted = icmp eq i32 %errno, 27
  br i1 %interrupted, label %write, label %done
wrote:
  %count = load i32, ptr @perry_tiny_written
  %length_field = getelementptr inbounds %perry.tiny.output, ptr %record, i32 0, i32 1
  %length = load i32, ptr %length_field
  %rest = sub i32 %length, %count
  %stuck = icmp eq i32 %count, 0
  %whole = icmp eq i32 %rest, 0
  %finished = or i1 %stuck, %whole
  br i1 %finished, label %done, label %advance
advance:
  %bytes = load ptr, ptr %record
  %tail = getelementptr inbounds i8, ptr %bytes, i32 %count
  store ptr %tail, ptr %record
  store i32 %rest, ptr %length_field
  br label %write
done:
  %next = getelementptr inbounds %perry.tiny.output, ptr %record, i32 1
  %last = icmp eq ptr %next, $END
  br i1 %last, label %exit, label %write
exit:
  ret void
}
"#;

/// A WASI preview 1 command that imports `fd_write` and nothing else.
#[cfg(feature = "target-wasi")]
pub(super) fn wasi_ir(program: &ProvenProgram) -> String {
    let mut ir = constants(program);
    let count = program.outputs().len();
    if count == 0 {
        ir.push_str("define void @_start() {\n  ret void\n}\n");
        return ir;
    }
    ir.push_str("%perry.tiny.output = type { ptr, i32, i32 }\n");
    let records: Vec<_> = program
        .outputs()
        .iter()
        .enumerate()
        .map(|(index, output)| {
            format!(
                "  %perry.tiny.output {{ ptr @perry_tiny_text_{index}, i32 {}, i32 {} }}",
                output.bytes.len(),
                output.fd
            )
        })
        .collect();
    writeln!(
        ir,
        "@perry_tiny_outputs = internal global [{count} x %perry.tiny.output] [\n{}\n]",
        records.join(",\n")
    )
    .unwrap();
    let end =
        format!("getelementptr ([{count} x %perry.tiny.output], ptr @perry_tiny_outputs, i32 1)");
    ir.push_str(&WASI_START.replace("$END", &end));
    ir
}

pub(super) fn llvm_ir(program: &ProvenProgram) -> String {
    let mut ir = constants(program);
    if !program.outputs().is_empty() {
        ir.push_str("%perry.tiny.output = type { i32, ptr, i64 }\n");
        writeln!(
            ir,
            "@perry_tiny_outputs = private constant [{} x %perry.tiny.output] [",
            program.outputs().len()
        )
        .unwrap();
        for (index, output) in program.outputs().iter().enumerate() {
            let separator = if index + 1 == program.outputs().len() {
                ""
            } else {
                ","
            };
            writeln!(ir, "  %perry.tiny.output {{ i32 {}, ptr @perry_tiny_text_{index}, i64 {} }}{separator}", output.fd, output.bytes.len()).unwrap();
        }
        ir.push_str("]\ndeclare void @perry_tiny_run_output(ptr, i64)\n");
    }
    ir.push_str("define i32 @main(i32 %argc, ptr %argv) {\nentry:\n");
    if !program.outputs().is_empty() {
        writeln!(
            ir,
            "  call void @perry_tiny_run_output(ptr @perry_tiny_outputs, i64 {})",
            program.outputs().len()
        )
        .unwrap();
    }
    ir.push_str("  ret i32 0\n}\n");
    ir
}

#[cfg(test)]
mod tests {
    use super::super::analysis::analyze;
    use super::*;

    #[test]
    fn empty_entry_has_no_external_dependencies() {
        let ir = llvm_ir(&analyze("", "app.ts").unwrap());
        assert!(!ir.contains("declare "));
        assert!(!ir.contains("call "));
        assert!(ir.contains("ret i32 0"));
    }

    #[test]
    #[cfg(feature = "target-wasi")]
    fn a_wasm_module_depends_on_fd_write_alone_and_an_empty_one_on_nothing() {
        let ir = wasi_ir(&analyze("console.log('a'); console.error('bc');", "app.ts").unwrap());
        assert_eq!(ir.matches("declare ").count(), 1);
        assert!(ir.contains("declare i32 @fd_write("));
        assert!(ir.contains("{ ptr @perry_tiny_text_0, i32 2, i32 1 }"));
        assert!(ir.contains("{ ptr @perry_tiny_text_1, i32 3, i32 2 }"));
        let empty = wasi_ir(&analyze("", "app.ts").unwrap());
        assert!(!empty.contains("declare ") && empty.contains("@_start"));
    }

    #[test]
    fn output_has_only_the_audited_native_helper_dependency() {
        let ir = llvm_ir(&analyze("console.log('a\\0%'); console.error('b');", "app.ts").unwrap());
        let declarations: Vec<_> = ir
            .lines()
            .filter(|line| line.starts_with("declare "))
            .collect();
        assert_eq!(
            declarations,
            ["declare void @perry_tiny_run_output(ptr, i64)"]
        );
        assert!(ir.contains(r#"c"\61\00\25\0A""#));
        for excluded in [
            "@js_",
            "@perry_gc",
            "mimalloc",
            "@malloc",
            "@calloc",
            "promise",
            "shadow",
            "statepoint",
        ] {
            assert!(!ir.contains(excluded), "unexpected dependency {excluded}");
        }
    }
}

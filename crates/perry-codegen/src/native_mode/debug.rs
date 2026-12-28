//! Debug builds of native files (`--native-debug`): their memory, which knows
//! what was made and freed where, and what they say.

use super::{Emitter, Scalar};
use perry_hir::native_mode::ir::{Callee, Problem, Report};
use std::fmt::Write;

const MEMORY: &str = include_str!("debug.ll");

/// The texts `MEMORY` names; `%s` and the like as in C.
const TEXTS: [(&str, &str); 18] = [
    ("says_at", "    at %s\n"),
    ("says_made", "    allocated at %s\n"),
    ("says_freed_at", "    freed at %s\n"),
    ("says_started", "    started at %s\n"),
    ("says_joined_at", "    joined at %s\n"),
    ("says_join_null", "Error: `null` is joined as a thread\n"),
    ("says_joined", "Error: this thread is joined twice\n"),
    (
        "says_no_thread",
        "Error: only what `thread` returned can be joined\n",
    ),
    ("says_null", "Error: `null` is used as an object\n"),
    (
        "says_freed",
        "Error: this memory is used after it was freed\n",
    ),
    (
        "says_outside",
        "Error: this is outside of the memory that was allocated\n",
    ),
    ("says_twice", "Error: this memory is freed twice\n"),
    (
        "says_inside",
        "Error: only what `new`, `alloc` or `arena` returned can be freed\n",
    ),
    (
        "says_arena",
        "Error: this memory belongs to an arena, which frees all of it\n",
    ),
    ("says_full", "Error: there is no memory left\n"),
    ("says_zero", "Error: a bigint is divided by zero\n"),
    (
        "says_index",
        "Error: index %.17g is outside of an array with length %.17g\n",
    ),
    ("says_fits", "Error: %.17g does not fit `%s`\n"),
];

/// Bytes, how many times and where.
const LEAK: &str = "Leak: %llu bytes were never freed (allocations: %llu)\n    allocated at %s\n";

/// How many threads and where.
const THREADS: &str =
    "Leak: threads were started and never joined (threads: %llu)\n    started at %s\n";

fn text(out: &mut String, name: &str, text: &str) {
    let mut bytes = String::new();
    for byte in text.bytes() {
        match byte {
            b' '..=b'~' if byte != b'"' && byte != b'\\' => bytes.push(byte as char),
            _ => drop(write!(bytes, "\\{byte:02X}")),
        }
    }
    let _ = writeln!(
        out,
        "@perry.{name} = private unnamed_addr constant [{} x i8] c\"{bytes}\\00\"",
        text.len() + 1
    );
}

/// The memory of a debug build and the names of its sites.
pub(super) fn emit(sites: &[String], out: &mut String) {
    for (name, words) in TEXTS {
        text(out, name, words);
    }
    text(out, "says_leak", LEAK);
    text(out, "says_threads", THREADS);
    for (index, name) in type_names().iter().enumerate() {
        text(out, &format!("type_{index}"), name);
    }
    text(out, "site_0", "");
    let mut names = "ptr @perry.site_0".to_string();
    for (index, site) in sites.iter().enumerate() {
        text(out, &format!("site_{}", index + 1), site);
        let _ = write!(names, ", ptr @perry.site_{}", index + 1);
    }
    let count = sites.len() + 1;
    let _ = writeln!(
        out,
        "@perry.sites = internal constant [{count} x ptr] [{names}]"
    );
    let _ = writeln!(out, "@perry.site_count = internal constant i32 {count}");
    out.push_str(MEMORY);
}

const TYPES: [Scalar; 10] = [
    Scalar::U8,
    Scalar::U16,
    Scalar::U32,
    Scalar::U64,
    Scalar::I8,
    Scalar::I16,
    Scalar::I32,
    Scalar::I64,
    Scalar::F32,
    Scalar::F64,
];

fn type_names() -> [&'static str; 10] {
    [
        "u8", "u16", "u32", "u64", "i8", "i16", "i32", "i64", "f32", "f64",
    ]
}

/// The function that stands for one of the release build.
pub(super) fn function(callee: Callee) -> Option<&'static str> {
    Some(match callee {
        Callee::Allocate | Callee::AllocateZeros => "call noalias ptr @perry.debug_allocate",
        Callee::NewArena => "call ptr @perry.debug_arena",
        Callee::ArenaAllocate => "call ptr @perry.debug_arena_allocate",
        Callee::CheckMemory => "call ptr @perry.debug_check",
        Callee::Free | Callee::FreeArena => "call void @perry.debug_free",
        Callee::Function(_)
        | Callee::External(_)
        | Callee::Move
        | Callee::Crc32c
        | Callee::StartThread(_)
        | Callee::JoinThread => return None,
    })
}

impl Emitter<'_> {
    /// Says what is wrong and ends the program.
    pub(super) fn stop(&mut self, report: &Report) {
        let site = report.site;
        let line = match &report.problem {
            Problem::Index(index, length) => {
                let (index, length) = (self.value(index), self.value(length));
                format!(
                    "call void @perry.stop_for_index(double {index}, double {length}, i32 {site})"
                )
            }
            Problem::Fits(value, ty) => {
                let value = self.value(value);
                let name = TYPES.iter().position(|other| other == ty);
                let name = name.expect("a number type");
                format!(
                    "call void @perry.stop_for_value(double {value}, ptr @perry.type_{name}, i32 {site})"
                )
            }
            Problem::DivisionByZero => {
                format!("call void @perry.stop_for(ptr @perry.says_zero, i32 {site}, i32 0, i32 0)")
            }
        };
        self.line(&line);
    }
}

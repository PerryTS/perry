//! The functions of C that native files declare: their declarations, and a
//! call as C makes it.

use super::{argument_type, result_type, ty, Convention, Emitter, DECLARATIONS};
use perry_hir::native_mode::ir::{External, Machine, NativeModule, Scalar, Value};
use std::collections::BTreeSet;
use std::fmt::Write;

/// The functions of the C library that take more arguments than their
/// declaration in C names, with the number it names. A call passes the others
/// as C passes arguments nobody declared, which on some systems is another way
/// than for the same value as a declared argument.
const VARIADIC: [(&str, usize); 19] = [
    ("open", 2),
    ("openat", 3),
    ("fcntl", 2),
    ("ioctl", 2),
    ("printf", 1),
    ("fprintf", 2),
    ("dprintf", 2),
    ("sprintf", 2),
    ("snprintf", 3),
    ("scanf", 1),
    ("sscanf", 2),
    ("fscanf", 2),
    ("syscall", 1),
    ("prctl", 1),
    ("mremap", 4),
    ("sem_open", 2),
    ("mq_open", 2),
    ("execl", 2),
    ("execlp", 2),
];

/// How many of the arguments of a C function are declared ones.
fn declared_arguments(function: &External) -> usize {
    let variadic = VARIADIC.iter().find(|(name, _)| *name == function.name);
    let count = function.params.len();
    variadic.map_or(count, |(_, declared)| count.min(*declared))
}

/// The type of an argument of a C function. An array is the address of its
/// first element. After the declared arguments C widens a small integer to
/// `int` and a `float` to `double`.
fn c_argument_type(scalar: Scalar, convention: Convention, is_declared: bool) -> String {
    match scalar.machine() {
        Machine::Array => "ptr".to_string(),
        _ if is_declared => argument_type(scalar, convention),
        Machine::I1 | Machine::I8 | Machine::I16 => "i32".to_string(),
        Machine::F32 => "double".to_string(),
        machine => ty(machine).to_string(),
    }
}

/// The types a C function is called with, the same in every call and in its
/// declaration.
fn c_function_type(function: &External, convention: Convention) -> String {
    let declared = declared_arguments(function);
    let mut types: Vec<String> = function.params[..declared]
        .iter()
        .map(|param| c_argument_type(*param, convention, true))
        .collect();
    if VARIADIC.iter().any(|(name, _)| *name == function.name) {
        types.push("...".to_string());
    }
    types.join(", ")
}

/// A name as LLVM reads it.
fn global_name(name: &str) -> String {
    let is_plain = name
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'$' | b'.'));
    match is_plain && !name.starts_with(|first: char| first.is_ascii_digit()) {
        true => format!("@{name}"),
        false => format!("@\"{name}\""),
    }
}

/// Declares each C function the files name once, unless the IR already has
/// the name: then a call says the types itself. Nothing is promised about
/// such a function, so LLVM assumes that it reads and writes all memory it
/// can reach.
pub(super) fn declare(module: &NativeModule, convention: Convention, out: &mut String) {
    let mut declared = BTreeSet::new();
    for function in &module.externals {
        let name = global_name(&function.name);
        let is_known = |text: &str| {
            let lines = text
                .lines()
                .filter(|line| line.starts_with("declare ") || line.starts_with("define "));
            lines
                .into_iter()
                .any(|line| line.contains(&format!(" {name}(")))
        };
        if !declared.insert(&function.name) || is_known(DECLARATIONS) || is_known(out) {
            continue;
        }
        let _ = writeln!(
            out,
            "declare {} {name}({}) #1",
            result_type(function.result, convention),
            c_function_type(function, convention)
        );
    }
}

/// The type of an argument of a C function before C widens it.
fn ty_of_c(scalar: Scalar) -> &'static str {
    match scalar.machine() {
        Machine::Array => "ptr",
        machine => ty(machine),
    }
}

impl Emitter<'_> {
    /// One call of the symbol, as C calls it.
    pub(super) fn call_external(&mut self, index: u32, args: &[Value]) -> String {
        let function = &self.module.externals[index as usize];
        let convention = self.c_convention;
        let declared = declared_arguments(function);
        let mut texts = Vec::new();
        for (at, (arg, param)) in args.iter().zip(&function.params).enumerate() {
            let text = self.value(arg);
            let is_declared = at < declared;
            let ty = c_argument_type(*param, convention, is_declared);
            let from = ty_of_c(*param);
            let text = match (is_declared, from) {
                (false, "i1" | "i8" | "i16") => {
                    let widen = if param.is_signed() { "sext" } else { "zext" };
                    self.set(&format!("{widen} {from} {text} to i32"))
                }
                (false, "float") => self.set(&format!("fpext float {text} to double")),
                _ => text,
            };
            texts.push(format!("{ty} {text}"));
        }
        let types = match VARIADIC.iter().any(|(name, _)| *name == function.name) {
            true => format!("({}) ", c_function_type(function, convention)),
            false => String::new(),
        };
        let call = format!(
            "call {} {types}{}({})",
            result_type(function.result, convention),
            global_name(&function.name),
            texts.join(", ")
        );
        match function.result {
            None => {
                self.line(&call);
                String::new()
            }
            Some(_) => self.set(&call),
        }
    }
}

#[cfg(test)]
#[path = "external_tests.rs"]
mod tests;

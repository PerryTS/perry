//! LLVM IR for native files: machine types only, and no call of the runtime.

use perry_hir::native_mode::ir::{
    Access, Atomic, BinaryOp, Callee, Cast, Compare, FieldId, Function, Global, Intrinsic, JumpId,
    Machine, NativeModule, Scalar, Stmt, Value,
};
use std::collections::BTreeSet;
use std::fmt::Write;

#[path = "native_mode/checksum.rs"]
mod checksum;
#[path = "native_mode/debug.rs"]
mod debug;
#[path = "native_mode/external.rs"]
mod external;
mod join;

fn ty(machine: Machine) -> &'static str {
    match machine {
        Machine::I1 => "i1",
        Machine::I8 => "i8",
        Machine::I16 => "i16",
        Machine::I32 => "i32",
        Machine::I64 => "i64",
        Machine::I128 => "i128",
        Machine::F32 => "float",
        Machine::F64 => "double",
        Machine::Ptr => "ptr",
        Machine::Array => "{ ptr, i32 }",
    }
}

/// How a function takes and returns a boolean and an integer of less than
/// 32 bits.
#[derive(Clone, Copy, PartialEq)]
enum Convention {
    /// What the functions of native files do among themselves: a boolean is
    /// a C `int`, so a caller need not know how the target passes one bit, a
    /// small result fills its register and a small parameter is not trusted.
    Native,
    /// As C does where the caller and the callee extend such a value to 32
    /// bits: x86-64 and Apple's arm64.
    Extended,
    /// As C does where nobody extends it: the other arm64 systems, on which
    /// only the low byte of a `bool` counts.
    Plain,
}

impl Convention {
    /// What a function of a C library does for this target, as clang does.
    fn of_c(triple: &str) -> Convention {
        let is_arm64 = triple.starts_with("aarch64") || triple.starts_with("arm64");
        match is_arm64 && !triple.contains("-apple-") {
            true => Convention::Plain,
            false => Convention::Extended,
        }
    }
}

/// A type in a signature.
fn signature_type(scalar: Scalar, convention: Convention) -> &'static str {
    match scalar {
        Scalar::Bool if convention == Convention::Native => "i32",
        Scalar::Bool => "i1",
        other => ty(other.machine()),
    }
}

/// How a value of this type is extended to 32 bits, if it is.
fn extension(scalar: Scalar) -> Option<&'static str> {
    match scalar {
        Scalar::I8 | Scalar::I16 => Some("signext"),
        Scalar::U8 | Scalar::U16 | Scalar::Bool => Some("zeroext"),
        _ => None,
    }
}

/// A result type.
fn result_type(result: Option<Scalar>, convention: Convention) -> String {
    let Some(scalar) = result else {
        return "void".to_string();
    };
    let ty = signature_type(scalar, convention);
    let is_extended = match convention {
        Convention::Native => scalar != Scalar::Bool,
        Convention::Extended => true,
        Convention::Plain => false,
    };
    match extension(scalar).filter(|_| is_extended) {
        Some(extension) => format!("{extension} {ty}"),
        None => ty.to_string(),
    }
}

/// The type of an argument.
fn argument_type(scalar: Scalar, convention: Convention) -> String {
    let ty = signature_type(scalar, convention);
    match extension(scalar).filter(|_| convention == Convention::Extended) {
        Some(extension) => format!("{ty} {extension}"),
        None => ty.to_string(),
    }
}

/// The symbol of a native function. `prefix` names its file.
pub fn symbol(prefix: &str, function: &str) -> String {
    crate::symbol_names::function(prefix, function).replacen("perry_fn_", "perry_native_", 1)
}

/// Module metadata that tells the back end this is native code.
pub(crate) const MARKER: &str = "perry.native_mode";

/// What `--native-sanitize` has LLVM watch in native code while it runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sanitizer {
    /// ThreadSanitizer: two threads on the same memory with nothing that
    /// orders them.
    Thread,
    /// AddressSanitizer: memory that was freed or never belonged to the
    /// program.
    Address,
}

impl Sanitizer {
    pub const ALL: [Sanitizer; 2] = [Sanitizer::Thread, Sanitizer::Address];

    /// The name on the command line, which is clang's name too.
    pub fn name(self) -> &'static str {
        match self {
            Sanitizer::Thread => "thread",
            Sanitizer::Address => "address",
        }
    }

    /// What clang is told, to compile and to link.
    pub fn clang_flag(self) -> String {
        format!("-fsanitize={}", self.name())
    }

    pub(crate) fn of_clang_flag(flag: &str) -> Option<Sanitizer> {
        Sanitizer::ALL
            .into_iter()
            .find(|sanitizer| sanitizer.clang_flag() == flag)
    }

    /// Whether watched code may need this name from outside: a function of
    /// the library of the sanitizer, the bounds of the list of globals the
    /// linker makes for AddressSanitizer in an ELF file, or what takes that
    /// list away again at the end of a Mach-O program.
    pub fn provides(self, name: &str) -> bool {
        match self {
            Sanitizer::Thread => name.starts_with("__tsan_"),
            Sanitizer::Address => {
                name.starts_with("__asan_")
                    || [
                        "__start_asan_globals",
                        "__stop_asan_globals",
                        "__cxa_atexit",
                        "__dso_handle",
                    ]
                    .contains(&name)
            }
        }
    }

    /// The attribute of a function LLVM is to watch: the passes leave every
    /// other function as it is.
    fn attribute(self) -> &'static str {
        match self {
            Sanitizer::Thread => " sanitize_thread",
            Sanitizer::Address => " sanitize_address",
        }
    }

    /// The passes clang runs for it, after the optimizer as clang does.
    pub(crate) fn passes(self) -> &'static str {
        match self {
            Sanitizer::Thread => "tsan-module,function(tsan)",
            Sanitizer::Address => "asan",
        }
    }
}

/// Whether the lowest byte of a number comes first in memory. Perry has no
/// target with the other order; one that is added is left alone.
fn is_little_endian(triple: &str) -> bool {
    let of = ["x86_64", "i686", "aarch64", "arm64", "armv7", "wasm32"];
    of.iter().any(|name| triple.starts_with(name)) && !triple.starts_with("aarch64_be")
}

/// The IR of the native files of a program.
pub fn emit(module: &NativeModule, triple: &str) -> String {
    emit_for(module, triple, None, false)
}

/// [`emit`], with every function the IR defines watched by `sanitizer`, for a
/// processor that has the CRC-32C instruction or has none.
pub fn emit_for(
    module: &NativeModule,
    triple: &str,
    sanitizer: Option<Sanitizer>,
    has_crc32c: bool,
) -> String {
    let mut out = format!("target triple = \"{triple}\"\n\n");
    for (index, global) in module.globals.iter().enumerate() {
        let _ = writeln!(
            out,
            "@perry.g{index} = internal unnamed_addr global {} {}",
            ty(global.ty.machine()),
            constant(global)
        );
    }
    let _ = writeln!(out, "!{MARKER} = !{{!0}}\n!0 = !{{}}");
    emit_fields(module, &mut out);
    let has_jsconv = triple.starts_with("arm64-apple") || triple.starts_with("aarch64-apple");
    let mut to_int32 = false;
    let mut has_arenas = false;
    let mut hides_zero = false;
    let mut threads = BTreeSet::new();
    for function in &module.functions {
        let mut emitter = Emitter {
            module,
            c_convention: Convention::of_c(triple),
            convention: Convention::Native,
            has_jsconv,
            joins_bytes: sanitizer.is_none() && is_little_endian(triple),
            is_windows: triple.contains("-windows"),
            to_int32: false,
            hides_zero: false,
            has_arenas: false,
            threads: BTreeSet::new(),
            out: String::new(),
            next: 0,
            block: "entry".to_string(),
            is_terminated: false,
        };
        emitter.function(function);
        to_int32 |= emitter.to_int32;
        hides_zero |= emitter.hides_zero;
        has_arenas |= emitter.has_arenas;
        threads.append(&mut emitter.threads);
        out.push_str(&emitter.out);
    }
    for function in threads {
        emit_thread(&module.functions[function as usize].symbol, &mut out);
    }
    if to_int32 {
        out.push_str(TO_INT32);
    }
    if hides_zero {
        out.push_str(MINUS_ZERO);
    }
    if module.has_crc32c {
        checksum::emit(triple, has_crc32c, &mut out);
    }
    match &module.sites {
        Some(sites) => debug::emit(sites, &mut out),
        None if has_arenas => out.push_str(ARENAS),
        None => {}
    }
    if module.has_threads && triple.contains("-windows") {
        out.push_str(WINDOWS_THREADS);
    }
    external::declare(module, Convention::of_c(triple), &mut out);
    out.push_str(DECLARATIONS);
    let frame_pointer = match frame_pointer(triple) {
        Some(kept) => format!(" \"frame-pointer\"=\"{kept}\""),
        None => String::new(),
    };
    let watched = sanitizer.map_or("", Sanitizer::attribute);
    let _ = writeln!(
        out,
        "attributes #0 = {{ nounwind null_pointer_is_valid \"no-builtin-calloc\"{frame_pointer}{watched} }}\n\
         attributes #1 = {{ nounwind }}"
    );
    out
}

/// What a new thread runs: the system calls a function that returns an
/// address, and a function of the program returns nothing.
fn emit_thread(symbol: &str, out: &mut String) {
    let _ = write!(
        out,
        "\ndefine internal ptr @perry.thread.{symbol}(ptr %job) #0 {{\n  \
         call void @{symbol}(ptr %job)\n  ret ptr null\n}}\n"
    );
}

/// Where a function keeps the frame pointer: where clang keeps it at `-O2` for
/// the same target, so a function has the instructions of the same function in
/// C, and a profiler or a crash trace finds its frame where it finds one of C.
/// `None` where clang keeps none.
fn frame_pointer(triple: &str) -> Option<&'static str> {
    let is_arm64 = triple.starts_with("aarch64") || triple.starts_with("arm64");
    if is_arm64 && triple.contains("-windows") {
        // No frame, but nothing else is kept in the register.
        Some("reserved")
    } else if is_arm64 || triple.contains("-android") {
        // In a function that calls another one.
        Some("non-leaf-no-reserve")
    } else if triple.contains("-apple-") {
        Some("all")
    } else {
        None
    }
}

/// What an access to an array of numbers reads or writes. Two arrays can be
/// views of the same bytes, whatever their types.
const NUMBERS: u32 = 4;
/// The fields of an arena itself.
const ARENA: u32 = 6;
/// The first metadata node of the fields; each takes two.
const FIRST_FIELD: u32 = 7;

/// The number of a field among those of all structs.
fn field_number(module: &NativeModule, id: FieldId) -> u32 {
    let before = &module.structs[..id.class as usize];
    let count: usize = before.iter().map(|class| class.fields.len()).sum();
    count as u32 + id.field
}

/// Tells LLVM that two different fields never share memory, as C does, and that
/// none shares it with an array of numbers. A class whose objects' addresses
/// the program works with has no such promise (`Emitter::tag`).
fn emit_fields(module: &NativeModule, out: &mut String) {
    out.push_str(
        "!1 = !{!\"native\"}\n!2 = !{i8 0, i8 2}\n\
         !3 = !{!\"numbers\", !1, i64 0}\n!4 = !{!3, !3, i64 0}\n\
         !5 = !{!\"arena\", !1, i64 0}\n!6 = !{!5, !5, i64 0}\n",
    );
    let mut node = FIRST_FIELD;
    for class in &module.structs {
        for field in &class.fields {
            let _ = writeln!(
                out,
                "!{node} = !{{!\"{}.{}\", !1, i64 0}}\n!{} = !{{!{node}, !{node}, i64 0}}",
                class.name,
                field.name,
                node + 1
            );
            node += 2;
        }
    }
}

/// LLVM drops the declarations nothing uses. `emit` writes the two groups of
/// attributes after them: `#0` for what the IR defines, `#1` for what it only
/// declares. `null_pointer_is_valid` keeps an access through `null` in the
/// program, so it stops there as an access does; otherwise LLVM would assume
/// that it never happens. Without `calloc` LLVM drops the zeros that the code
/// after `new` overwrites, as it should.
const DECLARATIONS: &str = "
declare i32 @llvm.aarch64.fjcvtzs(double)
declare i32 @llvm.ctlz.i32(i32, i1)
declare i16 @llvm.bswap.i16(i16)
declare i32 @llvm.bswap.i32(i32)
declare i64 @llvm.bswap.i64(i64)
declare i64 @llvm.fptosi.sat.i64.f64(double)
declare double @llvm.fabs.f64(double)
declare double @llvm.minimum.f64(double, double)
declare double @llvm.maximum.f64(double, double)
declare double @llvm.sqrt.f64(double)
declare double @llvm.floor.f64(double)
declare double @llvm.ceil.f64(double)
declare double @llvm.trunc.f64(double)
declare void @llvm.trap()
declare noalias ptr @malloc(i64) #1
declare noalias ptr @calloc(i64, i64) #1
declare void @llvm.memmove.p0.p0.i64(ptr, ptr, i64, i1)
declare void @free(ptr) #1
declare i32 @pthread_create(ptr, ptr, ptr, ptr) #1
declare i32 @pthread_join(ptr, ptr) #1
";

/// `pthread_create` and `pthread_join` as Windows has them. The name of a thread
/// is its handle, which stays open until the thread is joined. The system reads
/// 32 bits of what a thread returns, and they are 0 here too.
const WINDOWS_THREADS: &str = "
define internal i32 @perry.start_thread(ptr %name, ptr %run, ptr %job) #0 {
  %thread = call ptr @CreateThread(ptr null, i64 0, ptr %run, ptr %job, i32 0, ptr null)
  store ptr %thread, ptr %name
  %has_none = icmp eq ptr %thread, null
  %error = zext i1 %has_none to i32
  ret i32 %error
}

define internal void @perry.join_thread(ptr %thread) #0 {
  %waited = call i32 @WaitForSingleObject(ptr %thread, i32 -1)
  %closed = call i32 @CloseHandle(ptr %thread)
  ret void
}

declare ptr @CreateThread(ptr, i64, ptr, ptr, i32, ptr) #1
declare i32 @WaitForSingleObject(ptr, i32) #1
declare i32 @CloseHandle(ptr) #1
";

/// Up to LLVM 23.1.4, `0.0 / x * y` loses the NaN of `0 / 0` when `x` comes
/// from an integer. LLVM then has to know that the numerator is zero. Adding
/// `-0.0` changes no double, and LLVM does not know the value of this global,
/// so it cannot know the sum. Loops still vectorize. Remove this once Perry
/// requires an LLVM with the fix.
const MINUS_ZERO: &str = "
@perry.minus_zero = internal externally_initialized global double -0.0
";

/// `ToInt32` for targets without an instruction for it. From 2^63 on, the low
/// 32 bits are the mantissa shifted left; NaN and the infinities give 0.
const TO_INT32: &str = "
define internal i32 @perry.to_int32(double %x) #0 {
  %size = call double @llvm.fabs.f64(double %x)
  %is_small = fcmp olt double %size, 0x43E0000000000000
  br i1 %is_small, label %small, label %large
small:
  %whole = fptosi double %x to i64
  %low = trunc i64 %whole to i32
  ret i32 %low
large:
  %bits = bitcast double %x to i64
  %high = lshr i64 %bits, 52
  %exponent = and i64 %high, 2047
  %shift = sub i64 %exponent, 1075
  %is_zero = icmp ugt i64 %shift, 31
  br i1 %is_zero, label %zero, label %shifted
zero:
  ret i32 0
shifted:
  %fraction = and i64 %bits, 4503599627370495
  %mantissa = or i64 %fraction, 4503599627370496
  %moved = shl i64 %mantissa, %shift
  %positive = trunc i64 %moved to i32
  %negative = sub i32 0, %positive
  %has_sign = icmp slt i64 %bits, 0
  %result = select i1 %has_sign, i32 %negative, i32 %positive
  ret i32 %result
}
";

/// An arena is one block: where the next allocation goes, the end of the
/// memory in use, the last of the extra blocks and the size asked for, then
/// the memory itself. In JavaScript structs do not count towards the size, so
/// an arena that is full gets another block.
const ARENAS: &str = "
define internal ptr @perry.new_arena(i64 %size) #0 {
  %bytes = add i64 %size, 32
  %arena = call noalias nonnull ptr @calloc(i64 1, i64 %bytes)
  %first = getelementptr inbounds i8, ptr %arena, i64 32
  %end = getelementptr inbounds i8, ptr %arena, i64 %bytes
  store ptr %first, ptr %arena, !tbaa !6
  %end_at = getelementptr inbounds i8, ptr %arena, i64 8
  store ptr %end, ptr %end_at, !tbaa !6
  %size_at = getelementptr inbounds i8, ptr %arena, i64 24
  %low = trunc i64 %size to i32
  store i32 %low, ptr %size_at, !tbaa !6
  ret ptr %arena
}

define internal ptr @perry.arena_allocate(ptr %arena, i64 %bytes, i64 %align) #0 {
  %next = load ptr, ptr %arena, !tbaa !6
  %end_at = getelementptr inbounds i8, ptr %arena, i64 8
  %end = load ptr, ptr %end_at, !tbaa !6
  %address = ptrtoint ptr %next to i64
  %back = sub i64 0, %address
  %last = sub i64 %align, 1
  %gap = and i64 %back, %last
  %end_address = ptrtoint ptr %end to i64
  %left = sub i64 %end_address, %address
  %needed = add nuw i64 %gap, %bytes
  %fits = icmp ule i64 %needed, %left
  br i1 %fits, label %inside, label %full
inside:
  %start = getelementptr inbounds i8, ptr %next, i64 %gap
  %after = getelementptr inbounds i8, ptr %start, i64 %bytes
  store ptr %after, ptr %arena, !tbaa !6
  ret ptr %start
full:
  %added = call ptr @perry.grow_arena(ptr %arena, i64 %bytes)
  ret ptr %added
}

define internal ptr @perry.grow_arena(ptr %arena, i64 %bytes) #0 noinline cold {
  %size_at = getelementptr inbounds i8, ptr %arena, i64 24
  %low = load i32, ptr %size_at, !tbaa !6
  %size = zext i32 %low to i64
  %is_large = icmp ugt i64 %bytes, %size
  %room = select i1 %is_large, i64 %bytes, i64 %size
  %total = add i64 %room, 16
  %block = call noalias nonnull ptr @calloc(i64 1, i64 %total)
  %block_at = getelementptr inbounds i8, ptr %arena, i64 16
  %before = load ptr, ptr %block_at, !tbaa !6
  store ptr %before, ptr %block, !tbaa !6
  store ptr %block, ptr %block_at, !tbaa !6
  %start = getelementptr inbounds i8, ptr %block, i64 16
  %after = getelementptr inbounds i8, ptr %start, i64 %bytes
  store ptr %after, ptr %arena, !tbaa !6
  %end = getelementptr inbounds i8, ptr %block, i64 %total
  %end_at = getelementptr inbounds i8, ptr %arena, i64 8
  store ptr %end, ptr %end_at, !tbaa !6
  ret ptr %start
}

define internal void @perry.free_arena(ptr %arena) #0 {
  %is_null = icmp eq ptr %arena, null
  br i1 %is_null, label %done, label %start
start:
  %block_at = getelementptr inbounds i8, ptr %arena, i64 16
  %last = load ptr, ptr %block_at, !tbaa !6
  br label %test
test:
  %block = phi ptr [ %last, %start ], [ %before, %block_done ]
  %has_block = icmp ne ptr %block, null
  br i1 %has_block, label %block_done, label %end
block_done:
  %before = load ptr, ptr %block, !tbaa !6
  call void @free(ptr %block)
  br label %test
end:
  call void @free(ptr %arena)
  br label %done
done:
  ret void
}
";

fn double(value: f64) -> String {
    format!("0x{:016X}", value.to_bits())
}

fn constant(global: &Global) -> String {
    match &global.start {
        Value::Int(_, value) => value.to_string(),
        Value::Float(value) => double(*value),
        Value::Null => "null".to_string(),
        Value::NoArray => "zeroinitializer".to_string(),
        // A `float` constant is written as the double of the same value.
        Value::Cast(Cast::FpTrunc, _, value) => match &**value {
            Value::Float(value) => double(*value as f32 as f64),
            other => unreachable!("not a constant: {other:?}"),
        },
        other => unreachable!("not a constant: {other:?}"),
    }
}

struct Emitter<'a> {
    module: &'a NativeModule,
    /// How the functions of a C library pass a boolean on this target.
    c_convention: Convention,
    /// How the function being written does.
    convention: Convention,
    has_jsconv: bool,
    /// Neighbouring bytes are read together. A sanitizer names each access.
    joins_bytes: bool,
    /// Threads are those of Windows, not of POSIX.
    is_windows: bool,
    to_int32: bool,
    hides_zero: bool,
    has_arenas: bool,
    /// The functions of the program that threads start in.
    threads: BTreeSet<u32>,
    out: String,
    next: u32,
    /// The label of the block being written.
    block: String,
    is_terminated: bool,
}

impl Emitter<'_> {
    fn convention_of(&self, function: &Function) -> Convention {
        match function.is_c_function {
            true => self.c_convention,
            false => Convention::Native,
        }
    }

    fn function(&mut self, function: &Function) {
        self.convention = self.convention_of(function);
        let params: Vec<String> = function
            .params
            .iter()
            .enumerate()
            .map(|(index, param)| match param.machine() {
                Machine::Array => format!("ptr %p{index}, i32 %p{index}.length"),
                _ => format!("{} %p{index}", argument_type(*param, self.convention)),
            })
            .collect();
        // Only the functions of a C library are for everyone to call.
        let linkage = match (function.is_c_function, function.is_exported) {
            (true, _) => "",
            (false, true) => "hidden ",
            (false, false) => "internal ",
        };
        let _ = writeln!(
            self.out,
            "\ndefine {linkage}{} @{}({}) #0 {{\nentry:",
            result_type(function.result, self.convention),
            function.symbol,
            params.join(", ")
        );
        for (index, local) in function.locals.iter().enumerate() {
            self.line(&format!("%l{index} = alloca {}", ty(*local)));
        }
        let after_locals = self.out.len();
        for (index, param) in function.params.iter().enumerate() {
            let value = self.param(index, *param, function.locals[index]);
            self.line(&format!(
                "store {} {value}, ptr %l{index}",
                ty(function.locals[index])
            ));
        }
        let threads = self.threads.len();
        self.stmts(&function.body);
        if self.threads.len() != threads {
            // Where the system writes the name of a thread it started.
            self.out
                .insert_str(after_locals, "  %thread = alloca ptr\n");
        }
        if !self.is_terminated {
            self.line(match function.result {
                None => "ret void",
                // The lowering refuses a function that can get here.
                Some(_) => "unreachable",
            });
        }
        self.out.push_str("}\n");
    }

    fn param(&mut self, index: usize, param: Scalar, register: Machine) -> String {
        let value = format!("%p{index}");
        let from = signature_type(param, self.convention);
        let op = match param {
            Scalar::Bool if self.convention == Convention::Native => "trunc",
            Scalar::F32 => "fpext",
            _ if register == Machine::Array => {
                return self.array(&value, &format!("{value}.length"));
            }
            _ if from == ty(register) => return value,
            _ if param.is_signed() => "sext",
            _ => "zext",
        };
        self.set(&format!("{op} {from} {value} to {}", ty(register)))
    }

    fn line(&mut self, text: &str) {
        let _ = writeln!(self.out, "  {text}");
    }

    fn set(&mut self, text: &str) -> String {
        let name = format!("%v{}", self.next);
        self.next += 1;
        self.line(&format!("{name} = {text}"));
        name
    }

    fn label(&mut self, name: &str) -> String {
        self.next += 1;
        format!("{name}{}", self.next)
    }

    fn start(&mut self, label: &str) {
        let _ = writeln!(self.out, "{label}:");
        self.block = label.to_string();
        self.is_terminated = false;
    }

    fn jump(&mut self, label: &str) {
        if !self.is_terminated {
            self.line(&format!("br label %{label}"));
            self.is_terminated = true;
        }
    }

    fn branch(&mut self, test: &Value, yes: &str, no: &str) {
        let test = self.value(test);
        self.line(&format!("br i1 {test}, label %{yes}, label %{no}"));
        self.is_terminated = true;
    }

    fn stmts(&mut self, stmts: &[Stmt]) {
        for stmt in stmts {
            self.stmt(stmt);
        }
    }

    fn stmt(&mut self, stmt: &Stmt) {
        match stmt {
            Stmt::Set(local, value) => {
                let text = self.value(value);
                self.line(&format!(
                    "store {} {text}, ptr %l{local}",
                    ty(value.machine())
                ));
            }
            Stmt::SetGlobal(global, value) => {
                let text = self.value(value);
                self.store(value.machine(), &text, &format!("@perry.g{global}"), "");
            }
            Stmt::Store(object, access, value) => {
                let object = self.value(object);
                let mut text = self.value(value);
                let address = self.address(object, *access);
                let tag = self.tag(*access);
                if value.machine() == Machine::I1 {
                    text = self.set(&format!("zext i1 {text} to i8"));
                    self.store(Machine::I8, &text, &address, &tag);
                } else {
                    self.store(value.machine(), &text, &address, &tag);
                }
            }
            Stmt::Do(value) => {
                self.value(value);
            }
            Stmt::Return(None) => {
                self.line("ret void");
                self.is_terminated = true;
            }
            Stmt::Return(Some(value)) => {
                let mut text = self.value(value);
                let mut result = ty(value.machine());
                if value.machine() == Machine::I1 && self.convention == Convention::Native {
                    text = self.set(&format!("zext i1 {text} to i32"));
                    result = "i32";
                }
                self.line(&format!("ret {result} {text}"));
                self.is_terminated = true;
            }
            Stmt::If(test, then, other) => {
                let (yes, no, end) = (self.label("then"), self.label("else"), self.label("end"));
                self.branch(test, &yes, &no);
                self.start(&yes);
                self.stmts(then);
                self.jump(&end);
                self.start(&no);
                self.stmts(other);
                self.jump(&end);
                self.start(&end);
            }
            Stmt::Loop {
                id,
                test,
                do_while,
                update,
                body,
            } => {
                let (test_label, body_label) = (self.label("test"), self.label("body"));
                self.jump(if *do_while { &body_label } else { &test_label });
                self.start(&test_label);
                match test {
                    Some(test) => self.branch(test, &body_label, &break_label(*id)),
                    None => self.jump(&body_label),
                }
                self.start(&body_label);
                self.stmts(body);
                self.jump(&continue_label(*id));
                self.start(&continue_label(*id));
                self.stmts(update);
                self.jump(&test_label);
                self.start(&break_label(*id));
            }
            Stmt::Block(id, body) => {
                self.stmts(body);
                self.jump(&break_label(*id));
                self.start(&break_label(*id));
            }
            Stmt::Switch {
                id,
                tests,
                default,
                cases,
            } => {
                let labels: Vec<String> = cases.iter().map(|_| self.label("case")).collect();
                for (test, case) in tests {
                    let next = self.label("next");
                    self.branch(test, &labels[*case], &next);
                    self.start(&next);
                }
                self.jump(&default.map_or(break_label(*id), |case| labels[case].clone()));
                for (index, body) in cases.iter().enumerate() {
                    self.start(&labels[index]);
                    self.stmts(body);
                    let next = labels.get(index + 1).cloned();
                    self.jump(&next.unwrap_or_else(|| break_label(*id)));
                }
                self.start(&break_label(*id));
            }
            Stmt::Break(id) => self.jump(&break_label(*id)),
            Stmt::Continue(id) => self.jump(&continue_label(*id)),
            Stmt::Require(test, report) => {
                let (yes, no) = (self.label("ok"), self.label("stop"));
                self.branch(test, &yes, &no);
                self.start(&no);
                match report {
                    Some(report) => self.stop(report),
                    None => self.line("call void @llvm.trap()"),
                }
                self.line("unreachable");
                self.start(&yes);
            }
        }
    }

    fn value(&mut self, value: &Value) -> String {
        if let Some(joined) = join::joined(value).filter(|_| self.joins_bytes) {
            return self.joined(joined, value.machine());
        }
        match value {
            Value::Int(_, value) => value.to_string(),
            Value::Float(value) => double(*value),
            Value::Local(local, machine) => {
                self.set(&format!("load {}, ptr %l{local}", ty(*machine)))
            }
            Value::Global(global, machine) => self.load(*machine, &format!("@perry.g{global}"), ""),
            Value::Null => "null".to_string(),
            Value::New(class) => {
                // Two objects never share an address, not even empty ones. As in
                // C, the program is wrong once memory runs out: `nonnull` lets
                // LLVM keep an object that never leaves a function in registers.
                let size = self.module.structs[*class as usize].size;
                self.set(&format!("call noalias nonnull ptr @malloc(i64 {size})"))
            }
            Value::Load(object, access, machine) => {
                let object = self.value(object);
                let address = self.address(object, *access);
                let tag = self.tag(*access);
                if *machine != Machine::I1 {
                    return self.load(*machine, &address, &tag);
                }
                let byte = self.load(Machine::I8, &address, &format!("{tag}, !range !2"));
                self.set(&format!("trunc nuw i8 {byte} to i1"))
            }
            Value::NoArray => "zeroinitializer".to_string(),
            Value::Array(first, length) => {
                let (first, length) = (self.value(first), self.value(length));
                self.array(&first, &length)
            }
            Value::Data(array) => {
                let array = self.value(array);
                self.part(&array, 0)
            }
            Value::Length(array) => {
                let array = self.value(array);
                self.part(&array, 1)
            }
            Value::Element(first, index, size) => {
                let (first, index) = (self.value(first), self.value(index));
                // LLVM vectorizes a masked index only as an offset in bytes.
                let bytes = self.set(&format!("mul nsw i64 {index}, {size}"));
                self.set(&format!(
                    "getelementptr inbounds i8, ptr {first}, i64 {bytes}"
                ))
            }
            Value::Binary {
                op,
                ty: machine,
                nuw,
                nsw,
                left,
                right,
            } => {
                let (left, right) = (self.value(left), self.value(right));
                let nuw = if *nuw { " nuw" } else { "" };
                let nsw = if *nsw { " nsw" } else { "" };
                self.set(&format!(
                    "{}{nuw}{nsw} {} {left}, {right}",
                    binary(*op),
                    ty(*machine)
                ))
            }
            Value::Compare(op, left, right) => {
                let machine = left.machine();
                let (left, right) = (self.value(left), self.value(right));
                self.set(&format!("{} {} {left}, {right}", compare(*op), ty(machine)))
            }
            Value::Cast(op, to, value) => {
                let from = value.machine();
                let value = self.value(value);
                self.set(&format!(
                    "{} {} {value} to {}",
                    cast(*op),
                    ty(from),
                    ty(*to)
                ))
            }
            Value::Intrinsic(op, _, args) => {
                let args: Vec<String> = args.iter().map(|arg| self.value(arg)).collect();
                self.intrinsic(*op, &args)
            }
            Value::If(test, yes, no) => {
                let machine = ty(yes.machine());
                let labels = (self.label("yes"), self.label("no"), self.label("value"));
                self.branch(test, &labels.0, &labels.1);
                self.start(&labels.0);
                let yes = self.value(yes);
                let from_yes = self.block.clone();
                self.jump(&labels.2);
                self.start(&labels.1);
                let no = self.value(no);
                let from_no = self.block.clone();
                self.jump(&labels.2);
                self.start(&labels.2);
                self.set(&format!(
                    "phi {machine} [ {yes}, %{from_yes} ], [ {no}, %{from_no} ]"
                ))
            }
            Value::Select(test, yes, no) => {
                let machine = ty(yes.machine());
                let test = self.value(test);
                let (yes, no) = (self.value(yes), self.value(no));
                self.set(&format!(
                    "select i1 {test}, {machine} {yes}, {machine} {no}"
                ))
            }
            Value::Call(callee, _, args) => self.call(*callee, args),
            Value::Atomic(op, scalar, address, operands) => {
                let address = self.value(address);
                let operands: Vec<String> = operands.iter().map(|x| self.value(x)).collect();
                self.atomic(*op, *scalar, &address, &operands)
            }
            Value::After(before, value) => {
                self.stmts(before);
                self.value(value)
            }
        }
    }

    /// The bytes of a number in one load.
    fn joined(&mut self, joined: join::Joined<'_>, to: Machine) -> String {
        let address = self.value(joined.first);
        let tag = self.tag(Access::Number(Scalar::U8));
        let bits = joined.bits;
        let mut value = self.set(&format!("load i{bits}, ptr {address}, align 1{tag}"));
        if joined.is_swapped {
            value = self.set(&format!(
                "call i{bits} @llvm.bswap.i{bits}(i{bits} {value})"
            ));
        }
        match to.bits() == bits {
            true => value,
            false => self.set(&format!("zext i{bits} {value} to {}", ty(to))),
        }
    }

    fn offset(&mut self, address: &str, bytes: u32) -> String {
        match bytes {
            0 => address.to_string(),
            _ => self.set(&format!(
                "getelementptr inbounds nuw i8, ptr {address}, i64 {bytes}"
            )),
        }
    }

    fn address(&mut self, object: String, access: Access) -> String {
        let offset = match access {
            Access::Field(id) => {
                self.module.structs[id.class as usize].fields[id.field as usize].offset
            }
            Access::Number(_) => 0,
            Access::ArenaSize => 24,
        };
        self.offset(&object, offset)
    }

    /// The metadata that says what an access can share memory with.
    fn tag(&self, access: Access) -> String {
        let node = match access {
            Access::Field(id) if !self.module.structs[id.class as usize].is_addressed => {
                FIRST_FIELD + 2 * field_number(self.module, id) + 1
            }
            Access::Field(_) | Access::Number(_) => NUMBERS,
            Access::ArenaSize => ARENA,
        };
        format!(", !tbaa !{node}")
    }

    fn array(&mut self, first: &str, length: &str) -> String {
        let address = self.set(&format!(
            "insertvalue {{ ptr, i32 }} poison, ptr {first}, 0"
        ));
        self.set(&format!(
            "insertvalue {{ ptr, i32 }} {address}, i32 {length}, 1"
        ))
    }

    fn part(&mut self, array: &str, index: u32) -> String {
        self.set(&format!("extractvalue {{ ptr, i32 }} {array}, {index}"))
    }

    /// Reads a value; the two parts of an array one by one, which LLVM
    /// follows better than one load.
    fn load(&mut self, machine: Machine, address: &str, tag: &str) -> String {
        if machine != Machine::Array {
            return self.set(&format!("load {}, ptr {address}{tag}", ty(machine)));
        }
        let first = self.set(&format!("load ptr, ptr {address}{tag}"));
        let length_at = self.offset(address, 8);
        let length = self.set(&format!("load i32, ptr {length_at}{tag}"));
        self.array(&first, &length)
    }

    fn store(&mut self, machine: Machine, value: &str, address: &str, tag: &str) {
        if machine != Machine::Array {
            return self.line(&format!(
                "store {} {value}, ptr {address}{tag}",
                ty(machine)
            ));
        }
        let (first, length) = (self.part(value, 0), self.part(value, 1));
        self.line(&format!("store ptr {first}, ptr {address}{tag}"));
        let length_at = self.offset(address, 8);
        self.line(&format!("store i32 {length}, ptr {length_at}{tag}"));
    }

    /// The instruction clang emits for the `atomic_*` function of C with the
    /// same name, on an element of an array of numbers.
    fn atomic(&mut self, op: Atomic, scalar: Scalar, address: &str, operands: &[String]) -> String {
        let int = ty(scalar.machine());
        let tag = self.tag(Access::Number(scalar));
        let end = format!("seq_cst, align {}{tag}", scalar.align());
        let name = match op {
            Atomic::Load => return self.set(&format!("load atomic {int}, ptr {address} {end}")),
            Atomic::Store => {
                let value = &operands[0];
                self.line(&format!("store atomic {int} {value}, ptr {address} {end}"));
                return String::new();
            }
            Atomic::CompareExchange => {
                let (expected, new) = (&operands[0], &operands[1]);
                let both = self.set(&format!(
                    "cmpxchg ptr {address}, {int} {expected}, {int} {new} seq_cst {end}"
                ));
                return self.set(&format!("extractvalue {{ {int}, i1 }} {both}, 0"));
            }
            Atomic::Add => "add",
            Atomic::Sub => "sub",
            Atomic::And => "and",
            Atomic::Or => "or",
            Atomic::Xor => "xor",
            Atomic::Exchange => "xchg",
        };
        let value = &operands[0];
        self.set(&format!(
            "atomicrmw {name} ptr {address}, {int} {value} {end}"
        ))
    }

    fn call(&mut self, callee: Callee, args: &[Value]) -> String {
        let (convention, params) = match callee {
            Callee::Function(index) => {
                let function = &self.module.functions[index as usize];
                (self.convention_of(function), function.params.as_slice())
            }
            Callee::External(index) => return self.call_external(index, args),
            _ => (Convention::Native, &[][..]),
        };
        let mut texts = Vec::new();
        for (index, arg) in args.iter().enumerate() {
            let text = self.value(arg);
            texts.push(match arg.machine() {
                Machine::Array => {
                    let (first, length) = (self.part(&text, 0), self.part(&text, 1));
                    format!("ptr {first}, i32 {length}")
                }
                _ if convention != Convention::Native => {
                    format!("{} {text}", argument_type(params[index], convention))
                }
                Machine::I1 => format!("i32 {}", self.set(&format!("zext i1 {text} to i32"))),
                machine => format!("{} {text}", ty(machine)),
            });
        }
        self.has_arenas |= matches!(
            callee,
            Callee::NewArena | Callee::ArenaAllocate | Callee::FreeArena
        );
        let texts = texts.join(", ");
        let debug = debug::function(callee).filter(|_| self.module.sites.is_some());
        if let Some(call) = debug {
            let call = format!("{call}({texts})");
            if matches!(callee, Callee::Free | Callee::FreeArena) {
                self.line(&call);
                return String::new();
            }
            return self.set(&call);
        }
        let function = match callee {
            Callee::Function(index) => &self.module.functions[index as usize],
            Callee::External(_) => unreachable!("a C function is called by `call_external`"),
            Callee::Allocate => {
                let bytes = self.set(&format!("mul nuw i64 {}", texts.replace("i64 ", "")));
                return self.set(&format!("call noalias nonnull ptr @malloc(i64 {bytes})"));
            }
            Callee::AllocateZeros => {
                return self.set(&format!("call noalias nonnull ptr @calloc({texts})"));
            }
            Callee::NewArena => return self.set(&format!("call ptr @perry.new_arena({texts})")),
            Callee::Crc32c => return self.set(&format!("call i32 @perry.crc32c({texts})")),
            Callee::ArenaAllocate => {
                return self.set(&format!("call nonnull ptr @perry.arena_allocate({texts})"));
            }
            Callee::CheckMemory => unreachable!("only a debug build checks memory"),
            Callee::StartThread(index) => {
                let symbol = &self.module.functions[index as usize].symbol;
                // In a debug build the place of the call comes after the job.
                let (job, site) = match texts.rsplit_once(", ") {
                    Some((job, site)) if self.module.sites.is_some() => (job, Some(site)),
                    _ => (texts.as_str(), None),
                };
                let run = format!("ptr @perry.thread.{symbol}, {job}");
                let call = match self.is_windows {
                    true => format!("call i32 @perry.start_thread(ptr %thread, {run})"),
                    false => format!("call i32 @pthread_create(ptr %thread, ptr null, {run})"),
                };
                self.threads.insert(index);
                let error = self.set(&call);
                let is_started = self.set(&format!("icmp eq i32 {error}, 0"));
                let (yes, no) = (self.label("started"), self.label("stop"));
                self.line(&format!("br i1 {is_started}, label %{yes}, label %{no}"));
                self.start(&no);
                self.line("call void @llvm.trap()");
                self.line("unreachable");
                self.start(&yes);
                let thread = self.set("load ptr, ptr %thread");
                let Some(site) = site else {
                    return thread;
                };
                return self.set(&format!(
                    "call ptr @perry.debug_thread(ptr {thread}, {site})"
                ));
            }
            Callee::JoinThread => {
                // The debug memory knows what the system calls the thread.
                let thread = match self.module.sites {
                    Some(_) => {
                        let thread = self.set(&format!("call ptr @perry.debug_join({texts})"));
                        format!("ptr {thread}")
                    }
                    None => texts,
                };
                if self.is_windows {
                    self.line(&format!("call void @perry.join_thread({thread})"));
                } else {
                    self.set(&format!("call i32 @pthread_join({thread}, ptr null)"));
                }
                return String::new();
            }
            Callee::Free | Callee::FreeArena | Callee::Move => {
                self.line(&match callee {
                    Callee::Free => format!("call void @free({texts})"),
                    Callee::FreeArena => format!("call void @perry.free_arena({texts})"),
                    _ => format!("call void @llvm.memmove.p0.p0.i64({texts}, i1 false)"),
                });
                return String::new();
            }
        };
        let result = function.result;
        let call = format!(
            "call {} @{}({})",
            result_type(result, convention),
            function.symbol,
            texts
        );
        match result {
            None => {
                self.line(&call);
                String::new()
            }
            Some(Scalar::Bool) if convention == Convention::Native => {
                let value = self.set(&call);
                self.set(&format!("trunc i32 {value} to i1"))
            }
            Some(_) => self.set(&call),
        }
    }

    fn intrinsic(&mut self, op: Intrinsic, args: &[String]) -> String {
        let name = match op {
            Intrinsic::ToInt32 if self.has_jsconv => {
                return self.set(&format!(
                    "call i32 @llvm.aarch64.fjcvtzs(double {})",
                    args[0]
                ));
            }
            Intrinsic::ToInt32 => {
                self.to_int32 = true;
                return self.set(&format!("call i32 @perry.to_int32(double {})", args[0]));
            }
            Intrinsic::ToInt64Saturating => {
                return self.set(&format!(
                    "call i64 @llvm.fptosi.sat.i64.f64(double {})",
                    args[0]
                ));
            }
            Intrinsic::CountLeadingZeros => {
                return self.set(&format!(
                    "call i32 @llvm.ctlz.i32(i32 {}, i1 false)",
                    args[0]
                ));
            }
            Intrinsic::HideZero => {
                self.hides_zero = true;
                let zero = self.set("load double, ptr @perry.minus_zero, !invariant.load !0");
                return self.set(&format!("fadd double {}, {zero}", args[0]));
            }
            Intrinsic::Minimum => "minimum",
            Intrinsic::Maximum => "maximum",
            Intrinsic::Abs => "fabs",
            Intrinsic::Sqrt => "sqrt",
            Intrinsic::Floor => "floor",
            Intrinsic::Ceil => "ceil",
            Intrinsic::Trunc => "trunc",
        };
        let args: Vec<String> = args.iter().map(|arg| format!("double {arg}")).collect();
        self.set(&format!(
            "call double @llvm.{name}.f64({})",
            args.join(", ")
        ))
    }
}

fn break_label(id: JumpId) -> String {
    format!("break{id}.")
}

fn continue_label(id: JumpId) -> String {
    format!("continue{id}.")
}

fn binary(op: BinaryOp) -> &'static str {
    match op {
        BinaryOp::Add => "add",
        BinaryOp::Sub => "sub",
        BinaryOp::Mul => "mul",
        BinaryOp::UDiv => "udiv",
        BinaryOp::SDiv => "sdiv",
        BinaryOp::URem => "urem",
        BinaryOp::SRem => "srem",
        BinaryOp::And => "and",
        BinaryOp::Or => "or",
        BinaryOp::Xor => "xor",
        BinaryOp::Shl => "shl",
        BinaryOp::LShr => "lshr",
        BinaryOp::AShr => "ashr",
        BinaryOp::FAdd => "fadd",
        BinaryOp::FSub => "fsub",
        BinaryOp::FMul => "fmul",
        BinaryOp::FDiv => "fdiv",
        BinaryOp::FRem => "frem",
    }
}

fn compare(op: Compare) -> &'static str {
    match op {
        Compare::Eq => "icmp eq",
        Compare::Ne => "icmp ne",
        Compare::ULt => "icmp ult",
        Compare::ULe => "icmp ule",
        Compare::UGt => "icmp ugt",
        Compare::UGe => "icmp uge",
        Compare::SLt => "icmp slt",
        Compare::SLe => "icmp sle",
        Compare::SGt => "icmp sgt",
        Compare::SGe => "icmp sge",
        Compare::FEq => "fcmp oeq",
        Compare::FNe => "fcmp une",
        Compare::FLt => "fcmp olt",
        Compare::FLe => "fcmp ole",
        Compare::FGt => "fcmp ogt",
        Compare::FGe => "fcmp oge",
        Compare::FNonZero => "fcmp one",
    }
}

fn cast(op: Cast) -> &'static str {
    match op {
        Cast::Trunc => "trunc",
        Cast::ZExt => "zext",
        Cast::SExt => "sext",
        Cast::FpTrunc => "fptrunc",
        Cast::FpExt => "fpext",
        Cast::UiToFp => "uitofp",
        Cast::SiToFp => "sitofp",
        Cast::FpToUi => "fptoui",
        Cast::FpToSi => "fptosi",
        Cast::PtrToInt => "ptrtoint",
        Cast::IntToPtr => "inttoptr",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `negate(x: boolean): boolean`, and `byte(x: u8, flag: boolean): u8`
    /// that calls it.
    fn module(is_c_function: bool) -> NativeModule {
        let flag = |local| Box::new(Value::Local(local, Machine::I1));
        let negate = Function {
            symbol: "negate".to_string(),
            is_exported: !is_c_function,
            is_c_function,
            params: vec![Scalar::Bool],
            result: Some(Scalar::Bool),
            locals: vec![Machine::I1],
            body: vec![Stmt::Return(Some(Value::Compare(
                Compare::Eq,
                flag(0),
                Box::new(Value::Int(Machine::I1, 0)),
            )))],
        };
        let call = Value::Call(Callee::Function(0), Some(Machine::I1), vec![*flag(1)]);
        let byte = Function {
            symbol: "byte".to_string(),
            params: vec![Scalar::U8, Scalar::Bool],
            result: Some(Scalar::U8),
            locals: vec![Machine::I8, Machine::I1],
            body: vec![
                Stmt::Do(call),
                Stmt::Return(Some(Value::Local(0, Machine::I8))),
            ],
            ..negate.clone()
        };
        NativeModule {
            functions: vec![negate, byte],
            ..Default::default()
        }
    }

    #[test]
    fn a_function_of_a_c_library_has_its_name_and_c_types() {
        // Where C extends a small value to 32 bits, both sides say so.
        for triple in ["x86_64-unknown-linux-gnu", "arm64-apple-macosx15.0.0"] {
            let ir = emit(&module(true), triple);
            assert!(ir.contains("\ndefine zeroext i1 @negate(i1 zeroext %p0) #0 {"));
            assert!(ir.contains("\ndefine zeroext i8 @byte(i8 zeroext %p0, i1 zeroext %p1) #0 {"));
            assert!(ir.contains(" = call zeroext i1 @negate(i1 zeroext %v"));
            // A boolean is one bit all the way.
            let functions = ir.split("\ndeclare ").next().unwrap_or_default();
            assert!(!functions.contains("i32"), "{ir}");
        }
        // Elsewhere nobody does, and the target's rule decides.
        for triple in ["aarch64-unknown-linux-gnu", "aarch64-linux-android"] {
            let ir = emit(&module(true), triple);
            assert!(ir.contains("\ndefine i1 @negate(i1 %p0) #0 {"), "{ir}");
            assert!(ir.contains("\ndefine i8 @byte(i8 %p0, i1 %p1) #0 {"));
            assert!(ir.contains(" = call i1 @negate(i1 %v"));
        }
    }

    /// `f(x: T): T` of a C library, in the IR for `triple`.
    fn identity(scalar: Scalar, triple: &str) -> String {
        let machine = scalar.machine();
        let function = Function {
            symbol: "f".to_string(),
            is_exported: false,
            is_c_function: true,
            params: vec![scalar],
            result: Some(scalar),
            locals: vec![machine],
            body: vec![Stmt::Return(Some(Value::Local(0, machine)))],
        };
        let module = NativeModule {
            functions: vec![function],
            ..Default::default()
        };
        let ir = emit(&module, triple);
        let line = ir.lines().find(|line| line.starts_with("define "));
        line.expect("a function").to_string()
    }

    #[test]
    fn small_integers_of_a_c_library_are_extended_as_clang_does() {
        let cases = [
            (Scalar::U8, "zeroext", "i8"),
            (Scalar::U16, "zeroext", "i16"),
            (Scalar::I8, "signext", "i8"),
            (Scalar::I16, "signext", "i16"),
        ];
        for (scalar, extension, ty) in cases {
            for triple in ["x86_64-unknown-linux-gnu", "arm64-apple-macosx15.0.0"] {
                let expected = format!("define {extension} {ty} @f({ty} {extension} %p0) #0 {{");
                assert_eq!(identity(scalar, triple), expected, "{triple}");
            }
            let expected = format!("define {ty} @f({ty} %p0) #0 {{");
            assert_eq!(identity(scalar, "aarch64-unknown-linux-gnu"), expected);
        }
        // A value of 32 bits or more has no rule of its own on any of them.
        for triple in ["x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu"] {
            let line = identity(Scalar::U32, triple);
            assert_eq!(line, "define i32 @f(i32 %p0) #0 {", "{triple}");
        }
    }

    #[test]
    fn other_functions_stay_out_of_sight() {
        let ir = emit(&module(false), "x86_64-unknown-linux-gnu");
        assert!(ir.contains("\ndefine hidden i32 @negate(i32 %p0) #0 {"));
        assert!(ir.contains("\ndefine hidden zeroext i8 @byte(i8 %p0, i32 %p1) #0 {"));
        assert!(ir.contains(" = call i32 @negate(i32 %v"));
        let mut module = module(false);
        module.functions[1].is_exported = false;
        let ir = emit(&module, "x86_64-unknown-linux-gnu");
        assert!(ir.contains("\ndefine internal zeroext i8 @byte(i8 %p0, i32 %p1) #0 {"));
    }

    /// The names of everything a piece of IR defines.
    fn defined(ir: &str) -> Vec<&str> {
        let lines = ir.lines().filter(|line| {
            line.starts_with("define ") || (line.starts_with('@') && line.contains(" = "))
        });
        lines
            .filter_map(|line| line.split('@').nth(1)?.split(['(', ' ']).next())
            .collect()
    }

    #[test]
    fn what_the_ir_defines_itself_has_no_name_of_a_function() {
        // A function has the name of its export or one that starts with
        // `perry_native_`; a dot is in neither.
        let mut debug = String::new();
        debug::emit(&["a.ts:1:1".to_string()], &mut debug);
        for ir in [MINUS_ZERO, TO_INT32, ARENAS, debug.as_str()] {
            let names = defined(ir);
            assert!(!names.is_empty());
            for name in names {
                assert!(name.starts_with("perry."), "{name}");
            }
        }
        let module = NativeModule {
            globals: vec![Global {
                name: "calls".to_string(),
                ty: Scalar::U32,
                start: Value::Int(Machine::I32, 0),
            }],
            ..module(true)
        };
        let ir = emit(&module, "x86_64-unknown-linux-gnu");
        assert_eq!(defined(&ir), ["perry.g0", "negate", "byte"]);
    }

    /// The attributes of the functions the IR defines, and of those it only
    /// declares.
    fn attributes(ir: &str) -> (&str, &str) {
        let group = |name: &str| {
            let line = ir.lines().find(|line| line.starts_with(name));
            line.unwrap_or_else(|| panic!("{name} in:\n{ir}"))
        };
        (group("attributes #0 = "), group("attributes #1 = "))
    }

    #[test]
    fn functions_keep_the_frame_pointer_where_clang_does() {
        // What clang 23 says at `-O2` for each target Perry has a name for.
        let cases = [
            ("aarch64-unknown-linux-gnu", "non-leaf-no-reserve"),
            ("aarch64-unknown-linux-musl", "non-leaf-no-reserve"),
            ("aarch64-unknown-linux-ohos", "non-leaf-no-reserve"),
            ("aarch64-unknown-linux-android29", "non-leaf-no-reserve"),
            ("x86_64-unknown-linux-android29", "non-leaf-no-reserve"),
            ("arm64-apple-macosx15.0.0", "non-leaf-no-reserve"),
            ("arm64-apple-ios17.0", "non-leaf-no-reserve"),
            ("arm64-apple-ios17.0-simulator", "non-leaf-no-reserve"),
            ("arm64-apple-tvos17.0", "non-leaf-no-reserve"),
            ("arm64-apple-watchos26.0", "non-leaf-no-reserve"),
            ("arm64-apple-xros1.0", "non-leaf-no-reserve"),
            ("x86_64-apple-macosx15.0.0", "all"),
            ("aarch64-pc-windows-msvc", "reserved"),
        ];
        for (triple, kept) in cases {
            for is_c_function in [true, false] {
                let ir = emit(&module(is_c_function), triple);
                let (defined, declared) = attributes(&ir);
                let expected = format!(
                    "attributes #0 = {{ nounwind null_pointer_is_valid \"no-builtin-calloc\" \"frame-pointer\"=\"{kept}\" }}"
                );
                assert_eq!(defined, expected, "{triple}");
                assert_eq!(declared, "attributes #1 = { nounwind }", "{triple}");
            }
        }
    }

    #[test]
    fn functions_keep_no_frame_pointer_where_clang_keeps_none() {
        for triple in [
            "x86_64-unknown-linux-gnu",
            "x86_64-unknown-linux-musl",
            "x86_64-unknown-linux-ohos",
            "x86_64-pc-windows-msvc",
        ] {
            for is_c_function in [true, false] {
                let ir = emit(&module(is_c_function), triple);
                assert!(!ir.contains("frame-pointer"), "{triple}:\n{ir}");
                let (defined, declared) = attributes(&ir);
                let expected =
                    "attributes #0 = { nounwind null_pointer_is_valid \"no-builtin-calloc\" }";
                assert_eq!(defined, expected, "{triple}");
                assert_eq!(declared, "attributes #1 = { nounwind }", "{triple}");
            }
        }
    }

    #[test]
    fn every_function_the_ir_defines_follows_the_rule_of_the_frame_pointer() {
        // The rule is in the one group `#0`: a function of a program, one of a
        // C library, and the helpers of a release and of a debug build are in
        // it, and what is only declared is not.
        let with_memory = |sites| NativeModule {
            sites,
            ..module(true)
        };
        let release = emit(&with_memory(None), "arm64-apple-macosx15.0.0");
        let debug = emit(
            &with_memory(Some(vec!["a.ts:1:1".to_string()])),
            "arm64-apple-macosx15.0.0",
        );
        assert!(debug.contains("\ndefine internal ptr @perry.debug_allocate("));
        for ir in [release.as_str(), debug.as_str(), TO_INT32, ARENAS] {
            let mut count = 0;
            for line in ir.lines().filter(|line| line.starts_with("define ")) {
                assert!(line.contains(") #0 "), "{line}");
                count += 1;
            }
            assert!(count > 0);
            for line in ir.lines().filter(|line| line.starts_with("declare ")) {
                assert!(!line.contains("#0"), "{line}");
            }
        }
        for ir in [&release, &debug] {
            assert_eq!(ir.matches("\nattributes #").count(), 2, "{ir}");
            assert_eq!(ir.matches("\"frame-pointer\"=").count(), 1, "{ir}");
        }
    }

    #[test]
    fn a_sanitizer_watches_what_the_ir_defines_and_nothing_else() {
        let triple = "x86_64-unknown-linux-gnu";
        let plain = emit(&module(true), triple);
        assert_eq!(emit_for(&module(true), triple, None, false), plain);
        assert!(!plain.contains("sanitize"), "{plain}");
        for (sanitizer, attribute) in [
            (Sanitizer::Thread, "sanitize_thread"),
            (Sanitizer::Address, "sanitize_address"),
        ] {
            let ir = emit_for(&module(true), triple, Some(sanitizer), false);
            let (defined, declared) = attributes(&ir);
            let expected = format!(
                "attributes #0 = {{ nounwind null_pointer_is_valid \"no-builtin-calloc\" {attribute} }}"
            );
            assert_eq!(defined, expected);
            assert_eq!(declared, "attributes #1 = { nounwind }");
            // Nothing else differs from the build without it.
            assert_eq!(ir.replace(&format!(" {attribute}"), ""), plain);
            assert_eq!(
                Sanitizer::of_clang_flag(&sanitizer.clang_flag()),
                Some(sanitizer)
            );
        }
        assert_eq!(Sanitizer::of_clang_flag("-fsanitize=memory"), None);
    }

    /// `work(job)`, and `f(job)` that starts two threads in it and waits for
    /// the first.
    fn with_threads() -> NativeModule {
        threads_at(&[])
    }

    /// The same; in a debug build each call also has the number of its place.
    fn threads_at(sites: &[i128]) -> NativeModule {
        let site = |at: usize| sites.get(at).map(|site| Value::Int(Machine::I32, *site));
        let at = |mut args: Vec<Value>, place| {
            args.extend(site(place));
            args
        };
        let job = || Value::Local(0, Machine::Ptr);
        let start = |place| {
            let args = at(vec![job()], place);
            Value::Call(Callee::StartThread(0), Some(Machine::Ptr), args)
        };
        let work = Function {
            symbol: "work".to_string(),
            is_exported: false,
            is_c_function: false,
            params: vec![Scalar::Pointer(0)],
            result: None,
            locals: vec![Machine::Ptr],
            body: vec![],
        };
        let join = Value::Call(
            Callee::JoinThread,
            None,
            at(vec![Value::Local(1, Machine::Ptr)], 1),
        );
        let f = Function {
            symbol: "f".to_string(),
            is_c_function: true,
            locals: vec![Machine::Ptr, Machine::Ptr],
            body: vec![Stmt::Set(1, start(0)), Stmt::Do(join), Stmt::Do(start(2))],
            ..work.clone()
        };
        let names = |site: &i128| format!("a.ts:{site}:1");
        NativeModule {
            functions: vec![work, f],
            has_threads: true,
            sites: (!sites.is_empty()).then(|| sites.iter().map(names).collect()),
            ..Default::default()
        }
    }

    #[test]
    fn a_debug_build_keeps_a_list_of_its_threads() {
        let ir = emit(&threads_at(&[1, 2, 3]), "x86_64-unknown-linux-gnu");
        let f = ir.split("\ndefine void @f(").nth(1).expect("the function");
        let f = f.split("\n}\n").next().expect("its end");
        let lines: Vec<&str> = f.lines().map(str::trim).collect();
        let at = |text: &str| {
            let found = lines.iter().position(|line| line.contains(text));
            found.unwrap_or_else(|| panic!("{text} in:\n{f}"))
        };
        // The system gets the job alone. What it calls the thread goes to the
        // debug memory, which hands out a name of its own.
        let create = at("@pthread_create(");
        assert!(
            lines[create].ends_with(", ptr @perry.thread.work, ptr %v0)"),
            "{f}"
        );
        let loaded = at("load ptr, ptr %thread");
        let name = lines[loaded].split(' ').next().expect("a value");
        let kept = format!(" = call ptr @perry.debug_thread(ptr {name}, i32 1)");
        assert!(lines[loaded + 1].ends_with(&kept), "{f}");
        assert_eq!(f.matches("@perry.debug_thread(").count(), 2, "{f}");
        assert!(f.contains("@perry.debug_thread(ptr %v"), "{f}");
        assert!(f.contains(", i32 3)"), "{f}");
        // `join` asks the debug memory for the thread of the system.
        let asked = at("@perry.debug_join(");
        assert!(lines[asked].contains(" = call ptr @perry.debug_join(ptr %v"));
        assert!(lines[asked].ends_with(", i32 2)"), "{f}");
        let name = lines[asked].split(' ').next().expect("a value");
        let joined = format!(" = call i32 @pthread_join(ptr {name}, ptr null)");
        assert!(lines[asked + 1].ends_with(&joined), "{f}");
        // One thread reports, from its first word on, and the list of what
        // was never freed is read with the lock taken.
        for stop in [
            "stop_for",
            "stop_for_index",
            "stop_for_value",
            "stop_for_thread",
        ] {
            let start = format!("\ndefine internal void @perry.{stop}(");
            let body = ir.split(&start).nth(1).unwrap_or_else(|| panic!("{stop}"));
            let first = body.lines().nth(1).expect("a line").trim();
            assert_eq!(first, "call void @perry.begin_report()", "{stop}");
        }
        let leaks = ir
            .split("@perry.report_leaks() #0 {")
            .nth(1)
            .expect("the report");
        let leaks = leaks.split("\n}\n").next().expect("its end");
        let lock = leaks
            .find("call void @perry.take_lock()")
            .expect("the lock");
        assert!(
            lock < leaks.find("@perry.block_at(").expect("a block"),
            "{leaks}"
        );
        // A release build has none of this.
        let release = emit(&with_threads(), "x86_64-unknown-linux-gnu");
        assert!(!release.contains("perry.debug_"), "{release}");
    }

    #[test]
    fn a_thread_starts_in_a_function_the_system_can_call() {
        let ir = emit(&with_threads(), "x86_64-unknown-linux-gnu");
        // One for each function that threads start in, however often.
        let thunk = "\ndefine internal ptr @perry.thread.work(ptr %job) #0 {\n  \
                     call void @work(ptr %job)\n  ret ptr null\n}\n";
        assert_eq!(ir.matches(thunk).count(), 1, "{ir}");
        assert_eq!(defined(&ir), ["work", "f", "perry.thread.work"]);
        let f = ir.split("\ndefine ").nth(2).expect("the function");
        let lines: Vec<&str> = f.lines().map(str::trim).collect();
        // The place for the name of the thread is in the first block, where it
        // costs nothing in a loop.
        assert_eq!(
            lines[..4],
            [
                "void @f(ptr %p0) #0 {",
                "entry:",
                "%l0 = alloca ptr",
                "%l1 = alloca ptr"
            ]
        );
        assert_eq!(lines[4], "%thread = alloca ptr");
        assert_eq!(f.matches("alloca").count(), 3, "{f}");
        let at = |text: &str| {
            let found = lines.iter().position(|line| line.contains(text));
            found.unwrap_or_else(|| panic!("{text} in:\n{f}"))
        };
        let create = at("@pthread_create(");
        assert!(
            lines[create].ends_with(
                " = call i32 @pthread_create(ptr %thread, ptr null, ptr @perry.thread.work, ptr %v0)"
            ),
            "{f}"
        );
        // The program stops when the system starts no thread: one compare.
        assert_eq!(lines[create + 1], "%v2 = icmp eq i32 %v1, 0");
        assert!(
            lines[create + 2].starts_with("br i1 %v2, label %started"),
            "{f}"
        );
        assert_eq!(
            lines[create + 4..create + 6],
            ["call void @llvm.trap()", "unreachable"]
        );
        assert_eq!(lines[create + 7], "%v5 = load ptr, ptr %thread");
        assert_eq!(f.matches("@pthread_create(").count(), 2, "{f}");
        assert_eq!(f.matches("@llvm.trap()").count(), 2, "{f}");
        // What the thread returned is not looked at, nor whether it was one.
        let join = at("@pthread_join(");
        assert!(
            lines[join].ends_with(" = call i32 @pthread_join(ptr %v6, ptr null)"),
            "{f}"
        );
        assert_eq!(f.matches("@pthread_join(").count(), 1, "{f}");
        for declared in [
            "\ndeclare i32 @pthread_create(ptr, ptr, ptr, ptr) #1\n",
            "\ndeclare i32 @pthread_join(ptr, ptr) #1\n",
        ] {
            assert!(ir.contains(declared), "{ir}");
        }
        // Nothing else of the system's threads is named.
        assert_eq!(ir.matches("pthread_").count(), 5, "{ir}");
        let plain = emit(&module(true), "x86_64-unknown-linux-gnu");
        assert!(
            !plain.contains("%thread") && !plain.contains("perry.thread."),
            "{plain}"
        );
        assert_eq!(plain.matches("pthread_").count(), 2, "{plain}");
    }

    #[test]
    fn windows_has_threads_of_its_own() {
        for triple in ["x86_64-pc-windows-msvc", "aarch64-pc-windows-msvc"] {
            let ir = emit(&with_threads(), triple);
            let start =
                "call i32 @perry.start_thread(ptr %thread, ptr @perry.thread.work, ptr %v0)";
            assert!(ir.contains(start), "{ir}");
            assert_eq!(ir.matches("call i32 @perry.start_thread(").count(), 2);
            assert_eq!(ir.matches("call void @perry.join_thread(").count(), 1);
            // POSIX threads are declared for every system and called by none.
            assert!(!ir.contains("call i32 @pthread_"), "{ir}");
            for name in ["CreateThread", "WaitForSingleObject", "CloseHandle"] {
                assert_eq!(ir.matches(&format!(" @{name}(")).count(), 2, "{name}");
            }
            let plain = emit(&module(true), triple);
            assert!(!plain.contains("CreateThread"), "{plain}");
        }
        let linux = emit(&with_threads(), "x86_64-unknown-linux-gnu");
        assert!(!linux.contains("CreateThread"), "{linux}");
    }

    /// The lines of `f(at, x, y)` that does one atomic operation on the
    /// integer at an address, with the numbers of the values left out.
    fn atomic_lines(op: Atomic, scalar: Scalar) -> Vec<String> {
        let machine = scalar.machine();
        let local = |index| Value::Local(index, machine);
        let operands = match op {
            Atomic::Load => vec![],
            Atomic::CompareExchange => vec![local(1), local(2)],
            _ => vec![local(1)],
        };
        let at = Box::new(Value::Local(0, Machine::Ptr));
        let access = Value::Atomic(op, scalar, at, operands);
        let function = Function {
            symbol: "f".to_string(),
            is_exported: false,
            is_c_function: true,
            params: vec![Scalar::Arena, scalar, scalar],
            result: Some(scalar),
            locals: vec![Machine::Ptr, machine, machine],
            body: match op {
                Atomic::Store => vec![Stmt::Do(access), Stmt::Return(Some(local(1)))],
                _ => vec![Stmt::Return(Some(access))],
            },
        };
        let module = NativeModule {
            functions: vec![function],
            ..Default::default()
        };
        let ir = emit(&module, "x86_64-unknown-linux-gnu");
        let is_atomic = |line: &&str| line.contains("atomic") || line.contains("cmpxchg");
        let mut lines = ir.lines().skip_while(|line| !is_atomic(line));
        let mut shapes = Vec::new();
        for line in lines.by_ref().take(2) {
            let mut shape = String::new();
            for (index, part) in line.trim().split("%v").enumerate() {
                shape.push_str(if index == 0 { "" } else { "%v" });
                shape.push_str(part.trim_start_matches(|c: char| c.is_ascii_digit()));
            }
            shapes.push(shape);
        }
        assert!(!lines.any(|line| is_atomic(&line)), "{ir}");
        shapes
    }

    #[test]
    fn an_atomic_operation_is_one_instruction() {
        let integers = [
            Scalar::U8,
            Scalar::U16,
            Scalar::U32,
            Scalar::U64,
            Scalar::I8,
            Scalar::I16,
            Scalar::I32,
            Scalar::I64,
        ];
        for scalar in integers {
            let int = ty(scalar.machine());
            // The type of the plain accesses to an array of numbers.
            let end = format!("seq_cst, align {}, !tbaa !{NUMBERS}", scalar.size());
            let first = |op| atomic_lines(op, scalar).swap_remove(0);
            assert_eq!(
                first(Atomic::Load),
                format!("%v = load atomic {int}, ptr %v {end}")
            );
            assert_eq!(
                first(Atomic::Store),
                format!("store atomic {int} %v, ptr %v {end}")
            );
            for (op, name) in [
                (Atomic::Add, "add"),
                (Atomic::Sub, "sub"),
                (Atomic::And, "and"),
                (Atomic::Or, "or"),
                (Atomic::Xor, "xor"),
                (Atomic::Exchange, "xchg"),
            ] {
                assert_eq!(
                    atomic_lines(op, scalar),
                    [
                        format!("%v = atomicrmw {name} ptr %v, {int} %v {end}"),
                        format!("ret {int} %v"),
                    ]
                );
            }
            assert_eq!(
                atomic_lines(Atomic::CompareExchange, scalar),
                [
                    format!("%v = cmpxchg ptr %v, {int} %v, {int} %v seq_cst {end}"),
                    format!("%v = extractvalue {{ {int}, i1 }} %v, 0"),
                ]
            );
        }
    }
}

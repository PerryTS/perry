//! LLVM IR for native files: machine types only, and no call of the runtime.

use perry_hir::native_mode::ir::{
    Access, BinaryOp, Callee, Cast, Compare, FieldId, Function, Global, Intrinsic, JumpId, Machine,
    NativeModule, Scalar, Stmt, Value,
};
use std::fmt::Write;

#[path = "native_mode/debug.rs"]
mod debug;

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

/// A type in a signature: a boolean is a C `int`, so a caller need not know
/// how the target passes one bit.
fn signature_type(scalar: Scalar) -> &'static str {
    match scalar {
        Scalar::Bool => "i32",
        other => ty(other.machine()),
    }
}

/// A result type. A C caller expects a small integer to fill its register.
fn result_type(result: Option<Scalar>) -> String {
    let Some(scalar) = result else {
        return "void".to_string();
    };
    let extension = match scalar {
        Scalar::I8 | Scalar::I16 => "signext ",
        Scalar::U8 | Scalar::U16 => "zeroext ",
        _ => "",
    };
    format!("{extension}{}", signature_type(scalar))
}

/// The symbol of a native function. `prefix` names its file.
pub fn symbol(prefix: &str, function: &str) -> String {
    crate::symbol_names::function(prefix, function).replacen("perry_fn_", "perry_native_", 1)
}

/// Module metadata that tells the back end this is native code.
pub(crate) const MARKER: &str = "perry.native_mode";

/// The IR of the native files of a program.
pub fn emit(module: &NativeModule, triple: &str) -> String {
    let mut out = format!("target triple = \"{triple}\"\n\n");
    for (index, global) in module.globals.iter().enumerate() {
        let _ = writeln!(
            out,
            "@g{index} = internal unnamed_addr global {} {}",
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
    for function in &module.functions {
        let mut emitter = Emitter {
            module,
            has_jsconv,
            to_int32: false,
            hides_zero: false,
            has_arenas: false,
            out: String::new(),
            next: 0,
            block: "entry".to_string(),
            is_terminated: false,
        };
        emitter.function(function);
        to_int32 |= emitter.to_int32;
        hides_zero |= emitter.hides_zero;
        has_arenas |= emitter.has_arenas;
        out.push_str(&emitter.out);
    }
    if to_int32 {
        out.push_str(TO_INT32);
    }
    if hides_zero {
        out.push_str(MINUS_ZERO);
    }
    match &module.sites {
        Some(sites) => debug::emit(sites, &mut out),
        None if has_arenas => out.push_str(ARENAS),
        None => {}
    }
    out.push_str(DECLARATIONS);
    out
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

/// LLVM drops the declarations nothing uses. `null_pointer_is_valid` keeps an
/// access through `null` in the program, so it stops there as an access does;
/// otherwise LLVM would assume that it never happens. Without `calloc` LLVM
/// drops the zeros that the code after `new` overwrites, as it should.
const DECLARATIONS: &str = "
declare i32 @llvm.aarch64.fjcvtzs(double)
declare i32 @llvm.ctlz.i32(i32, i1)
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
attributes #0 = { nounwind null_pointer_is_valid \"no-builtin-calloc\" }
attributes #1 = { nounwind }
";

/// Up to LLVM 23.1.4, `0.0 / x * y` loses the NaN of `0 / 0` when `x` comes
/// from an integer. LLVM then has to know that the numerator is zero. Adding
/// `-0.0` changes no double, and LLVM does not know the value of this global,
/// so it cannot know the sum. Loops still vectorize. Remove this once Perry
/// requires an LLVM with the fix.
const MINUS_ZERO: &str = "
@minus_zero = internal externally_initialized global double -0.0
";

/// `ToInt32` for targets without an instruction for it. From 2^63 on, the low
/// 32 bits are the mantissa shifted left; NaN and the infinities give 0.
const TO_INT32: &str = "
define internal i32 @to_int32(double %x) #0 {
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
define internal ptr @new_arena(i64 %size) #0 {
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

define internal ptr @arena_allocate(ptr %arena, i64 %bytes, i64 %align) #0 {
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
  %added = call ptr @grow_arena(ptr %arena, i64 %bytes)
  ret ptr %added
}

define internal ptr @grow_arena(ptr %arena, i64 %bytes) #0 noinline cold {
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

define internal void @free_arena(ptr %arena) #0 {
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
    has_jsconv: bool,
    to_int32: bool,
    hides_zero: bool,
    has_arenas: bool,
    out: String,
    next: u32,
    /// The label of the block being written.
    block: String,
    is_terminated: bool,
}

impl Emitter<'_> {
    fn function(&mut self, function: &Function) {
        let params: Vec<String> = function
            .params
            .iter()
            .enumerate()
            .map(|(index, param)| match param.machine() {
                Machine::Array => format!("ptr %p{index}, i32 %p{index}.length"),
                _ => format!("{} %p{index}", signature_type(*param)),
            })
            .collect();
        let _ = writeln!(
            self.out,
            "\ndefine {} {} @{}({}) #0 {{\nentry:",
            if function.is_exported {
                "hidden"
            } else {
                "internal"
            },
            result_type(function.result),
            function.symbol,
            params.join(", ")
        );
        for (index, local) in function.locals.iter().enumerate() {
            self.line(&format!("%l{index} = alloca {}", ty(*local)));
        }
        for (index, param) in function.params.iter().enumerate() {
            let value = self.param(index, *param, function.locals[index]);
            self.line(&format!(
                "store {} {value}, ptr %l{index}",
                ty(function.locals[index])
            ));
        }
        self.stmts(&function.body);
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
        let from = signature_type(param);
        let op = match param {
            Scalar::Bool => "trunc",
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
                self.store(value.machine(), &text, &format!("@g{global}"), "");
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
                if value.machine() == Machine::I1 {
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
        match value {
            Value::Int(_, value) => value.to_string(),
            Value::Float(value) => double(*value),
            Value::Local(local, machine) => {
                self.set(&format!("load {}, ptr %l{local}", ty(*machine)))
            }
            Value::Global(global, machine) => self.load(*machine, &format!("@g{global}"), ""),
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
            Value::After(before, value) => {
                self.stmts(before);
                self.value(value)
            }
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

    fn call(&mut self, callee: Callee, args: &[Value]) -> String {
        let mut texts = Vec::new();
        for arg in args {
            let text = self.value(arg);
            texts.push(match arg.machine() {
                Machine::Array => {
                    let (first, length) = (self.part(&text, 0), self.part(&text, 1));
                    format!("ptr {first}, i32 {length}")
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
            Callee::Allocate => {
                let bytes = self.set(&format!("mul nuw i64 {}", texts.replace("i64 ", "")));
                return self.set(&format!("call noalias nonnull ptr @malloc(i64 {bytes})"));
            }
            Callee::AllocateZeros => {
                return self.set(&format!("call noalias nonnull ptr @calloc({texts})"));
            }
            Callee::NewArena => return self.set(&format!("call ptr @new_arena({texts})")),
            Callee::ArenaAllocate => {
                return self.set(&format!("call nonnull ptr @arena_allocate({texts})"));
            }
            Callee::CheckMemory => unreachable!("only a debug build checks memory"),
            Callee::Free | Callee::FreeArena | Callee::Move => {
                self.line(&match callee {
                    Callee::Free => format!("call void @free({texts})"),
                    Callee::FreeArena => format!("call void @free_arena({texts})"),
                    _ => format!("call void @llvm.memmove.p0.p0.i64({texts}, i1 false)"),
                });
                return String::new();
            }
        };
        let result = function.result;
        let call = format!(
            "call {} @{}({})",
            result_type(result),
            function.symbol,
            texts
        );
        match result {
            None => {
                self.line(&call);
                String::new()
            }
            Some(Scalar::Bool) => {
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
                return self.set(&format!("call i32 @to_int32(double {})", args[0]));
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
                let zero = self.set("load double, ptr @minus_zero, !invariant.load !0");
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

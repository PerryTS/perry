//! LLVM IR for native files: machine types only, and no call of the runtime.

use perry_hir::native_mode::ir::{
    BinaryOp, Callee, Cast, Compare, Function, Global, Intrinsic, JumpId, Machine, NativeModule,
    Scalar, Stmt, Value,
};
use std::fmt::Write;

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

/// The IR of a native file.
pub fn emit(module: &NativeModule, prefix: &str, triple: &str) -> String {
    let mut out = format!("target triple = \"{triple}\"\n\n");
    for (index, global) in module.globals.iter().enumerate() {
        let _ = writeln!(
            out,
            "@g{index} = internal unnamed_addr global {} {}",
            ty(global.ty.machine()),
            constant(global)
        );
    }
    let symbols: Vec<String> = module
        .functions
        .iter()
        .map(|function| symbol(prefix, &function.name))
        .collect();
    let _ = writeln!(out, "!{MARKER} = !{{!0}}\n!0 = !{{}}");
    let mut declared = std::collections::HashSet::new();
    for import in &module.imports {
        if !declared.insert(&import.symbol) {
            continue;
        }
        let params: Vec<&str> = import.params.iter().map(|ty| signature_type(*ty)).collect();
        let _ = writeln!(
            out,
            "declare hidden {} @{}({})",
            result_type(import.result),
            import.symbol,
            params.join(", ")
        );
    }
    let has_jsconv = triple.starts_with("arm64-apple") || triple.starts_with("aarch64-apple");
    let mut to_int32 = false;
    let mut hides_zero = false;
    for (function, symbol) in module.functions.iter().zip(&symbols) {
        let mut emitter = Emitter {
            module,
            symbols: &symbols,
            has_jsconv,
            to_int32: false,
            hides_zero: false,
            out: String::new(),
            next: 0,
            block: "entry".to_string(),
            is_terminated: false,
        };
        emitter.function(function, symbol);
        to_int32 |= emitter.to_int32;
        hides_zero |= emitter.hides_zero;
        out.push_str(&emitter.out);
    }
    if to_int32 {
        out.push_str(TO_INT32);
    }
    if hides_zero {
        out.push_str(MINUS_ZERO);
    }
    out.push_str(DECLARATIONS);
    out
}

/// LLVM drops the declarations nothing uses.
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
attributes #0 = { nounwind }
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

fn double(value: f64) -> String {
    format!("0x{:016X}", value.to_bits())
}

fn constant(global: &Global) -> String {
    match &global.start {
        Value::Int(_, value) => value.to_string(),
        Value::Float(value) => double(*value),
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
    symbols: &'a [String],
    has_jsconv: bool,
    to_int32: bool,
    hides_zero: bool,
    out: String,
    next: u32,
    /// The label of the block being written.
    block: String,
    is_terminated: bool,
}

impl Emitter<'_> {
    fn function(&mut self, function: &Function, symbol: &str) {
        let params: Vec<String> = function
            .params
            .iter()
            .enumerate()
            .map(|(index, param)| format!("{} %p{index}", signature_type(*param)))
            .collect();
        let _ = writeln!(
            self.out,
            "\ndefine {} {} @{symbol}({}) #0 {{\nentry:",
            if function.is_exported {
                "hidden"
            } else {
                "internal"
            },
            result_type(function.result),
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
                self.line(&format!(
                    "store {} {text}, ptr @g{global}",
                    ty(value.machine())
                ));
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
            Stmt::Require(test) => {
                let (yes, no) = (self.label("ok"), self.label("stop"));
                self.branch(test, &yes, &no);
                self.start(&no);
                self.line("call void @llvm.trap()");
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
            Value::Global(global, machine) => {
                self.set(&format!("load {}, ptr @g{global}", ty(*machine)))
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

    fn call(&mut self, callee: Callee, args: &[Value]) -> String {
        let mut texts = Vec::new();
        for arg in args {
            let text = self.value(arg);
            texts.push(match arg.machine() {
                Machine::I1 => format!("i32 {}", self.set(&format!("zext i1 {text} to i32"))),
                machine => format!("{} {text}", ty(machine)),
            });
        }
        let (symbol, result) = match callee {
            Callee::Function(index) => (
                &self.symbols[index as usize],
                self.module.functions[index as usize].result,
            ),
            Callee::Import(index) => {
                let import = &self.module.imports[index as usize];
                (&import.symbol, import.result)
            }
        };
        let call = format!(
            "call {} @{}({})",
            result_type(result),
            symbol,
            texts.join(", ")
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
    }
}

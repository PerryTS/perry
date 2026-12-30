//! What the memory package gives native code: arrays, arenas, addresses,
//! checked conversions, threads and checksums.

use anyhow::Result;

use super::body::Body;
use super::class::Member;
use super::expr::{Use, sum};
use super::ir::{self, Access, Atomic, BinaryOp as Op, Callee, Cast, Compare, Intrinsic, Machine};
use super::ir::{Problem, Scalar, Value};
use super::layout::array_of;
use super::number::{self, Kind, Order, Range, Typed};
use crate::lower_bail;
use crate::{BinaryOp, Expr};

/// Whole numbers that no other double rounds to.
const SAFE: Range = Range::new(-(number::EXACT - 1), number::EXACT - 1);

fn wide(value: i128) -> Value {
    Value::Int(Machine::I64, value)
}

fn call(callee: Callee, ty: Option<Machine>, args: Vec<Value>) -> Value {
    Value::Call(callee, ty, args)
}

fn element(first: Value, index: Value, size: u32) -> Value {
    Value::Element(Box::new(first), Box::new(index), size)
}

/// The largest constant that [`beside`] keeps apart.
const MAX_STEP: i64 = 1 << 20;

/// `from + by` or `from - by` as an index, exact in 64 bits. The constant is
/// the last step, after `from` got its 64 bits: this is how LLVM sees that
/// `a[i]` and `a[i + 1]` are neighbours and can load them together. In 32 bits
/// the sum could wrap for all it knows.
fn beside(op: Op, from: Typed, by: Typed) -> Value {
    let is_natural = from.range().is_some_and(|range| range.lo >= 0);
    Value::Binary {
        op,
        ty: Machine::I64,
        nuw: op == Op::Add && is_natural,
        nsw: true,
        left: Box::new(from.to(Machine::I64)),
        right: Box::new(by.to(Machine::I64)),
    }
}

fn data(array: Value) -> Value {
    Value::Data(Box::new(array))
}

fn length(array: Value) -> Value {
    Value::Length(Box::new(array))
}

fn select(test: Value, yes: Value, no: Value) -> Value {
    Value::Select(Box::new(test), Box::new(yes), Box::new(no))
}

fn smaller(a: Value, b: Value) -> Value {
    select(number::compare(Compare::SLt, a.clone(), b.clone()), a, b)
}

fn at_least_zero(a: Value) -> Value {
    select(
        number::compare(Compare::SGt, a.clone(), wide(0)),
        a,
        wide(0),
    )
}

/// The array and the index of `array[index]`.
fn read_parts(expr: &Expr) -> Option<(&Expr, &Expr)> {
    match expr {
        Expr::IndexGet { object, index, .. } | Expr::IndexUpdate { object, index, .. } => {
            Some((object, index))
        }
        Expr::Uint8ArrayGet { array, index, .. } => Some((array, index)),
        Expr::BufferIndexGet { buffer, index, .. } => Some((buffer, index)),
        _ => None,
    }
}

/// The parts of `array[index] = value`.
fn write_parts(expr: &Expr) -> Option<(&Expr, &Expr, &Expr)> {
    match expr {
        Expr::IndexSet {
            object,
            index,
            value,
            ..
        } => Some((object, index, value)),
        Expr::Uint8ArraySet {
            array,
            index,
            value,
            ..
        } => Some((array, index, value)),
        Expr::BufferIndexSet {
            buffer,
            index,
            value,
            ..
        } => Some((buffer, index, value)),
        Expr::PutValueSet {
            target, key, value, ..
        } if !matches!(**key, Expr::String(_)) => Some((target, key, value)),
        _ => None,
    }
}

/// The name and the arguments of `Atomics.name(...)`.
pub(super) fn atomic_parts(expr: &Expr) -> Option<(&str, &[Expr])> {
    let Expr::Call { callee, args, .. } = expr else {
        return None;
    };
    let Expr::PropertyGet {
        object, property, ..
    } = &**callee
    else {
        return None;
    };
    match &**object {
        Expr::PropertyGet {
            object,
            property: of,
            ..
        } if of == "Atomics" && matches!(**object, Expr::GlobalGet(_)) => Some((property, args)),
        _ => None,
    }
}

/// `ToIntegerOrInfinity`: without a fraction, `0` for NaN and never `-0`.
fn integer_or_infinity(value: Value) -> Value {
    let cut = Value::Intrinsic(Intrinsic::Trunc, Machine::F64, vec![value.clone()]);
    let cut = number::binary(Op::FAdd, cut, Value::Float(0.0));
    let is_nan = number::compare(Compare::FNe, value.clone(), value);
    select(is_nan, Value::Float(0.0), cut)
}

/// A number as an element of an array holds it: a typed array keeps the low
/// bits of an integer.
fn stored(value: Typed, ty: Scalar) -> Value {
    match ty {
        Scalar::F32 | Scalar::F64 => value.trusted(ty),
        Scalar::U64 | Scalar::I64 => value.to(Machine::I64),
        _ => number::resize(value.int32().0, ty.machine(), false),
    }
}

impl Body<'_> {
    /// Gives back what `new`, `alloc` or `arena` returned.
    pub(super) fn release(&self, memory: Typed) -> Value {
        let callee = match memory.kind {
            Kind::Memory(Scalar::Arena) => Callee::FreeArena,
            _ => Callee::Free,
        };
        call(callee, None, self.with_site(vec![memory.address()]))
    }

    /// Zeroed memory for `count` elements.
    pub(super) fn allocation(&self, count: Value, size: u32) -> Value {
        let args = self.with_site(vec![count, wide(size as i128)]);
        call(Callee::AllocateZeros, Some(Machine::Ptr), args)
    }

    /// The number type or the class an argument names.
    fn type_argument(&self, expr: &Expr) -> Option<Scalar> {
        match expr {
            Expr::ClassRef(name) | Expr::ExternFuncRef { name, .. } => {
                self.file.types.get(name).copied()
            }
            _ => None,
        }
    }

    pub(super) fn allocated_type(&self, args: &[Expr]) -> Option<Scalar> {
        array_of(self.type_argument(args.first()?)?)
    }

    /// The type a function of the memory package returns.
    pub(super) fn built_in_type(&self, callee: &Expr, args: &[Expr]) -> Option<Scalar> {
        let Expr::ExternFuncRef { name, .. } = callee else {
            return None;
        };
        match self.file.memory_functions.get(name).map(String::as_str) {
            Some("alloc") => self.allocated_type(args),
            Some("arena") => Some(Scalar::Arena),
            Some("thread") => Some(Scalar::Thread),
            Some("addressOf") => Some(Scalar::U64),
            Some("crc32c") => Some(Scalar::U32),
            Some("fromAddress") => match self.type_argument(args.first()?)? {
                class @ Scalar::Pointer(_) => Some(class),
                number => array_of(number),
            },
            _ => self.type_argument(callee),
        }
    }

    /// The type of `array[index]`, read or written.
    pub(super) fn element_type(&self, expr: &Expr) -> Option<Scalar> {
        let array = match (read_parts(expr), write_parts(expr), atomic_parts(expr)) {
            (Some((array, _)), _, _) => array,
            (_, Some((array, _, _)), _) => array,
            // `Atomics.store` gives its argument: any number, or a bigint.
            (_, _, Some((name, [array, ..]))) => {
                return match self.type_of(array)? {
                    Scalar::Numbers(ty @ (Scalar::U64 | Scalar::I64)) => Some(*ty),
                    Scalar::Numbers(ty) if name != "store" => Some(*ty),
                    _ => None,
                };
            }
            _ => return None,
        };
        match self.type_of(array)? {
            Scalar::Numbers(ty) => Some(*ty),
            Scalar::Structs(class) => Some(Scalar::Pointer(class)),
            _ => None,
        }
    }

    /// A call of the memory package that has a value.
    pub(super) fn built_in(&mut self, callee: &Expr, args: &[Expr]) -> Result<Option<Typed>> {
        let Expr::ExternFuncRef { name, .. } = callee else {
            return Ok(None);
        };
        let function = self.file.memory_functions.get(name).map(String::as_str);
        Ok(Some(match (function, args) {
            (Some("alloc"), _) => self.allocate(None, args)?,
            (Some("arena"), [size]) => {
                let size = self.typed(size, Scalar::U32)?;
                let size = number::resize(size, Machine::I64, false);
                Typed {
                    value: call(
                        Callee::NewArena,
                        Some(Machine::Ptr),
                        self.with_site(vec![size]),
                    ),
                    kind: Kind::Memory(Scalar::Arena),
                }
            }
            (Some("thread"), [run, job]) => self.start_thread(run, job)?,
            (Some("addressOf"), [memory]) => self.address_of(memory)?,
            (Some("crc32c"), [crc, bytes, from, to]) => self.crc32c(crc, bytes, from, to)?,
            (Some("fromAddress"), [ty, rest @ ..]) => self.lower_from_address(ty, rest)?,
            (None, [value]) => match self.type_argument(callee) {
                // Only numbers can be the elements of an array of numbers.
                Some(ty) if matches!(array_of(ty), Some(Scalar::Numbers(_))) => {
                    self.convert(value, ty)?
                }
                _ => return Ok(None),
            },
            (Some("free" | "join") | None, _) => return Ok(None),
            _ => lower_bail!(self.span(), "`{name}` does not take these arguments"),
        }))
    }

    /// `crc32c(crc, bytes, from, to)`. A debug build checks that the range is
    /// one of the array, once and not byte by byte.
    fn crc32c(&mut self, crc: &Expr, bytes: &Expr, from: &Expr, to: &Expr) -> Result<Typed> {
        self.program.has_crc32c.set(true);
        let crc = self.typed(crc, Scalar::U32)?;
        let array = self.expr(bytes, Use::Exact)?;
        if array.kind != Kind::Memory(Scalar::Numbers(&Scalar::U8)) {
            lower_bail!(
                self.span(),
                "`crc32c` takes a `Uint8Array`, not {}",
                self.name(array.kind)
            );
        }
        let long = |value: Value| number::resize(value, Machine::I64, false);
        let from = self.typed(from, Scalar::U32)?;
        let to = self.typed(to, Scalar::U32)?;
        let result = Range::new(0, u32::MAX as i128);
        if !self.is_debug() {
            let args = vec![crc, data(array.value), long(from), long(to)];
            let crc = call(Callee::Crc32c, Some(Machine::I32), args);
            return Ok(Typed::int(crc, result));
        }
        let mut out = Vec::new();
        let u32 = |value: Value| Typed::int(value, result);
        let crc = self.keep(u32(crc), &mut out).value;
        let array = self.keep(array, &mut out).value;
        let from = long(self.keep(u32(from), &mut out).value);
        let to = long(self.keep(u32(to), &mut out).value);
        let count = long(length(array.clone()));
        let double = |value: Value| Typed::int(value, Range::EXACT).into_double();
        let is_inside = number::compare(Compare::SLe, to.clone(), count.clone());
        let problem = Problem::Index(double(to.clone()), double(count));
        self.require(is_inside, problem, &mut out);
        let bytes = number::binary(Op::Sub, to.clone(), from.clone());
        let is_forward = number::compare(Compare::SLe, from.clone(), to.clone());
        let problem = Problem::Fits(double(bytes.clone()), Scalar::U32);
        self.require(is_forward, problem, &mut out);
        // Checked as the bytes of the range, which then starts at 0.
        let first = self.memory(element(data(array), from, 1), bytes.clone());
        let args = vec![crc, first, wide(0), bytes];
        let crc = call(Callee::Crc32c, Some(Machine::I32), args);
        Ok(Self::after(out, u32(crc)))
    }

    /// `thread(run, job)`: a new thread that calls `run(job)`. The program
    /// stops if the system starts no thread.
    fn start_thread(&mut self, run: &Expr, job: &Expr) -> Result<Typed> {
        let target = match (self.callee(run), run) {
            (Some(target), _) => target,
            (None, Expr::ExternFuncRef { name, .. }) => lower_bail!(
                self.span(),
                "`{name}` is not a function of a native file, so no thread can start in it"
            ),
            (None, _) => lower_bail!(
                self.span(),
                "`thread` takes the name of a function that a native file declares at its \
                 top level"
            ),
        };
        let (Callee::Function(function), [Scalar::Pointer(class)], None) =
            (target.0, target.1.params.as_slice(), target.1.result)
        else {
            lower_bail!(
                self.span(),
                "a thread starts in a function that takes one object of a native class and \
                 returns nothing, such as `function run(job: Job): void`"
            );
        };
        let job = self.typed(job, Scalar::Pointer(*class))?;
        self.program.has_threads.set(true);
        let args = self.with_site(vec![job]);
        Ok(Typed {
            value: call(Callee::StartThread(function), Some(Machine::Ptr), args),
            kind: Kind::Memory(Scalar::Thread),
        })
    }

    /// `join(thread)`: waits until the thread has returned.
    pub(super) fn join(&mut self, args: &[Expr]) -> Result<(Value, Option<Scalar>)> {
        let [thread] = args else {
            lower_bail!(self.span(), "`join` takes one thread");
        };
        let thread = self.expr(thread, Use::Exact)?;
        if thread.kind != Kind::Memory(Scalar::Thread) {
            lower_bail!(
                self.span(),
                "`join` takes a thread, not a {}",
                self.name(thread.kind)
            );
        }
        self.program.has_threads.set(true);
        let args = self.with_site(vec![thread.value]);
        Ok((call(Callee::JoinThread, None, args), None))
    }

    /// `alloc(type, length)`, or `arena.alloc(type, length)`.
    fn allocate(&mut self, arena: Option<Typed>, args: &[Expr]) -> Result<Typed> {
        let (Some(array), [_, count]) = (self.allocated_type(args), args) else {
            lower_bail!(
                self.span(),
                "`alloc` takes a number type such as `u32` or a class, and a length"
            );
        };
        let mut before = Vec::new();
        let arena = arena.map(|arena| self.keep(arena, &mut before));
        let count = self.typed(count, Scalar::U32)?;
        let count = self.keep(Self::from_memory(count, Scalar::U32), &mut before);
        let program = self.program;
        let mut constructor = None;
        let (size, align) = match array {
            Scalar::Numbers(ty) => (ty.size(), ty.align()),
            Scalar::Structs(class) => {
                let layout = &program.structs[class as usize];
                let target = program.member(class, Member::Constructor, "constructor");
                let (target, signature) = target.expect("every class has a constructor");
                if signature.params.len() != 1 {
                    lower_bail!(
                        self.span(),
                        "`alloc` creates each `{}` without arguments, but its constructor \
                         takes some",
                        layout.name
                    );
                }
                if !program.starts_as_zeros[class as usize] {
                    constructor = Some(*target);
                }
                (layout.size, layout.align)
            }
            _ => unreachable!("an array holds numbers or structs"),
        };
        let long = count.clone().to(Machine::I64);
        let size_value = wide(size as i128);
        let address = match arena {
            Some(arena) => {
                let bytes = number::binary(Op::Mul, long.clone(), size_value);
                let args = self.with_site(vec![arena.value, bytes, wide(align as i128)]);
                call(Callee::ArenaAllocate, Some(Machine::Ptr), args)
            }
            None if constructor.is_some() && !self.is_debug() => {
                let args = vec![long.clone(), size_value];
                call(Callee::Allocate, Some(Machine::Ptr), args)
            }
            None => self.allocation(long.clone(), size),
        };
        let address = self.keep_address(address, &mut before);
        if let Some(constructor) = constructor {
            let first = address.clone();
            self.count(wide(0), long, &mut before, |index| {
                ir::Stmt::Do(call(constructor, None, vec![element(first, index, size)]))
            });
        }
        let value = Value::Array(Box::new(address), Box::new(count.value));
        let kind = Kind::Memory(array);
        Ok(Self::after(before, Typed { value, kind }))
    }

    fn keep_address(&mut self, value: Value, out: &mut Vec<ir::Stmt>) -> Value {
        let kind = Kind::Object(None);
        self.keep(Typed { value, kind }, out).value
    }

    fn keep_wide(&mut self, value: Value, out: &mut Vec<ir::Stmt>) -> Value {
        self.keep(Typed::int(value, Range::EXACT), out).value
    }

    /// From here on other types can name the memory of these objects.
    fn mark_addressed(&self, ty: Scalar) {
        if let Scalar::Pointer(class) | Scalar::Structs(class) = ty {
            self.program.addressed.borrow_mut().insert(class);
        }
    }

    fn address_of(&mut self, memory: &Expr) -> Result<Typed> {
        let memory = self.expr(memory, Use::Exact)?;
        match memory.kind {
            Kind::Object(Some(class)) => self.mark_addressed(Scalar::Pointer(class)),
            Kind::Memory(ty @ (Scalar::Numbers(_) | Scalar::Structs(_))) => self.mark_addressed(ty),
            kind => lower_bail!(self.span(), "a {} has no address", self.name(kind)),
        }
        let address = Value::Cast(Cast::PtrToInt, Machine::I64, Box::new(memory.address()));
        // No system gives a program the upper half of the addresses.
        Ok(Typed::big(address, Range::new(0, Range::I64.hi)))
    }

    fn lower_from_address(&mut self, ty: &Expr, args: &[Expr]) -> Result<Typed> {
        let Some(ty) = self.type_argument(ty) else {
            lower_bail!(
                self.span(),
                "`fromAddress` takes a class or a number type such as `u32`"
            );
        };
        let address = |body: &mut Self, at: &Expr| -> Result<Value> {
            let at = body.big(at, Use::Low64)?.to(Machine::I64);
            Ok(Value::Cast(Cast::IntToPtr, Machine::Ptr, Box::new(at)))
        };
        match (ty, array_of(ty), args) {
            (Scalar::Pointer(class), _, [at]) => {
                self.mark_addressed(ty);
                Ok(Typed {
                    value: address(self, at)?,
                    kind: Kind::Object(Some(class)),
                })
            }
            (_, Some(array @ Scalar::Numbers(_)), [at, count]) => {
                let at = address(self, at)?;
                let count = self.typed(count, Scalar::U32)?;
                Ok(Typed {
                    value: Value::Array(Box::new(at), Box::new(count)),
                    kind: Kind::Memory(array),
                })
            }
            _ => lower_bail!(
                self.span(),
                "`fromAddress` takes a class and an address, or a number type, an address \
                 and a length"
            ),
        }
    }

    /// `u32(value)` and the like, which stop the program when the value does
    /// not fit.
    fn convert(&mut self, value: &Expr, ty: Scalar) -> Result<Typed> {
        let value = self.expr(value, Use::Exact)?;
        let mut before = Vec::new();
        let is_wide = matches!(ty, Scalar::U64 | Scalar::I64);
        let Some((lo, hi)) = ty.range() else {
            if !matches!(value.kind, Kind::Int(_) | Kind::Float) {
                lower_bail!(self.span(), "this conversion takes a number");
            }
            if matches!(value.kind, Kind::Int(_)) && ty == Scalar::F64 {
                return Ok(value);
            }
            let value = Typed::float(Self::from_memory(value.trusted(ty), ty).value);
            let value = self.keep(value, &mut before);
            let size = Value::Intrinsic(Intrinsic::Abs, Machine::F64, vec![value.value.clone()]);
            let largest = Value::Float(f64::MAX);
            let is_finite = number::compare(Compare::FLe, size, largest);
            let problem = Problem::Fits(value.value.clone(), ty);
            self.require(is_finite, problem, &mut before);
            return Ok(Self::after(before, value));
        };
        let mut allowed = Range::new(lo, hi);
        let value = self.keep(value, &mut before);
        let result = match value.kind {
            Kind::Int(range) | Kind::Big(range) => {
                if is_wide && matches!(value.kind, Kind::Int(_)) {
                    allowed = allowed.meet(SAFE);
                }
                let problem = || Problem::Fits(value.clone().into_double(), ty);
                let literal = |limit: i128| match value.kind {
                    Kind::Big(_) => Typed::big_literal(limit),
                    _ => Typed::whole(limit),
                };
                if range.lo < allowed.lo {
                    let test = number::ordered(Order::Ge, value.clone(), literal(allowed.lo));
                    self.require(test, problem(), &mut before);
                }
                if range.hi > allowed.hi {
                    let test = number::ordered(Order::Le, value.clone(), literal(allowed.hi));
                    self.require(test, problem(), &mut before);
                }
                let known = match range.lo > allowed.hi || range.hi < allowed.lo {
                    true => allowed,
                    false => range.meet(allowed),
                };
                let value = value.to(known.machine());
                match is_wide {
                    true => Typed::big(value, known),
                    false => Typed::int(value, known),
                }
            }
            Kind::Float => {
                if is_wide {
                    allowed = allowed.meet(SAFE);
                }
                let limit = |limit: i128| Value::Float(limit as f64);
                let number = || value.value.clone();
                let whole = Value::Intrinsic(Intrinsic::Trunc, Machine::F64, vec![number()]);
                let fits = [
                    number::compare(Compare::FLe, number(), limit(allowed.hi)),
                    number::compare(Compare::FEq, number(), whole),
                ]
                .into_iter()
                .fold(
                    number::compare(Compare::FGe, number(), limit(allowed.lo)),
                    |all, test| number::binary(Op::And, all, test),
                );
                self.require(fits, Problem::Fits(value.value.clone(), ty), &mut before);
                let kind = match is_wide {
                    true => Kind::Big(allowed),
                    false => Kind::Int(allowed),
                };
                Typed {
                    value: value.into_kind(kind),
                    kind,
                }
            }
            kind => lower_bail!(
                self.span(),
                "this conversion takes a number or a bigint, not a {}",
                self.name(kind)
            ),
        };
        Ok(Self::after(before, result))
    }

    /// An index as a 64-bit integer, trusted to be inside the array.
    fn index(&mut self, index: &Expr) -> Result<Value> {
        let usage = Use::Trusted(Range::U32);
        let index = match index {
            Expr::Binary {
                op: op @ (BinaryOp::Add | BinaryOp::Sub),
                left,
                right,
                byte_offset,
            } if matches!(**right, Expr::Integer(0..=MAX_STEP)) && !self.is_big(left) => {
                self.at = *byte_offset;
                let op = match op {
                    BinaryOp::Add => Op::Add,
                    _ => Op::Sub,
                };
                let (from, by) = self.parts_of_a_sum(op, left, right, usage)?;
                match from.kind {
                    Kind::Int(range) if range.is_in(SAFE) => return Ok(beside(op, from, by)),
                    _ => sum(op, from, by, usage),
                }
            }
            _ => self.expr(index, usage)?,
        };
        match index.kind {
            Kind::Int(_) | Kind::Big(_) => Ok(index.to(Machine::I64)),
            Kind::Float => Ok(index.into_kind(Kind::Int(Range::new(-1, number::EXACT)))),
            kind => lower_bail!(self.span(), "a {} is not an index", self.name(kind)),
        }
    }

    /// The array of `array[index]`, its type and the address of the element.
    fn element(&mut self, array: &Expr, index: &Expr) -> Result<(Scalar, Value)> {
        let at = self.at;
        let array = self.expr(array, Use::Exact)?;
        let ty = match array.kind {
            Kind::Memory(ty @ (Scalar::Numbers(_) | Scalar::Structs(_))) => ty,
            kind => lower_bail!(self.span(), "a {} has no elements", self.name(kind)),
        };
        let size = match ty {
            Scalar::Structs(class) => self.program.structs[class as usize].size,
            Scalar::Numbers(ty) => ty.size(),
            _ => unreachable!("checked above"),
        };
        if self.is_debug() {
            let mut before = Vec::new();
            let array = self.keep(array, &mut before).value;
            let index = self.checked_index(index, length(array.clone()), &mut before)?;
            self.at = at;
            let address = self.memory(element(data(array), index, size), wide(size as i128));
            return Ok((ty, Value::After(before, Box::new(address))));
        }
        let index = self.index(index)?;
        self.at = at;
        Ok((ty, element(data(array.value), index, size)))
    }

    /// The same for an array of numbers, which can be changed.
    fn number_element(&mut self, array: &Expr, index: &Expr) -> Result<(Scalar, Value)> {
        match self.element(array, index)? {
            (Scalar::Numbers(ty), address) => Ok((*ty, address)),
            _ => lower_bail!(
                self.span(),
                "structs stay in place in their array; change their fields"
            ),
        }
    }

    fn load_number(address: Value, ty: Scalar) -> Typed {
        let value = Value::Load(Box::new(address), Access::Number(ty), ty.machine());
        Self::from_memory(value, ty)
    }

    pub(super) fn read_element(&mut self, expr: &Expr) -> Result<Option<Typed>> {
        let Some((array, index)) = read_parts(expr) else {
            return Ok(None);
        };
        if let Expr::IndexGet { byte_offset, .. } = expr {
            self.at = *byte_offset;
        }
        Ok(Some(match self.element(array, index)? {
            (Scalar::Numbers(ty), address) => Self::load_number(address, *ty),
            (Scalar::Structs(class), value) => Typed {
                value,
                kind: Kind::Object(Some(class)),
            },
            _ => unreachable!("an array holds numbers or structs"),
        }))
    }

    /// `array[index] = value`; false when `expr` is something else.
    pub(super) fn write_element(
        &mut self,
        expr: &Expr,
        needs_value: bool,
        out: &mut Vec<ir::Stmt>,
    ) -> Result<Option<Typed>> {
        let Some((array, index, value)) = write_parts(expr) else {
            return Ok(None);
        };
        if let Expr::IndexSet { byte_offset, .. } | Expr::PutValueSet { byte_offset, .. } = expr {
            self.at = *byte_offset;
        }
        let (ty, address) = self.number_element(array, index)?;
        if needs_value {
            let address = self.keep_address(address, out);
            let value = self.element_operand(value, ty, Use::Exact)?;
            let value = self.keep(value, out);
            let element = stored(value.clone(), ty);
            out.push(ir::Stmt::Store(address, Access::Number(ty), element));
            return Ok(Some(value));
        }
        let value = self.element_value(value, ty)?;
        let nothing = Typed::whole(0);
        out.push(ir::Stmt::Store(address, Access::Number(ty), value));
        Ok(Some(nothing))
    }

    fn element_operand(&mut self, value: &Expr, ty: Scalar, usage: Use) -> Result<Typed> {
        match ty {
            Scalar::U64 | Scalar::I64 => self.big(value, usage),
            _ => self.number(value, usage),
        }
    }

    fn element_value(&mut self, value: &Expr, ty: Scalar) -> Result<Value> {
        let usage = match ty {
            Scalar::F32 | Scalar::F64 => Use::Exact,
            Scalar::U64 | Scalar::I64 => Use::Low64,
            _ => Use::Int32,
        };
        Ok(stored(self.element_operand(value, ty, usage)?, ty))
    }

    /// `Atomics.add(array, index, value)` and the like; `None` when `expr` is
    /// something else. The index and the values are those of a plain access.
    pub(super) fn atomic(
        &mut self,
        expr: &Expr,
        needs_value: bool,
        out: &mut Vec<ir::Stmt>,
    ) -> Result<Option<Typed>> {
        let Some((name, args)) = atomic_parts(expr) else {
            return Ok(None);
        };
        if let Expr::Call { byte_offset, .. } = expr {
            self.at = *byte_offset;
        }
        let (op, count) = match name {
            "load" => (Atomic::Load, 2),
            "store" => (Atomic::Store, 3),
            "add" => (Atomic::Add, 3),
            "sub" => (Atomic::Sub, 3),
            "and" => (Atomic::And, 3),
            "or" => (Atomic::Or, 3),
            "xor" => (Atomic::Xor, 3),
            "exchange" => (Atomic::Exchange, 3),
            "compareExchange" => (Atomic::CompareExchange, 4),
            _ => lower_bail!(self.span(), "`Atomics.{name}` is not yet in native files"),
        };
        let ([array, index, values @ ..], true) = (args, args.len() == count) else {
            lower_bail!(
                self.span(),
                "`Atomics.{name}` takes {count} arguments, not {}",
                args.len()
            );
        };
        let (ty, address) = match self.element(array, index)? {
            (Scalar::Numbers(ty), address) if ty.range().is_some() => (*ty, address),
            (ty, _) => lower_bail!(
                self.span(),
                "`Atomics.{name}` works on an array of integers such as `Uint32Array`, not on {}",
                self.name(Kind::Memory(ty))
            ),
        };
        let access = |address: Value, operands| Value::Atomic(op, ty, Box::new(address), operands);
        if op == Atomic::Store && needs_value {
            let address = self.keep_address(address, out);
            let value = self.element_operand(&values[0], ty, Use::Exact)?;
            let value = self.keep(value, out);
            let element = stored(value.clone(), ty);
            out.push(ir::Stmt::Do(access(address, vec![element])));
            return Ok(Some(match value.kind {
                Kind::Float => Typed::float(integer_or_infinity(value.value)),
                _ => value,
            }));
        }
        let mut operands = Vec::new();
        for value in values {
            operands.push(self.element_value(value, ty)?);
        }
        let value = access(address, operands);
        if needs_value {
            return Ok(Some(Self::from_memory(value, ty)));
        }
        out.push(ir::Stmt::Do(value));
        Ok(Some(Typed::whole(0)))
    }

    /// `array[index]++` and the like.
    pub(super) fn update_element(
        &mut self,
        expr: &Expr,
        needs_value: bool,
        out: &mut Vec<ir::Stmt>,
    ) -> Result<Typed> {
        let Expr::IndexUpdate {
            object,
            index,
            op,
            prefix,
            byte_offset,
            ..
        } = expr
        else {
            lower_bail!(self.span(), "native code cannot do this yet");
        };
        self.at = *byte_offset;
        let (ty, address) = self.number_element(object, index)?;
        let address = self.keep_address(address, out);
        let mut old = Self::load_number(address.clone(), ty);
        if needs_value {
            old = self.keep(old, out);
        }
        let by = if *op == BinaryOp::Add { 1 } else { -1 };
        // Only the low bits of a bigint are stored; its value has all of them.
        let wraps = matches!(old.kind, Kind::Big(_)) && !(needs_value && *prefix);
        let new = self.stepped(old.clone(), by, wraps.then_some(ty), false)?;
        let element = stored(new.clone(), ty);
        out.push(ir::Stmt::Store(address, Access::Number(ty), element));
        Ok(if *prefix { new } else { old })
    }

    pub(super) fn read_memory_property(
        &mut self,
        memory: Typed,
        ty: Scalar,
        name: &str,
    ) -> Result<Typed> {
        match (ty, name) {
            (Scalar::Arena, "size") => {
                let arena = self.memory(memory.value, wide(1));
                let load = Value::Load(Box::new(arena), Access::ArenaSize, Machine::I32);
                Ok(Typed::int(load, Range::U32))
            }
            (Scalar::Numbers(_) | Scalar::Structs(_), "length") => {
                Ok(Typed::int(length(memory.value), Range::U32))
            }
            (Scalar::Numbers(ty), "byteLength") => {
                let size = ty.size() as i128;
                let count = number::resize(length(memory.value), Machine::I64, false);
                let bytes = number::binary(Op::Mul, count, wide(size));
                Ok(Typed::int(bytes, Range::new(0, (Range::U32.hi + 1) * size)))
            }
            _ => lower_bail!(
                self.span(),
                "{} has no property `{name}` in native code",
                self.name(memory.kind)
            ),
        }
    }

    pub(super) fn call_memory_method(
        &mut self,
        memory: Typed,
        ty: Scalar,
        name: &str,
        args: &[Expr],
    ) -> Result<(Value, Option<Scalar>)> {
        let number = match ty {
            Scalar::Arena if name == "alloc" => {
                let array = self.allocate(Some(memory), args)?;
                let Kind::Memory(ty) = array.kind else {
                    unreachable!("`alloc` gives an array")
                };
                return Ok((array.value, Some(ty)));
            }
            Scalar::Numbers(number) => *number,
            _ => return self.no_memory_method(memory.kind, name),
        };
        let kind = memory.kind;
        let mut out = Vec::new();
        let array = self.keep(memory, &mut out);
        let first = data(array.value.clone());
        let count = number::resize(length(array.value.clone()), Machine::I64, false);
        let size = number.size();
        let mut result = array.value;
        match (name, args) {
            ("subarray", [] | [_] | [_, _]) => {
                let from = self.relative(args.first(), wide(0), &count, &mut out)?;
                let to = self.relative(args.get(1), count.clone(), &count, &mut out)?;
                let between = number::binary(Op::Sub, to, from.clone());
                let between = number::resize(at_least_zero(between), Machine::I32, false);
                result = Value::Array(Box::new(element(first, from, size)), Box::new(between));
            }
            ("fill", [value, range @ ..]) if range.len() <= 2 => {
                let value = self.element_value(value, number)?;
                let value = match value {
                    Value::Int(..) | Value::Float(_) => value,
                    value => {
                        let slot = self.temp(number.machine());
                        out.push(ir::Stmt::Set(slot, value));
                        Value::Local(slot, number.machine())
                    }
                };
                let from = self.relative(range.first(), wide(0), &count, &mut out)?;
                let to = self.relative(range.get(1), count.clone(), &count, &mut out)?;
                let first = self.all(first, &count, size);
                self.count(from, to, &mut out, |index| {
                    let address = element(first, index, size);
                    ir::Stmt::Store(address, Access::Number(number), value)
                });
            }
            ("set", [source, offset @ ..]) if offset.len() <= 1 => {
                let source = self.expr(source, Use::Exact)?;
                if source.kind != kind {
                    lower_bail!(
                        self.span(),
                        "`set` copies from an array of the same type in native code, not from {}",
                        self.name(source.kind)
                    );
                }
                let source = self.keep(source, &mut out);
                let room = count;
                let count = length(source.value.clone());
                let count = number::resize(count, Machine::I64, false);
                let offset = match offset.first() {
                    Some(offset) => self.index(offset)?,
                    None => wide(0),
                };
                let (first, offset) = match self.is_debug() {
                    true => {
                        let offset = self.keep_wide(offset, &mut out);
                        let end = number::binary(Op::Add, offset.clone(), count.clone());
                        let double = |value: Value| Typed::int(value, Range::EXACT).into_double();
                        let problem = Problem::Index(double(end.clone()), double(room.clone()));
                        let fits = number::compare(Compare::SLe, end, room.clone());
                        self.require(fits, problem, &mut out);
                        (self.all(first, &room, size), offset)
                    }
                    false => (first, offset),
                };
                let data = self.all(data(source.value), &count, size);
                let bytes = number::binary(Op::Mul, count, wide(size as i128));
                let to = element(first, offset, size);
                let args = vec![to, data, bytes];
                out.push(ir::Stmt::Do(call(Callee::Move, None, args)));
                return Ok((
                    Value::After(out, Box::new(Value::Int(Machine::I1, 0))),
                    None,
                ));
            }
            ("copyWithin", [to, from, end @ ..]) if end.len() <= 1 => {
                let to = self.relative(Some(to), wide(0), &count, &mut out)?;
                let from = self.relative(Some(from), wide(0), &count, &mut out)?;
                let end = self.relative(end.first(), count.clone(), &count, &mut out)?;
                let room_of = count.clone();
                let room = number::binary(Op::Sub, count, to.clone());
                let moved = number::binary(Op::Sub, end, from.clone());
                let moved = at_least_zero(smaller(moved, room));
                let bytes = number::binary(Op::Mul, moved, wide(size as i128));
                let first = self.all(first, &room_of, size);
                let args = vec![
                    element(first.clone(), to, size),
                    element(first, from, size),
                    bytes,
                ];
                out.push(ir::Stmt::Do(call(Callee::Move, None, args)));
            }
            _ => return self.no_memory_method(kind, name),
        }
        Ok((Value::After(out, Box::new(result)), Some(ty)))
    }

    /// A call of a C function. C gets the address of the first element of an
    /// array and the address of an object. A debug build first checks the
    /// memory of each one whose type has no `null`: it is there and was not
    /// freed. What C does with it is not checked.
    pub(super) fn call_external(
        &mut self,
        index: u32,
        signature: &super::body::Signature,
        args: &[Expr],
    ) -> Result<(Value, Option<Scalar>)> {
        let program = self.program;
        let nullable = &program.externals[index as usize].1;
        let mut out = Vec::new();
        let mut values = Vec::new();
        for ((arg, ty), nullable) in args.iter().zip(&signature.params).zip(nullable) {
            let value = self.typed(arg, *ty)?;
            if !self.is_debug() {
                values.push(match ty.machine() {
                    Machine::Array => data(value),
                    _ => value,
                });
                continue;
            }
            // The arguments keep their order, whichever of them are checked.
            let kind = Kind::of(*ty);
            let value = self.keep(Typed { value, kind }, &mut out).value;
            values.push(match *ty {
                Scalar::Numbers(element) if !nullable => {
                    let count = number::resize(length(value.clone()), Machine::I64, false);
                    self.all(data(value), &count, element.size())
                }
                Scalar::Numbers(_) => data(value),
                Scalar::Pointer(class) if !nullable => self.live(value, class),
                _ => value,
            });
        }
        let result = signature.result;
        let call = call(Callee::External(index), result.map(Scalar::machine), values);
        if out.is_empty() {
            return Ok((call, result));
        }
        Ok(match result {
            Some(_) => (Value::After(out, Box::new(call)), result),
            None => {
                out.push(ir::Stmt::Do(call));
                (
                    Value::After(out, Box::new(Value::Int(Machine::I1, 0))),
                    None,
                )
            }
        })
    }

    /// The first of `count` elements, all of which can be used now.
    fn all(&self, first: Value, count: &Value, size: u32) -> Value {
        match self.is_debug() {
            true => self.memory(
                first,
                number::binary(Op::Mul, count.clone(), wide(size as i128)),
            ),
            false => first,
        }
    }

    fn no_memory_method<T>(&self, kind: Kind, name: &str) -> Result<T> {
        lower_bail!(
            self.span(),
            "{} has no method `{name}` with these arguments in native code",
            self.name(kind)
        )
    }

    /// A position as the array methods read it: a negative one counts from
    /// the end, and none is outside the array.
    fn relative(
        &mut self,
        position: Option<&Expr>,
        otherwise: Value,
        count: &Value,
        out: &mut Vec<ir::Stmt>,
    ) -> Result<Value> {
        let Some(position) = position else {
            return Ok(otherwise);
        };
        let position = self.number(position, Use::NoZeroSign)?;
        let Kind::Int(range) = position.kind else {
            lower_bail!(
                self.span(),
                "this position may not be whole; store it in a variable of an integer type \
                 such as `u32` first"
            );
        };
        if range == Range::new(0, 0) {
            // The start of the array, after what the position does.
            if position.constant().is_none() {
                out.push(ir::Stmt::Do(position.value));
            }
            return Ok(wide(0));
        }
        let position = self.keep_wide(position.to(Machine::I64), out);
        let mut inside = smaller(position.clone(), count.clone());
        if range.lo < 0 {
            let from_end = number::binary(Op::Add, position.clone(), count.clone());
            let is_negative = number::compare(Compare::SLt, position, wide(0));
            inside = select(is_negative, at_least_zero(from_end), inside);
        }
        Ok(self.keep_wide(inside, out))
    }

    /// Whether `using` can release what this gives: an arena, or an array
    /// straight from `alloc`.
    pub(super) fn is_disposable(&self, init: &Expr) -> bool {
        if self.type_of(init) == Some(Scalar::Arena) {
            return true;
        }
        let Expr::Call { callee, .. } = init else {
            return false;
        };
        let Expr::ExternFuncRef { name, .. } = &**callee else {
            return false;
        };
        let function = self.file.memory_functions.get(name);
        function.is_some_and(|function| function == "alloc")
    }
}

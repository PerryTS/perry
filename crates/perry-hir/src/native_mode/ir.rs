//! The typed form of a native file: every value has one machine type, and
//! nothing in it can reach the runtime.

/// An LLVM first-class type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Machine {
    I1,
    I8,
    I16,
    I32,
    I64,
    I128,
    F32,
    F64,
    Ptr,
    /// The address of the first element and a `u32` length.
    Array,
}

impl Machine {
    pub fn bits(self) -> u32 {
        match self {
            Machine::I1 => 1,
            Machine::I8 => 8,
            Machine::I16 => 16,
            Machine::I32 | Machine::F32 => 32,
            Machine::I64 | Machine::F64 | Machine::Ptr => 64,
            Machine::I128 | Machine::Array => 128,
        }
    }
}

/// A type a native file can name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Scalar {
    Bool,
    U8,
    U16,
    U32,
    U64,
    I8,
    I16,
    I32,
    I64,
    F32,
    F64,
    /// The address of a struct, or null.
    Pointer(u32),
    /// Numbers side by side, or null.
    Numbers(&'static Scalar),
    /// Structs of a class side by side, or null.
    Structs(u32),
    /// The address of an arena, or null.
    Arena,
    /// A thread as the system names it, which is as wide as an address, or
    /// null.
    Thread,
}

impl Scalar {
    /// The type `@perryts/native` exports under this name.
    pub fn from_name(name: &str) -> Option<Scalar> {
        Some(match name {
            "u8" => Scalar::U8,
            "u16" => Scalar::U16,
            "u32" => Scalar::U32,
            "u64" => Scalar::U64,
            "i8" => Scalar::I8,
            "i16" => Scalar::I16,
            "i32" => Scalar::I32,
            "i64" => Scalar::I64,
            "f32" => Scalar::F32,
            "f64" => Scalar::F64,
            "Arena" => Scalar::Arena,
            "Thread" => Scalar::Thread,
            _ => return None,
        })
    }

    /// The type in memory and in a C signature.
    pub fn machine(self) -> Machine {
        match self {
            Scalar::Bool => Machine::I1,
            Scalar::U8 | Scalar::I8 => Machine::I8,
            Scalar::U16 | Scalar::I16 => Machine::I16,
            Scalar::U32 | Scalar::I32 => Machine::I32,
            Scalar::U64 | Scalar::I64 => Machine::I64,
            Scalar::F32 => Machine::F32,
            Scalar::F64 => Machine::F64,
            Scalar::Pointer(_) | Scalar::Arena | Scalar::Thread => Machine::Ptr,
            Scalar::Numbers(_) | Scalar::Structs(_) => Machine::Array,
        }
    }

    /// Bytes in memory; a boolean takes one.
    pub fn size(self) -> u32 {
        self.machine().bits().div_ceil(8)
    }

    pub fn align(self) -> u32 {
        self.size().min(8)
    }

    /// Whether `null` is one of its values.
    pub fn is_reference(self) -> bool {
        matches!(self.machine(), Machine::Ptr | Machine::Array)
    }

    pub fn is_signed(self) -> bool {
        matches!(self, Scalar::I8 | Scalar::I16 | Scalar::I32 | Scalar::I64)
    }

    /// The values of an integer type.
    pub fn range(self) -> Option<(i128, i128)> {
        let bits = self.machine().bits();
        match self {
            Scalar::Bool | Scalar::F32 | Scalar::F64 => None,
            _ if self.is_reference() => None,
            _ if self.is_signed() => Some((-(1 << (bits - 1)), (1 << (bits - 1)) - 1)),
            _ => Some((0, (1 << bits) - 1)),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Field {
    pub name: String,
    pub ty: Scalar,
    /// Bytes from the start of the struct.
    pub offset: u32,
}

/// A class as it lies in memory.
#[derive(Debug, Clone, PartialEq)]
pub struct Struct {
    pub name: String,
    pub fields: Vec<Field>,
    /// Never zero, so two objects never share an address.
    pub size: u32,
    pub align: u32,
    /// The program turns addresses of its objects into numbers or back, so
    /// other types can name the same memory.
    pub is_addressed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryOp {
    Add,
    Sub,
    Mul,
    UDiv,
    SDiv,
    URem,
    SRem,
    And,
    Or,
    Xor,
    Shl,
    LShr,
    AShr,
    FAdd,
    FSub,
    FMul,
    FDiv,
    FRem,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Compare {
    Eq,
    Ne,
    ULt,
    ULe,
    UGt,
    UGe,
    SLt,
    SLe,
    SGt,
    SGe,
    FEq,
    /// True for NaN, as `!==` is.
    FNe,
    FLt,
    FLe,
    FGt,
    FGe,
    /// Neither zero nor NaN: the truth value of a number.
    FNonZero,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cast {
    Trunc,
    ZExt,
    SExt,
    FpTrunc,
    FpExt,
    UiToFp,
    SiToFp,
    FpToUi,
    FpToSi,
    PtrToInt,
    IntToPtr,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Intrinsic {
    /// ECMAScript `ToInt32` of a double.
    ToInt32,
    /// The nearest 64-bit integer to a whole double; 0 for NaN.
    ToInt64Saturating,
    CountLeadingZeros,
    Minimum,
    Maximum,
    Abs,
    /// The same double. The optimizer cannot tell when it is zero.
    HideZero,
    Sqrt,
    Floor,
    Ceil,
    Trunc,
}

/// What `Atomics` does to an element of an array of integers. Each is one
/// instruction, in one order for all threads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Atomic {
    Load,
    Store,
    Add,
    Sub,
    And,
    Or,
    Xor,
    Exchange,
    /// What is expected there, and what replaces it if it is.
    CompareExchange,
}

/// A field of a struct, both by index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FieldId {
    pub class: u32,
    pub field: u32,
}

/// What an access reads or writes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Access {
    Field(FieldId),
    /// An element of an array of numbers.
    Number(Scalar),
    /// The `size` of an arena.
    ArenaSize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Callee {
    /// An index into the functions of the program.
    Function(u32),
    /// Memory for elements: how many, and the bytes of each.
    Allocate,
    /// The same, filled with zeros.
    AllocateZeros,
    Free,
    /// Bytes.
    NewArena,
    /// Zeroed memory: the arena, bytes and alignment.
    ArenaAllocate,
    FreeArena,
    /// To, from and bytes, which may overlap.
    Move,
    /// A new thread that calls this function of the program with the one
    /// argument, an object. The only place where a function is an address.
    StartThread(u32),
    /// Waits until a thread has returned.
    JoinThread,
    /// The CRC-32C of bytes that goes on from another one: that one, the address
    /// of the array, and the first and the end of the range as 64-bit integers.
    Crc32c,
    /// An address and the bytes used from there: the address, once they are
    /// known to be in memory that was not freed. Only in a debug build.
    CheckMemory,
    /// An index into the functions of C the program declares. An array goes as the
    /// address of its first element, without its length.
    External(u32),
}

/// A function of C that a native file declares: `declare function` with its
/// name and types. The name is the symbol, and nothing checks the types
/// against what the function really takes.
#[derive(Debug, Clone, PartialEq)]
pub struct External {
    pub name: String,
    pub params: Vec<Scalar>,
    pub result: Option<Scalar>,
}

/// What a debug build says before it stops the program.
#[derive(Debug, Clone, PartialEq)]
pub enum Problem {
    /// The index and the length, as doubles.
    Index(Value, Value),
    /// A value, as a double, that is not one of this type.
    Fits(Value, Scalar),
    DivisionByZero,
}

/// A problem and the number of its place in the source.
#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    pub problem: Problem,
    pub site: u32,
}

pub type LocalId = u32;
pub type JumpId = u32;

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Int(Machine, i128),
    Float(f64),
    Null,
    Local(LocalId, Machine),
    Global(u32, Machine),
    /// What lies at this address.
    Load(Box<Value>, Access, Machine),
    /// An address and a length.
    Array(Box<Value>, Box<Value>),
    /// The `null` of an array type.
    NoArray,
    /// The address of the first element of an array.
    Data(Box<Value>),
    Length(Box<Value>),
    /// The address of an element: that of the first, a 64-bit index and the
    /// bytes of each.
    Element(Box<Value>, Box<Value>, u32),
    /// Memory for a struct, with no value in it yet. In a debug build it comes
    /// from `Callee::AllocateZeros` instead.
    New(u32),
    /// `nuw`/`nsw`: the exact result fits, so wrapping cannot happen.
    Binary {
        op: BinaryOp,
        ty: Machine,
        nuw: bool,
        nsw: bool,
        left: Box<Value>,
        right: Box<Value>,
    },
    Compare(Compare, Box<Value>, Box<Value>),
    Cast(Cast, Machine, Box<Value>),
    Intrinsic(Intrinsic, Machine, Vec<Value>),
    /// Only the chosen arm is evaluated.
    If(Box<Value>, Box<Value>, Box<Value>),
    /// Both arms are evaluated; they have no effects.
    Select(Box<Value>, Box<Value>, Box<Value>),
    Call(Callee, Option<Machine>, Vec<Value>),
    /// An operation on the integer of this type at an address, with its
    /// operands in memory form. All but `Atomic::Store` give what was there.
    Atomic(Atomic, Scalar, Box<Value>, Vec<Value>),
    After(Vec<Stmt>, Box<Value>),
}

impl Value {
    /// The type of a value; a call without a result has none.
    pub fn machine(&self) -> Machine {
        match self {
            Value::Int(ty, _)
            | Value::Local(_, ty)
            | Value::Global(_, ty)
            | Value::Load(_, _, ty)
            | Value::Binary { ty, .. }
            | Value::Cast(_, ty, _)
            | Value::Intrinsic(_, ty, _) => *ty,
            Value::Float(_) => Machine::F64,
            Value::Null | Value::New(_) | Value::Data(_) | Value::Element(..) => Machine::Ptr,
            Value::Array(..) | Value::NoArray => Machine::Array,
            Value::Length(_) => Machine::I32,
            Value::Compare(..) => Machine::I1,
            Value::If(_, value, _) | Value::Select(_, value, _) | Value::After(_, value) => {
                value.machine()
            }
            Value::Call(_, ty, _) => ty.unwrap_or(Machine::I1),
            Value::Atomic(_, ty, _, _) => ty.machine(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Stmt {
    Set(LocalId, Value),
    SetGlobal(u32, Value),
    /// An address, what lies there and its new value.
    Store(Value, Access, Value),
    Do(Value),
    Return(Option<Value>),
    If(Value, Vec<Stmt>, Vec<Stmt>),
    Loop {
        id: JumpId,
        test: Option<Value>,
        /// The test comes after the first pass.
        do_while: bool,
        update: Vec<Stmt>,
        body: Vec<Stmt>,
    },
    /// Statements `Break(id)` leaves.
    Block(JumpId, Vec<Stmt>),
    /// Each test selects the case to start at; a case falls into the next.
    Switch {
        id: JumpId,
        tests: Vec<(Value, usize)>,
        default: Option<usize>,
        cases: Vec<Vec<Stmt>>,
    },
    Break(JumpId),
    Continue(JumpId),
    /// Ends the program when the value is false. Only a debug build says why.
    Require(Value, Option<Box<Report>>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Function {
    /// Its name in the object file.
    pub symbol: String,
    /// Regular code can call it.
    pub is_exported: bool,
    /// A function of a C library: C code calls it by its symbol, and its
    /// booleans are C's `bool`.
    pub is_c_function: bool,
    pub params: Vec<Scalar>,
    pub result: Option<Scalar>,
    /// The parameters are the first locals, in their type in a register.
    pub locals: Vec<Machine>,
    pub body: Vec<Stmt>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Global {
    pub name: String,
    pub ty: Scalar,
    pub start: Value,
}

/// Every native file of a program. They are one module, so that LLVM inlines
/// across files.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct NativeModule {
    pub structs: Vec<Struct>,
    pub globals: Vec<Global>,
    pub functions: Vec<Function>,
    /// In a debug build every place in the source that can be reported. There,
    /// the calls that allocate, free or check memory have such a number, from
    /// 1 on, as their last argument.
    pub sites: Option<Vec<String>>,
    /// Some function starts a thread or waits for one.
    pub has_threads: bool,
    /// Some function takes a CRC-32C.
    pub has_crc32c: bool,
    /// The C header of a library, when the files are compiled to one.
    pub header: Option<String>,
    /// The functions of C the files declare.
    pub externals: Vec<External>,
}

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
}

impl Machine {
    pub fn bits(self) -> u32 {
        match self {
            Machine::I1 => 1,
            Machine::I8 => 8,
            Machine::I16 => 16,
            Machine::I32 | Machine::F32 => 32,
            Machine::I64 | Machine::F64 | Machine::Ptr => 64,
            Machine::I128 => 128,
        }
    }
}

/// A type a native file can name whose values fit one register.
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
            Scalar::Pointer(_) => Machine::Ptr,
        }
    }

    /// Bytes in memory; a boolean takes one.
    pub fn size(self) -> u32 {
        self.machine().bits().div_ceil(8)
    }

    pub fn is_signed(self) -> bool {
        matches!(self, Scalar::I8 | Scalar::I16 | Scalar::I32 | Scalar::I64)
    }

    /// The values of an integer type.
    pub fn range(self) -> Option<(i128, i128)> {
        let bits = self.machine().bits();
        match self {
            Scalar::Bool | Scalar::F32 | Scalar::F64 | Scalar::Pointer(_) => None,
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
    pub size: u32,
    pub align: u32,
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

/// A field of a struct, both by index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FieldId {
    pub class: u32,
    pub field: u32,
}

/// An index into the functions of the program, or the allocator's `free`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Callee {
    Function(u32),
    Free,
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
    /// A field of the object at this address.
    Load(Box<Value>, FieldId, Machine),
    /// Memory for a struct, with no value in it yet.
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
            Value::Null | Value::New(_) => Machine::Ptr,
            Value::Compare(..) => Machine::I1,
            Value::If(_, value, _) | Value::Select(_, value, _) | Value::After(_, value) => {
                value.machine()
            }
            Value::Call(_, ty, _) => ty.unwrap_or(Machine::I1),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Stmt {
    Set(LocalId, Value),
    SetGlobal(u32, Value),
    /// The address of an object, its field and the new value.
    Store(Value, FieldId, Value),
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
    /// Ends the program when the value is false.
    Require(Value),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Function {
    /// Its name in the object file.
    pub symbol: String,
    /// Regular code can call it.
    pub is_exported: bool,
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
}

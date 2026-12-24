//! Integer webs (INT64D phase 1): which integer-valued locals and parameters
//! of a function body are carried as integers.
//!
//! The solve says which locals MAY be integers (`rep_of`: only Numbers, an
//! integral interval, no observable `-0`). This pass says which of them
//! SHOULD be, and it answers for whole webs: the admissible locals of one
//! body that meet in a copy, an integer operation or a comparison get one
//! answer, never a mixed one (a half-converted web pays a conversion at
//! every meeting point).
//!
//! The answer is a cost comparison, not a count of uses. For a web, the
//! integer form saves the difference of each operation done in integers,
//! and the conversion the double form pays where an integer is wanted (an
//! element key, a bit operand, a store into an integer typed array, an
//! operand that already is an integer). It costs one conversion where a
//! double is wanted and one where a member is defined from a double. Every
//! term is weighted by `8^(loop depth)`; an operation on a loop-carried
//! dependency cycle is priced by latency, any other by throughput. The web
//! is converted iff `saving > 0 && saving >= cost`. The costs are the
//! target's (`IntCosts`).
//!
//! This is a profit decision only. Admissibility stays with the solve, and
//! codegen proves each operation's own result interval before it lowers
//! the operation in integers; where the two disagree the code is correct
//! and pays one conversion.
//!
//! A member's interval lies in ±(2^53 - 1) (`WIDE`), the integers a double
//! holds exactly; a member inside int32 is an `I32`, a wider one an `I64`,
//! and a web with a wide member is priced with the int64 costs.

use crate::bindings::{ModuleBindings, Rep};
use crate::model::range::eval;
use crate::model::{prim, Iv, RangeOp};
use perry_hir::{BinaryOp, CompareOp, Expr, Function, Module, Stmt, UnaryOp};
use std::collections::{BTreeMap, HashMap, HashSet};

/// `PERRY_FACTS_INT_WEBS=0`: locals keep the per-local int-demand answer.
pub(crate) fn enabled() -> bool {
    !matches!(
        std::env::var("PERRY_FACTS_INT_WEBS").as_deref(),
        Ok("0") | Ok("off") | Ok("false")
    )
}

/// `PERRY_FACTS_PAIR_PARTNERS=0`: a binding that may be `undefined` is
/// priced as a double wherever a web meets it.
fn pair_partners() -> bool {
    !matches!(
        std::env::var("PERRY_FACTS_PAIR_PARTNERS").as_deref(),
        Ok("0") | Ok("off") | Ok("false")
    )
}

/// The processor family whose costs price a web.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IntCosts {
    X86_64,
    Aarch64,
    AppleArm64,
    Armv7,
    I686,
}

impl Default for IntCosts {
    fn default() -> Self {
        Self::host()
    }
}

impl IntCosts {
    /// The costs of the machine the compiler runs on.
    pub fn host() -> Self {
        if cfg!(all(target_arch = "aarch64", target_vendor = "apple")) {
            Self::AppleArm64
        } else if cfg!(target_arch = "aarch64") {
            Self::Aarch64
        } else if cfg!(target_arch = "arm") {
            Self::Armv7
        } else if cfg!(target_arch = "x86") {
            Self::I686
        } else {
            Self::X86_64
        }
    }

    /// The costs of an LLVM target triple. A WebAssembly module runs on the
    /// machine of its engine, which is unknown here: the host's costs.
    pub fn of_triple(triple: &str) -> Self {
        let arch = triple.split('-').next().unwrap_or("");
        let apple = triple.contains("-apple-");
        match arch {
            "x86_64" | "amd64" => Self::X86_64,
            "aarch64" | "arm64" | "arm64e" | "arm64_32" if apple => Self::AppleArm64,
            "aarch64" | "arm64" => Self::Aarch64,
            a if a.starts_with("armv7") || a.starts_with("thumbv7") || a == "arm" => Self::Armv7,
            "i686" | "i586" | "i386" => Self::I686,
            _ => Self::host(),
        }
    }

    /// `[latency, throughput]` in hundredths of a cycle. `wide`: the web has
    /// a member past int32, so on a 32-bit processor its integers are pairs.
    fn table(self, wide: bool) -> Table {
        // (double form - integer form) per operation; then the conversions.
        // The double form of a bit operand is ToInt32, not one convert: a
        // range test and a predicted branch beside the convert (fabs,
        // compare, branch, convert; a cold exact arm), about three converts
        // of throughput. A wide web's integers on a 32-bit processor are
        // pairs; there the pair convert already is the dearest form.
        let pairs = wide && matches!(self, Self::Armv7 | Self::I686);
        let t = |add: [i64; 2],
                 mul: [i64; 2],
                 lt: i64,
                 eq: i64,
                 rem: i64,
                 d2i: [i64; 2],
                 i2d: [i64; 2]| {
            let bit = if pairs { d2i } else { [d2i[0], 3 * d2i[1]] };
            Table {
                add,
                mul,
                lt: [0, lt],
                eq: [0, eq],
                rem: [rem, rem],
                d2i,
                i2d,
                bit,
            }
        };
        match (self, wide) {
            (Self::X86_64, _) | (Self::I686, false) => {
                t([100, 30], [0, 10], 20, 55, 1000, [600, 50], [700, 100])
            }
            (Self::Aarch64, _) => t([100, 17], [100, -50], 50, 50, 1000, [400, 100], [600, 100]),
            (Self::AppleArm64, _) => t([200, 20], [100, 0], 50, 50, 1000, [800, 50], [800, 33]),
            (Self::Armv7, false) => t(
                [300, 50],
                [200, -100],
                150,
                150,
                1000,
                [500, 200],
                [500, 200],
            ),
            (Self::Armv7, true) => t(
                [200, 0],
                [-100, -400],
                100,
                100,
                0,
                [2200, 2200],
                [4800, 4800],
            ),
            (Self::I686, true) => t(
                [100, 10],
                [-100, -100],
                -15,
                20,
                0,
                [6000, 800],
                [2000, 150],
            ),
        }
    }
}

struct Table {
    add: [i64; 2],
    mul: [i64; 2],
    lt: [i64; 2],
    eq: [i64; 2],
    rem: [i64; 2],
    d2i: [i64; 2],
    i2d: [i64; 2],
    /// The double form's ToInt32 of a bit operand.
    bit: [i64; 2],
}

/// `signatures::call_borders`.
pub(crate) type Borders = HashMap<(u32, u32), ((u32, u32), Option<(i64, i64)>)>;

/// Every integer a double holds exactly: the interval a web member may have.
const WIDE: Iv = Iv {
    lo: -SAFE + 1,
    hi: SAFE - 1,
    nz: false,
};
const SAFE: i64 = 1 << 53;

/// Negative control `PERRY_FACTS_SABOTAGE=wide53`: the member bound is one
/// wider on each side, ±2^53, the bound that means "may have rounded", and
/// an interval past it counts as ending there. A local whose sum passed
/// 2^53 - 1 is then a member, and check mode must report the store that
/// reaches 2^53 (`perry_codegen` `expr::int64_local::witness`).
fn wide53() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("PERRY_FACTS_SABOTAGE").as_deref() == Ok("wide53"))
}

/// An integral interval strictly inside ±2^53.
fn exact(iv: Iv) -> bool {
    let edge = i64::from(wide53());
    !iv.is_empty() && !iv.is_top() && iv.lo > -SAFE - edge && iv.hi < SAFE + edge
}

/// The interval of an integer result under `bound`: `r` itself when it is
/// exact and inside. Under the negative control `wide53` a result past the
/// bound counts as ending there, as a member's own interval does (`solve`).
fn fit(r: Iv, bound: Iv) -> Option<Iv> {
    if wide53() && !r.is_empty() && !r.is_top() {
        let r = Iv {
            lo: r.lo.max(bound.lo),
            hi: r.hi.min(bound.hi),
            nz: r.nz,
        };
        return (!r.is_empty()).then_some(r);
    }
    (exact(r) && r.within(bound)).then_some(r)
}

/// What one event of a web is, for the cost model.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    // Operations inside the web: the integer form saves their difference.
    Add,
    Mul,
    Rem,
    Free,
    Lt,
    Eq,
    // The double form pays a double->int conversion here.
    Key,
    Bit,
    StoreInt,
    // The double form pays an int->double conversion: the partner already
    // is an integer.
    IntPartner,
    // The integer form pays a double->int conversion: a member is defined
    // from a double (a double partner, a boxed entry's parameter).
    FromDouble,
    Param,
    // The integer form pays an int->double conversion: a double is wanted.
    DoubleOp,
    DoubleCompare,
    StoreDouble,
    Target,
    Arg,
    Return,
    Other,
    DoubleMerge,
}

impl Kind {
    /// Never on a dependency cycle: the event has no result a later
    /// iteration reads.
    fn off_cycle(self) -> bool {
        matches!(
            self,
            Kind::Lt
                | Kind::Eq
                | Kind::DoubleCompare
                | Kind::StoreDouble
                | Kind::StoreInt
                | Kind::Arg
                | Kind::Return
                | Kind::Other
                | Kind::Param
        )
    }
}

/// The value of an expression, as the walk sees it.
#[derive(Clone, Default)]
struct Val {
    /// Its integral interval, when it has one.
    iv: Option<Iv>,
    /// The web member it carries (at most one after a `meet`).
    ids: Vec<u32>,
    /// It is an integer by itself (integer typed-array read, bit result,
    /// length) and no web member. A price input only: `.length` of any
    /// local counts, so it may be a string's or an object's own `length`
    /// (`{ length: 1.5 }`); no fact is made from it.
    int_source: bool,
    /// It is a double by itself and no web member.
    double: bool,
    /// The local reads (`Walk::gets`) inside the expression.
    gets: (usize, usize),
    /// The local the expression is, or 0.
    local: u32,
}

struct Event {
    /// The web member the event belongs to.
    id: u32,
    kind: Kind,
    /// The local that is converted, or 0 (convert-once rule).
    local: u32,
    /// The innermost loop (1-based index into `Walk::loops`, 0: none).
    lp: u32,
    depth: u32,
    /// The local the enclosing assignment writes, or 0.
    target: u32,
    gets: (usize, usize),
}

struct Walk<'a> {
    /// The interval a member and an integer operation's result may have.
    bound: Iv,
    module: u32,
    /// Per source call `(module, offset)`: its one body and, when that body
    /// returns an int32, the result's interval (`signatures::call_borders`).
    borders: &'a Borders,
    range: &'a HashMap<u32, Iv>,
    /// Bindings that hold integers of an interval or `undefined`
    /// (`hi = pages[g + 1]`). No members, but no doubles either: codegen
    /// carries one as an integer and a bit (R-INT-OR-MISS), so an operation
    /// with a web converts nothing. A price input only.
    pairs: &'a HashMap<u32, Iv>,
    owner: &'a HashMap<u32, u8>,
    params_of: &'a HashMap<u32, Vec<u32>>,
    eligible: &'a HashSet<u32>,
    events: Vec<Event>,
    gets: Vec<u32>,
    /// (loop, from, to): `from` is read in an assignment of `to`.
    edges: Vec<(u32, u32, u32)>,
    /// (parent loop, depth of the parent) per loop.
    loops: Vec<(u32, u32)>,
    /// (local, loop, depth) per definition.
    defs: Vec<(u32, u32, u32)>,
    lp: u32,
    depth: u32,
    /// Inside a function or closure body (a module's top level is not one).
    body: bool,
    union: HashMap<u32, u32>,
    /// Locals a `let` or a parameter list of a body declares.
    declared: HashSet<u32>,
    /// Locals a closure captures or a box holds.
    captured: HashSet<u32>,
}

impl Walk<'_> {
    fn find(&mut self, x: u32) -> u32 {
        let p = *self.union.get(&x).unwrap_or(&x);
        if p == x {
            return x;
        }
        let r = self.find(p);
        self.union.insert(x, r);
        r
    }

    fn event(&mut self, id: u32, kind: Kind, local: u32, gets: (usize, usize)) {
        let (lp, depth) = (self.lp, self.depth.min(5));
        self.events.push(Event {
            id,
            kind,
            local,
            lp,
            depth,
            target: 0,
            gets,
        });
    }

    /// An event of `v`'s web, when `v` carries a member.
    fn mark(&mut self, v: &Val, kind: Kind) {
        if let Some(&id) = v.ids.first() {
            self.event(id, kind, v.local, v.gets);
        }
    }

    fn enter(&mut self) -> u32 {
        let outer = self.lp;
        self.loops.push((outer, self.depth));
        self.lp = self.loops.len() as u32;
        self.depth += 1;
        outer
    }

    fn leave(&mut self, outer: u32) {
        self.lp = outer;
        self.depth -= 1;
    }

    /// `a` and `b` meet in one integer operation, comparison or copy: one
    /// web. `op`: the operation, `None` for a copy.
    fn meet(&mut self, a: &Val, b: &Val, op: Option<Kind>) -> Val {
        let mut ids = a.ids.clone();
        ids.extend(&b.ids);
        for k in 1..ids.len() {
            let (x, y) = (self.find(ids[0]), self.find(ids[k]));
            if x != y {
                self.union.insert(x, y);
            }
        }
        ids.truncate(1);
        let gets = if a.gets == (0, 0) {
            b.gets
        } else {
            (a.gets.0.min(b.gets.0), a.gets.1.max(b.gets.1))
        };
        let r = Val {
            ids,
            gets,
            ..Default::default()
        };
        if let (Some(&id), Some(op)) = (r.ids.first(), op) {
            self.event(id, op, 0, gets);
        }
        for x in [a, b] {
            if x.ids.is_empty() {
                let partner = Val {
                    ids: r.ids.clone(),
                    gets: x.gets,
                    local: x.local,
                    ..Default::default()
                };
                if x.int_source {
                    self.mark(&partner, Kind::IntPartner);
                } else if x.double {
                    self.mark(&partner, Kind::FromDouble);
                }
            }
        }
        r
    }

    fn double(&self) -> Val {
        Val {
            double: true,
            ..Default::default()
        }
    }

    fn int_source(&self, iv: Iv) -> Val {
        Val {
            iv: Some(iv),
            int_source: true,
            ..Default::default()
        }
    }

    fn literal(&self, v: f64) -> Val {
        let iv = Iv::literal(v);
        Val {
            iv: exact(iv).then_some(iv),
            ..Default::default()
        }
    }

    /// `a op b`, an integer operation when its own result stays in the walk's bound.
    fn arith(&mut self, op: RangeOp, a: Val, b: Val) -> Val {
        let iv = match (a.iv, b.iv) {
            (Some(x), Some(y)) => fit(eval(op, x, y), self.bound),
            _ => None,
        };
        let Some(iv) = iv else {
            self.mark(&a, Kind::DoubleOp);
            self.mark(&b, Kind::DoubleOp);
            return self.double();
        };
        let kind = match op {
            RangeOp::Add | RangeOp::Sub => Kind::Add,
            RangeOp::Mul => Kind::Mul,
            RangeOp::Mod => Kind::Rem,
            _ => Kind::Free,
        };
        let mut r = self.meet(&a, &b, Some(kind));
        r.int_source = r.ids.is_empty() && (a.int_source || b.int_source);
        r.double = r.ids.is_empty() && !r.int_source && (a.double || b.double);
        r.iv = Some(iv);
        r
    }

    fn assign(&mut self, id: u32, v: &Val) {
        self.defs.push((id, self.lp, self.depth.min(5)));
        if !self.eligible.contains(&id) {
            if v.iv.is_none() || !self.pairs.contains_key(&id) {
                self.mark(v, Kind::Target);
            }
            return;
        }
        let me = Val {
            ids: vec![id],
            ..Default::default()
        };
        if v.iv.is_some() {
            self.meet(&me, v, None);
        } else {
            self.mark(
                &Val {
                    gets: v.gets,
                    local: v.local,
                    ..me
                },
                Kind::FromDouble,
            );
            self.mark(v, Kind::Target);
        }
    }

    /// `id = e`: the events of `e` belong to this assignment, and every
    /// local `e` reads flows into `id`.
    fn set(&mut self, id: u32, e: &Expr) -> Val {
        let (first_event, first_get) = (self.events.len(), self.gets.len());
        let v = self.expr(e);
        self.assign(id, &v);
        for x in &mut self.events[first_event..] {
            if x.target == 0 {
                x.target = id;
            }
        }
        let mut read = self.gets[first_get..].to_vec();
        read.sort_unstable();
        read.dedup();
        for x in read {
            self.edges.push((self.lp, x, id));
        }
        v
    }

    fn member(&self, id: u32) -> Val {
        if let Some(&iv) = self.pairs.get(&id) {
            return self.int_source(iv);
        }
        let iv = self.range.get(&id).copied();
        if self.eligible.contains(&id) {
            Val {
                iv,
                ids: vec![id],
                ..Default::default()
            }
        } else {
            Val {
                iv,
                double: true,
                ..Default::default()
            }
        }
    }

    /// The element interval of an integer typed array held in a local.
    fn element(&self, object: &Expr) -> Option<Iv> {
        use perry_hir::*;
        let Expr::LocalGet(id) = object else {
            return None;
        };
        Some(match *self.owner.get(id)? {
            TYPED_ARRAY_KIND_INT8 => Iv::int(-128, 127),
            TYPED_ARRAY_KIND_UINT8 | TYPED_ARRAY_KIND_UINT8_CLAMPED => Iv::int(0, 255),
            TYPED_ARRAY_KIND_INT16 => Iv::int(-32768, 32767),
            TYPED_ARRAY_KIND_UINT16 => Iv::int(0, 65535),
            TYPED_ARRAY_KIND_INT32 => Iv::I32,
            TYPED_ARRAY_KIND_UINT32 => Iv::int(0, i64::from(u32::MAX)),
            _ => return None,
        })
    }

    fn fold(&mut self, op: RangeOp, es: &[Expr]) -> Val {
        let mut acc: Option<Val> = None;
        for e in es {
            let v = self.expr(e);
            acc = Some(match acc {
                None => v,
                Some(a) => self.arith(op, a, v),
            });
        }
        acc.unwrap_or_default()
    }

    fn bit(&mut self, op: RangeOp, a: &Val, b: &Val) -> Val {
        self.mark(a, Kind::Bit);
        self.mark(b, Kind::Bit);
        let iv = eval(op, a.iv.unwrap_or(Iv::TOP), b.iv.unwrap_or(Iv::TOP));
        self.int_source(if exact(iv) {
            iv
        } else if matches!(op, RangeOp::UShr) {
            Iv::int(0, i64::from(u32::MAX))
        } else {
            Iv::I32
        })
    }

    fn store(&mut self, object: &Expr, index: &Expr, value: &Expr) -> Val {
        let o = self.expr(object);
        self.mark(&o, Kind::Other);
        let k = self.expr(index);
        self.mark(&k, Kind::Key);
        let v = self.expr(value);
        let kind = if self.element(object).is_some() {
            Kind::StoreInt
        } else {
            Kind::StoreDouble
        };
        self.mark(&v, kind);
        Val {
            iv: v.iv,
            double: true,
            ..Default::default()
        }
    }

    fn expr(&mut self, e: &Expr) -> Val {
        let first = self.gets.len();
        if let Expr::LocalGet(id) = e {
            self.gets.push(*id);
        }
        let mut v = self.expr0(e);
        v.gets = (first, self.gets.len());
        v.local = match e {
            Expr::LocalGet(id) | Expr::LocalSet(id, _) | Expr::Update { id, .. } => *id,
            _ => 0,
        };
        v
    }

    fn expr0(&mut self, e: &Expr) -> Val {
        match e {
            Expr::Integer(n) => self.literal(*n as f64),
            Expr::Number(n) => self.literal(*n),
            Expr::LocalGet(id) => self.member(*id),
            Expr::LocalSet(id, value) => {
                let v = self.set(*id, value);
                if self.eligible.contains(id) {
                    self.member(*id)
                } else {
                    Val {
                        iv: v.iv,
                        double: true,
                        ..Default::default()
                    }
                }
            }
            Expr::Update { id, .. } => {
                let at = self.gets.len();
                self.gets.push(*id);
                self.edges.push((self.lp, *id, *id));
                self.defs.push((*id, self.lp, self.depth.min(5)));
                if self.eligible.contains(id) {
                    self.event(*id, Kind::Add, 0, (at, at + 1));
                    self.events.last_mut().unwrap().target = *id;
                }
                self.member(*id)
            }
            Expr::Binary {
                op, left, right, ..
            } => {
                let (a, b) = (self.expr(left), self.expr(right));
                match op {
                    BinaryOp::Add => self.arith(RangeOp::Add, a, b),
                    BinaryOp::Sub => self.arith(RangeOp::Sub, a, b),
                    BinaryOp::Mul => self.arith(RangeOp::Mul, a, b),
                    BinaryOp::Mod => self.arith(RangeOp::Mod, a, b),
                    BinaryOp::BitAnd => self.bit(RangeOp::BitAnd, &a, &b),
                    BinaryOp::BitOr => self.bit(RangeOp::BitOr, &a, &b),
                    BinaryOp::BitXor => self.bit(RangeOp::BitXor, &a, &b),
                    BinaryOp::Shl => self.bit(RangeOp::Shl, &a, &b),
                    BinaryOp::Shr => self.bit(RangeOp::Shr, &a, &b),
                    BinaryOp::UShr => self.bit(RangeOp::UShr, &a, &b),
                    BinaryOp::Div | BinaryOp::Pow => {
                        self.mark(&a, Kind::DoubleOp);
                        self.mark(&b, Kind::DoubleOp);
                        self.double()
                    }
                }
            }
            Expr::MathImul(a, b) => {
                let (a, b) = (self.expr(a), self.expr(b));
                self.mark(&a, Kind::Bit);
                self.mark(&b, Kind::Bit);
                self.int_source(Iv::I32)
            }
            Expr::MathClz32(a) => {
                let a = self.expr(a);
                self.mark(&a, Kind::Bit);
                self.int_source(Iv::int(0, 32))
            }
            Expr::Unary {
                op: UnaryOp::BitNot,
                operand,
            } => {
                let a = self.expr(operand);
                self.mark(&a, Kind::Bit);
                self.int_source(Iv::I32)
            }
            Expr::Unary {
                op: UnaryOp::Neg,
                operand,
            } => {
                let a = self.expr(operand);
                let iv =
                    a.iv.and_then(|x| fit(eval(RangeOp::Neg, x, Iv::TOP), self.bound));
                if iv.is_none() {
                    self.mark(&a, Kind::DoubleOp);
                    return self.double();
                }
                Val { iv, ..a }
            }
            Expr::MathMin(es) => self.fold(RangeOp::Min, es),
            Expr::MathMax(es) => self.fold(RangeOp::Max, es),
            Expr::Compare {
                op, left, right, ..
            } => {
                let (a, b) = (self.expr(left), self.expr(right));
                // `x === undefined`, `x == null` (and the negations) read no
                // Number: a member holds only Numbers, so the operand types
                // decide the test (codegen `compare_null_test` lowers it to
                // its constant). `p === undefined` is also the HIR's
                // default-parameter test (`if (p === undefined) p =
                // <default>`), which a typed body does not have at all: its
                // caller supplies the default.
                if matches!(
                    op,
                    CompareOp::Eq | CompareOp::Ne | CompareOp::LooseEq | CompareOp::LooseNe
                ) && [left, right]
                    .iter()
                    .any(|e| matches!(e.as_ref(), Expr::Undefined | Expr::Null))
                {
                    return Val::default();
                }
                if a.iv.is_some() && b.iv.is_some() {
                    let kind = match op {
                        CompareOp::Lt | CompareOp::Le | CompareOp::Gt | CompareOp::Ge => Kind::Lt,
                        _ => Kind::Eq,
                    };
                    self.meet(&a, &b, Some(kind));
                } else {
                    self.mark(&a, Kind::DoubleCompare);
                    self.mark(&b, Kind::DoubleCompare);
                }
                Val::default()
            }
            // `NamespacePatched(ns) ? generic call : intrinsic`: the
            // intrinsic is the arm that runs.
            Expr::Conditional {
                condition,
                else_expr,
                ..
            } if matches!(condition.as_ref(), Expr::NamespacePatched(..)) => self.expr(else_expr),
            Expr::Conditional {
                condition,
                then_expr,
                else_expr,
                ..
            } => {
                let c = self.expr(condition);
                self.mark(&c, Kind::Lt);
                let (a, b) = (self.expr(then_expr), self.expr(else_expr));
                match (a.iv, b.iv) {
                    (Some(x), Some(y)) => {
                        let mut r = self.meet(&a, &b, None);
                        r.iv = Some(x.join(y));
                        r.int_source = r.ids.is_empty() && (a.int_source || b.int_source);
                        r.double = r.ids.is_empty() && !r.int_source;
                        r
                    }
                    _ => {
                        self.mark(&a, Kind::DoubleMerge);
                        self.mark(&b, Kind::DoubleMerge);
                        self.double()
                    }
                }
            }
            Expr::PutValueSet {
                target,
                key,
                value,
                receiver,
                ..
            } => {
                if !matches!((target.as_ref(), receiver.as_ref()), (Expr::LocalGet(a), Expr::LocalGet(b)) if a == b)
                {
                    let r = self.expr(receiver);
                    self.mark(&r, Kind::Other);
                }
                self.store(target, key, value)
            }
            Expr::IndexSet {
                object,
                index,
                value,
                ..
            }
            | Expr::Uint8ArraySet {
                array: object,
                index,
                value,
                ..
            } => self.store(object, index, value),
            Expr::IndexGet { object, index, .. }
            | Expr::Uint8ArrayGet {
                array: object,
                index,
                ..
            } => {
                let o = self.expr(object);
                self.mark(&o, Kind::Other);
                let k = self.expr(index);
                self.mark(&k, Kind::Key);
                match self.element(object) {
                    Some(iv) => self.int_source(iv),
                    None => self.double(),
                }
            }
            Expr::Uint8ArrayLength(o) | Expr::BufferLength(o) => {
                self.expr(o);
                self.int_source(Iv::int(0, i64::from(u32::MAX)))
            }
            // Pricing only: the `length` of any local (an Array's, a
            // string's, or an object's own `{ length: 1.5 }`) is priced as
            // an integer source. The walk makes no interval and no fact
            // from it; a wrong guess costs a conversion, never a value
            // (members still need the solve's `int_range`).
            Expr::PropertyGet {
                object, property, ..
            } if property == "length" && matches!(object.as_ref(), Expr::LocalGet(_)) => {
                self.int_source(Iv::int(0, i64::from(u32::MAX)))
            }
            Expr::Sequence(es) => {
                let mut r = Val::default();
                for e in es {
                    r = self.expr(e);
                }
                r
            }
            Expr::Logical { left, right, .. } => {
                let a = self.expr(left);
                self.mark(&a, Kind::DoubleMerge);
                let b = self.expr(right);
                self.mark(&b, Kind::DoubleMerge);
                self.double()
            }
            Expr::Call {
                callee,
                args,
                byte_offset,
                ..
            } => {
                // The call's one body, when every copy of the call resolves
                // to it: a method call reaches its parameters and its result
                // exactly as a direct call does.
                let border = self.borders.get(&(self.module, *byte_offset)).copied();
                let params = match callee.as_ref() {
                    Expr::FuncRef(f) => self.params_of.get(f),
                    c => {
                        let v = self.expr(c);
                        self.mark(&v, Kind::Other);
                        border
                            .filter(|(t, _)| t.0 == self.module)
                            .and_then(|(t, _)| self.params_of.get(&t.1))
                    }
                };
                for (n, a) in args.iter().enumerate() {
                    let v = self.expr(a);
                    match params.and_then(|p| p.get(n)).copied() {
                        // The callee's parameter is defined from this
                        // argument. A double argument converts once per run
                        // of the callee's body, so it is priced there, as an
                        // entry conversion: the body's own events count one
                        // run, whatever the depth of the call.
                        Some(p) if self.eligible.contains(&p) => {
                            if v.iv.is_none() || v.double {
                                self.boxed_entry(p);
                            }
                        }
                        _ => self.mark(&v, Kind::Arg),
                    }
                }
                // A body that returns an int32 hands the caller an integer
                // (design 1.5, return).
                match border.and_then(|(_, ret)| ret) {
                    Some((lo, hi)) => self.int_source(Iv { lo, hi, nz: false }),
                    None => self.double(),
                }
            }
            // The function as a value: any caller, a boxed entry.
            Expr::FuncRef(f) => {
                for p in self.params_of.get(f).cloned().unwrap_or_default() {
                    self.boxed_entry(p);
                }
                Val::default()
            }
            Expr::Closure {
                params,
                body,
                captures,
                mutable_captures,
                ..
            } => {
                self.captured
                    .extend(captures.iter().chain(mutable_captures));
                let (depth, was_body, lp) = (self.depth, self.body, self.lp);
                (self.depth, self.body, self.lp) = (0, true, 0);
                for p in params {
                    self.declared.insert(p.id);
                    self.defs.push((p.id, 0, 0));
                    self.boxed_entry(p.id);
                    if let Some(d) = &p.default {
                        let v = self.expr(d);
                        self.mark(&v, Kind::Other);
                    }
                }
                self.stmts(body);
                (self.depth, self.body, self.lp) = (depth, was_body, lp);
                Val::default()
            }
            _ => {
                let mut children: Vec<&Expr> = Vec::new();
                perry_hir::walker::walk_expr_children(e, &mut |x| children.push(x));
                for x in children {
                    let v = self.expr(x);
                    self.mark(&v, Kind::Other);
                }
                self.double()
            }
        }
    }

    /// Parameter `p` of a body that has a boxed entry: converted once there.
    fn boxed_entry(&mut self, p: u32) {
        if self.eligible.contains(&p) {
            let at = self.gets.len();
            self.events.push(Event {
                id: p,
                kind: Kind::Param,
                local: p,
                lp: 0,
                depth: 0,
                target: 0,
                gets: (at, at),
            });
        }
    }

    fn stmts(&mut self, body: &[Stmt]) {
        for s in body {
            self.stmt(s);
        }
    }

    fn stmt(&mut self, s: &Stmt) {
        match s {
            Stmt::Let { id, init, .. } => {
                if self.body {
                    self.declared.insert(*id);
                }
                if let Some(e) = init {
                    self.set(*id, e);
                }
            }
            Stmt::Expr(e) => {
                self.expr(e);
            }
            Stmt::Return(Some(e), _) | Stmt::Throw(e) => {
                let v = self.expr(e);
                self.mark(&v, Kind::Return);
            }
            Stmt::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.expr(condition);
                self.stmts(then_branch);
                if let Some(b) = else_branch {
                    self.stmts(b);
                }
            }
            Stmt::While { condition, body } | Stmt::DoWhile { body, condition } => {
                let outer = self.enter();
                self.expr(condition);
                self.stmts(body);
                self.leave(outer);
            }
            Stmt::For {
                init,
                condition,
                update,
                body,
            } => {
                if let Some(i) = init {
                    self.stmt(i);
                }
                let outer = self.enter();
                if let Some(c) = condition {
                    self.expr(c);
                }
                if let Some(u) = update {
                    self.expr(u);
                }
                self.stmts(body);
                self.leave(outer);
            }
            Stmt::Labeled { body, .. } => self.stmt(body),
            Stmt::Try {
                body,
                catch,
                finally,
                ..
            } => {
                self.stmts(body);
                if let Some(c) = catch {
                    if let Some((id, _)) = &c.param {
                        self.captured.insert(*id);
                    }
                    self.stmts(&c.body);
                }
                if let Some(f) = finally {
                    self.stmts(f);
                }
            }
            Stmt::Switch {
                discriminant,
                cases,
                ..
            } => {
                self.expr(discriminant);
                for c in cases {
                    if let Some(t) = &c.test {
                        self.expr(t);
                    }
                    self.stmts(&c.body);
                }
            }
            Stmt::PreallocateBoxes(ids)
            | Stmt::PreallocateTdzBoxes(ids)
            | Stmt::ReleaseBoxes(ids) => {
                self.captured.extend(ids);
            }
            Stmt::Return(None, _)
            | Stmt::Break
            | Stmt::Continue
            | Stmt::LabeledBreak(_)
            | Stmt::LabeledContinue(_) => {}
        }
    }

    /// One function body. `boxed`: it has an entry that takes boxed
    /// arguments (an export, a method, a closure).
    fn function(&mut self, f: &Function, boxed: bool) {
        (self.depth, self.body, self.lp) = (0, true, 0);
        self.captured.extend(&f.captures);
        for p in &f.params {
            self.declared.insert(p.id);
            self.defs.push((p.id, 0, 0));
            if boxed {
                self.boxed_entry(p.id);
            }
            if let Some(d) = &p.default {
                let v = self.expr(d);
                self.mark(&v, Kind::Other);
            }
        }
        self.stmts(&f.body);
        self.body = false;
    }
}

/// The strongly connected components of `edges`: each node's component,
/// and whether that component holds a cycle.
fn components(edges: &[(u32, u32)]) -> HashMap<u32, (u32, bool)> {
    let mut succ: HashMap<u32, Vec<u32>> = HashMap::new();
    let mut self_edge: HashSet<u32> = HashSet::new();
    let mut nodes: Vec<u32> = Vec::new();
    for &(a, b) in edges {
        nodes.push(a);
        nodes.push(b);
        if a == b {
            self_edge.insert(a);
        } else {
            succ.entry(a).or_default().push(b);
        }
    }
    nodes.sort_unstable();
    nodes.dedup();
    let none: Vec<u32> = Vec::new();
    let mut index: HashMap<u32, u32> = HashMap::new();
    let mut low: HashMap<u32, u32> = HashMap::new();
    let mut on_stack: HashSet<u32> = HashSet::new();
    let mut stack: Vec<u32> = Vec::new();
    let mut out: HashMap<u32, (u32, bool)> = HashMap::new();
    let (mut next, mut comp) = (0u32, 0u32);
    for &root in &nodes {
        if index.contains_key(&root) {
            continue;
        }
        let mut work: Vec<(u32, usize)> = vec![(root, 0)];
        index.insert(root, next);
        low.insert(root, next);
        next += 1;
        stack.push(root);
        on_stack.insert(root);
        while let Some(&(v, i)) = work.last() {
            let s = succ.get(&v).unwrap_or(&none);
            if i < s.len() {
                let w = s[i];
                work.last_mut().unwrap().1 += 1;
                if !index.contains_key(&w) {
                    index.insert(w, next);
                    low.insert(w, next);
                    next += 1;
                    stack.push(w);
                    on_stack.insert(w);
                    work.push((w, 0));
                } else if on_stack.contains(&w) {
                    let l = low[&v].min(index[&w]);
                    low.insert(v, l);
                }
                continue;
            }
            work.pop();
            if let Some(&(parent, _)) = work.last() {
                let l = low[&parent].min(low[&v]);
                low.insert(parent, l);
            }
            if low[&v] == index[&v] {
                let mut members = Vec::new();
                loop {
                    let w = stack.pop().unwrap();
                    on_stack.remove(&w);
                    members.push(w);
                    if w == v {
                        break;
                    }
                }
                let cyclic = members.len() > 1 || self_edge.contains(&v);
                for w in members {
                    out.insert(w, (comp, cyclic));
                }
                comp += 1;
            }
        }
    }
    out
}

/// Saving and cost of every web (by its root), in hundredths of a cycle.
fn price(
    w: &mut Walk<'_>,
    costs: IntCosts,
    mi: usize,
    mut probe: Option<&mut Vec<String>>,
) -> HashMap<u32, (i64, i64)> {
    // The assignment graph of each loop: its own edges and its inner loops'.
    let mut inside: HashMap<u32, Vec<(u32, u32)>> = HashMap::new();
    for &(lp, a, b) in &w.edges {
        let mut l = lp;
        while l != 0 {
            inside.entry(l).or_default().push((a, b));
            l = w.loops[l as usize - 1].0;
        }
    }
    let comps: HashMap<u32, HashMap<u32, (u32, bool)>> =
        inside.iter().map(|(l, e)| (*l, components(e))).collect();
    let mut defs: HashMap<u32, i64> = HashMap::new();
    for &(id, _, depth) in &w.defs {
        *defs.entry(id).or_default() += 8i64.pow(depth);
    }
    let wide: HashSet<u32> = {
        let ids: Vec<u32> = w
            .eligible
            .iter()
            .copied()
            .filter(|id| !w.range[id].within(Iv::I32))
            .collect();
        ids.into_iter().map(|id| w.find(id)).collect()
    };
    let mut out: HashMap<u32, (i64, i64)> = HashMap::new();
    // (web, saving side, double->int, converted local) -> (weight, cost) each.
    let mut conversions: BTreeMap<(u32, bool, bool, u32), Vec<(i64, i64)>> = BTreeMap::new();
    for n in 0..w.events.len() {
        let (id, kind, local, depth) = {
            let e = &w.events[n];
            (e.id, e.kind, e.local, e.depth)
        };
        let on_cycle = {
            let e = &w.events[n];
            let mut found = false;
            let mut l = if e.target == 0 || kind.off_cycle() {
                0
            } else {
                e.lp
            };
            while l != 0 && !found {
                if let Some(c) = comps.get(&l) {
                    if let Some(&(comp, true)) = c.get(&e.target) {
                        found = w.gets[e.gets.0..e.gets.1]
                            .iter()
                            .any(|x| c.get(x).is_some_and(|y| y.0 == comp));
                    }
                }
                l = w.loops[l as usize - 1].0;
            }
            found
        };
        let web = w.find(id);
        let t = costs.table(wide.contains(&web));
        let q = usize::from(!on_cycle);
        let weight = 8i64.pow(depth);
        if let Some(p) = probe.as_deref_mut() {
            p.push(format!(
                "# iev module={mi} web={web} member={id} kind={kind:?} depth={depth} cycle={} local={local}",
                u8::from(on_cycle)
            ));
        }
        let entry = out.entry(web).or_default();
        let (saving, to_int) = match kind {
            Kind::Add => {
                entry.0 += weight * t.add[q];
                continue;
            }
            Kind::Mul => {
                entry.0 += weight * t.mul[q];
                continue;
            }
            Kind::Rem => {
                entry.0 += weight * t.rem[q];
                continue;
            }
            Kind::Lt => {
                entry.0 += weight * t.lt[q];
                continue;
            }
            Kind::Eq => {
                entry.0 += weight * t.eq[q];
                continue;
            }
            Kind::Free => continue,
            Kind::Key | Kind::Bit | Kind::StoreInt => (true, true),
            Kind::IntPartner => (true, false),
            Kind::FromDouble | Kind::Param => (false, true),
            Kind::DoubleOp
            | Kind::DoubleCompare
            | Kind::StoreDouble
            | Kind::Target
            | Kind::Arg
            | Kind::Return
            | Kind::Other
            | Kind::DoubleMerge => (false, false),
        };
        let cost = match kind {
            Kind::Bit => t.bit[q],
            _ if to_int => t.d2i[q],
            _ => t.i2d[q],
        };
        conversions
            .entry((web, saving, to_int, local))
            .or_default()
            .push((weight, cost));
    }
    for ((web, saving, _, local), uses) in conversions {
        let mut total: i64 = uses.iter().map(|(w, c)| w * c).sum();
        // A local is converted once per definition at most.
        if w.eligible.contains(&local) {
            if let Some(&d) = defs.get(&local) {
                let dearest = uses.iter().map(|u| u.1).max().unwrap_or(0);
                total = total.min(d * dearest);
            }
        }
        let entry = out.entry(web).or_default();
        if saving {
            entry.0 += total;
        } else {
            entry.1 += total;
        }
    }
    out
}

/// Decides every web of every module and writes the answer into the
/// members' `rep` (`Rep::I32`, `Rep::I64` or `Rep::F64`). A local outside every web (a
/// captured one, a module-level one) keeps the answer `rep_of` gave it.
/// One module's webs under `bound`: the members' intervals, the members,
/// their union-find and each web's (saving, cost).
struct Solved {
    range: HashMap<u32, Iv>,
    eligible: HashSet<u32>,
    union: HashMap<u32, u32>,
    prices: HashMap<u32, (i64, i64)>,
}

fn find_in(union: &mut HashMap<u32, u32>, x: u32) -> u32 {
    let p = *union.get(&x).unwrap_or(&x);
    if p == x {
        return x;
    }
    let r = find_in(union, p);
    union.insert(x, r);
    r
}

fn solve(
    m: &Module,
    mb: &ModuleBindings,
    bound: Iv,
    costs: IntCosts,
    mi: usize,
    borders: &Borders,
    probe: Option<&mut Vec<String>>,
) -> Option<Solved> {
    let range: HashMap<u32, Iv> = mb
        .locals
        .iter()
        .filter(|(_, b)| !b.other && b.class_ids.is_empty() && b.prims == prim::NUM)
        .filter(|(_, b)| matches!(b.rep, Rep::F64 | Rep::I32))
        .filter_map(|(id, b)| b.int_range.map(|(lo, hi)| (*id, Iv { lo, hi, nz: false })))
        .map(
            |(id, iv)| match wide53() && !iv.is_empty() && !iv.is_top() {
                true => (
                    id,
                    Iv {
                        lo: iv.lo.max(bound.lo),
                        hi: iv.hi.min(bound.hi),
                        nz: false,
                    },
                ),
                false => (id, iv),
            },
        )
        .filter(|(_, iv)| !iv.is_empty() && !iv.is_top() && iv.within(bound))
        .collect();
    if range.is_empty() {
        return None;
    }
    let pairs: HashMap<u32, Iv> = mb
        .locals
        .iter()
        .filter(|(_, b)| pair_partners() && !b.other && b.class_ids.is_empty())
        .filter(|(_, b)| b.prims == prim::NUM | prim::UNDEF)
        .filter_map(|(id, b)| {
            let (lo, hi) = b.int_range.or(b.price_range)?;
            Some((*id, Iv { lo, hi, nz: false }))
        })
        .filter(|(_, iv)| exact(*iv) && iv.within(bound))
        .collect();
    let owner: HashMap<u32, u8> = mb
        .locals
        .iter()
        .filter_map(|(id, b)| b.indexed_owner.as_ref().map(|o| (*id, o.kind)))
        .collect();
    let params_of: HashMap<u32, Vec<u32>> = m
        .classes
        .iter()
        .flat_map(|c| c.methods.iter().chain(c.static_methods.iter()))
        .chain(m.functions.iter())
        .map(|f| (f.id, f.params.iter().map(|p| p.id).collect()))
        .collect();
    let mut eligible: HashSet<u32> = range.keys().copied().collect();
    let (union, prices) = loop {
        let mut w = Walk {
            bound,
            module: mi as u32,
            borders,
            range: &range,
            pairs: &pairs,
            owner: &owner,
            params_of: &params_of,
            eligible: &eligible,
            events: Vec::new(),
            gets: Vec::new(),
            edges: Vec::new(),
            loops: Vec::new(),
            defs: Vec::new(),
            lp: 0,
            depth: 0,
            body: false,
            union: HashMap::new(),
            declared: HashSet::new(),
            captured: HashSet::new(),
        };
        w.stmts(&m.init);
        for f in &m.functions {
            w.function(f, f.is_exported);
        }
        for c in &m.classes {
            let bodies = c
                .constructor
                .iter()
                .chain(&c.methods)
                .chain(c.getters.iter().map(|(_, f)| f))
                .chain(c.setters.iter().map(|(_, f)| f))
                .chain(&c.static_methods);
            for f in bodies {
                w.function(f, true);
            }
        }
        // A member is a local a body declares and no closure captures.
        let keep: HashSet<u32> = eligible
            .iter()
            .copied()
            .filter(|x| w.declared.contains(x) && !w.captured.contains(x))
            .collect();
        if keep.len() == eligible.len() {
            let prices = price(&mut w, costs, mi, probe);
            break (w.union, prices);
        }
        eligible = keep;
    };
    Some(Solved {
        range,
        eligible,
        union,
        prices,
    })
}

pub(crate) fn collect(
    modules: &[(&str, &Module)],
    bindings: &mut [ModuleBindings],
    costs: IntCosts,
    borders: &Borders,
    mut probe: Option<&mut Vec<String>>,
) {
    let edge = i64::from(wide53());
    let bound = Iv {
        lo: WIDE.lo - edge,
        hi: WIDE.hi + edge,
        nz: false,
    };
    for (mi, mb) in bindings.iter_mut().enumerate().take(modules.len()) {
        let m = modules[mi].1;
        let Some(mut s) = solve(m, mb, bound, costs, mi, borders, probe.as_deref_mut()) else {
            continue;
        };
        let mut size: HashMap<u32, u32> = HashMap::new();
        for &x in &s.eligible {
            *size.entry(find_in(&mut s.union, x)).or_default() += 1;
        }
        for (id, b) in mb.locals.iter_mut() {
            if !s.eligible.contains(id) {
                continue;
            }
            let web = find_in(&mut s.union, *id);
            let (saving, cost) = s.prices.get(&web).copied().unwrap_or((0, 0));
            let integer = saving > 0 && saving >= cost;
            let was = b.rep;
            // A member is as wide as its own interval: the web is one
            // decision, the width is each member's.
            b.rep = match (integer, s.range[id].within(Iv::I32)) {
                (false, _) => Rep::F64,
                (true, true) => Rep::I32,
                (true, false) => Rep::I64,
            };
            if wide53() && b.rep == Rep::I64 {
                b.int_range = Some((s.range[id].lo, s.range[id].hi));
            }
            if let Some(p) = probe.as_deref_mut() {
                let (lo, hi) = (s.range[id].lo, s.range[id].hi);
                p.push(format!(
                    "# iweb module={mi} local={id} range=[{lo},{hi}] was={} now={} web={web} members={} saving={saving} cost={cost}",
                    was.name(),
                    b.rep.name(),
                    size[&web],
                ));
            }
        }
    }
}

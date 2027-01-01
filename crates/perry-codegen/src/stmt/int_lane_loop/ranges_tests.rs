use super::*;

const A: u32 = 1; // the string
const B: u32 = 2; // the bound
const C: u32 = 3; // the counter
const X: u32 = 4;
const Y: u32 = 5;

fn get(id: u32) -> Expr {
    Expr::LocalGet(id)
}
fn int(n: i64) -> Expr {
    Expr::Integer(n)
}
fn bin(op: BinaryOp, left: Expr, right: Expr) -> Expr {
    Expr::Binary {
        byte_offset: 0,
        op,
        left: Box::new(left),
        right: Box::new(right),
    }
}
fn set(id: u32, value: Expr) -> Stmt {
    Stmt::Expr(Expr::LocalSet(id, Box::new(value)))
}
fn next() -> Expr {
    Expr::Update {
        id: C,
        op: UpdateOp::Increment,
        prefix: false,
    }
}
fn below(right: Expr) -> Expr {
    Expr::Compare {
        byte_offset: 0,
        op: CompareOp::Lt,
        left: Box::new(get(C)),
        right: Box::new(right),
    }
}
fn member(id: u32, property: &str) -> Expr {
    Expr::PropertyGet {
        object: Box::new(get(id)),
        property: property.to_string(),
        byte_offset: 0,
        byte_end: 0,
    }
}
fn code(index: Expr) -> Expr {
    Expr::Call {
        byte_end: 0,
        callee: Box::new(member(A, "charCodeAt")),
        args: vec![index],
        type_args: Vec::new(),
        byte_offset: 0,
        callee_text: None,
    }
}
/// `for (; c < b; c++) { body }`
fn counted(body: &[Stmt]) -> Option<Plan> {
    plan(&below(get(B)), Some(&next()), body)
}
fn span_of(plan: &Plan, id: u32) -> Span {
    plan.written.iter().find(|(w, _)| *w == id).unwrap().1
}

#[test]
fn a_masked_hash_stays_in_its_masks() {
    // x ^= a.charCodeAt(c), y = 435 * x, x = 65535 & y
    let body = [
        set(X, bin(BinaryOp::BitXor, get(X), code(get(C)))),
        set(Y, bin(BinaryOp::Mul, int(435), get(X))),
        set(X, bin(BinaryOp::BitAnd, int(65535), get(Y))),
    ];
    let plan = counted(&body).expect("provable inside the loop");
    assert_eq!(span_of(&plan, X), Span { lo: 0, hi: 65535 });
    assert_eq!(
        span_of(&plan, Y),
        Span {
            lo: 0,
            hi: 435 * 65535
        }
    );
    assert_eq!(span_of(&plan, C), Span::LENGTH);
    assert_eq!(plan.bound, Bound::Local(B));
    assert_eq!((plan.inputs, plan.indexed), (vec![B], vec![A]));
}

#[test]
fn a_sum_that_can_pass_2_to_the_53_is_refused() {
    let grows = |op, by| {
        counted(&[
            set(X, bin(op, get(X), by)),
            set(Y, bin(BinaryOp::BitOr, get(X), code(get(C)))),
        ])
    };
    assert_eq!(grows(BinaryOp::Add, code(get(C))), None);
    assert_eq!(grows(BinaryOp::Sub, int(1)), None);
    let step = bin(BinaryOp::Add, bin(BinaryOp::Mul, get(X), int(33)), int(1));
    assert_eq!(
        counted(&[
            set(X, step),
            set(Y, bin(BinaryOp::BitOr, get(X), code(get(C))))
        ]),
        None
    );
}

#[test]
fn a_product_past_2_to_the_53_is_refused_and_one_past_2_to_the_32_is_not() {
    let hash = |factor: i64| {
        counted(&[set(
            X,
            bin(
                BinaryOp::UShr,
                bin(
                    BinaryOp::Add,
                    bin(BinaryOp::Mul, get(X), int(factor)),
                    code(get(C)),
                ),
                int(0),
            ),
        )])
    };
    assert_eq!(
        span_of(&hash(33).unwrap(), X),
        Span {
            lo: 0,
            hi: i64::from(u32::MAX)
        }
    );
    // 4294967295 * 16777619 is not an exact Number.
    assert_eq!(hash(16_777_619), None);
}

#[test]
fn a_product_that_can_be_negative_zero_is_refused() {
    let times = |factor: i64| {
        counted(&[set(
            X,
            bin(
                BinaryOp::BitOr,
                bin(BinaryOp::Mul, get(C), int(factor)),
                code(get(C)),
            ),
        )])
    };
    assert_eq!(times(-1), None);
    assert!(times(3).is_some());
}

#[test]
fn an_index_is_the_counter_that_the_condition_tested() {
    let read = |index| [set(X, bin(BinaryOp::BitXor, get(X), code(index)))];
    assert!(counted(&read(get(C))).is_some());
    assert_eq!(counted(&read(bin(BinaryOp::Add, get(C), int(1)))), None);
    assert_eq!(counted(&read(get(X))), None);
    // c++ in front of the read, and a second read after `c++`.
    let mut late = vec![Stmt::Expr(next())];
    late.extend(read(get(C)));
    assert_eq!(counted(&late), None);
    let mut twice = read(next()).to_vec();
    assert!(plan(&below(get(B)), None, &twice).is_some());
    twice.extend(read(next()));
    assert_eq!(plan(&below(get(B)), None, &twice), None);
    // A counter that goes down reaches -1.
    let down = Expr::Update {
        id: C,
        op: UpdateOp::Decrement,
        prefix: false,
    };
    assert_eq!(plan(&below(get(B)), Some(&down), &read(get(C))), None);
}

#[test]
fn a_string_that_the_loop_writes_or_reads_otherwise_is_refused() {
    let read = set(X, bin(BinaryOp::BitXor, get(X), code(get(C))));
    assert_eq!(counted(&[read.clone(), set(A, get(X))]), None);
    assert_eq!(counted(&[read.clone(), set(Y, get(A))]), None);
    assert_eq!(counted(&[read.clone(), set(B, get(X))]), None);
    let own = plan(&below(member(A, "length")), Some(&next()), &[read]).unwrap();
    assert_eq!((own.bound, own.inputs), (Bound::Length(A), vec![]));
}

#[test]
fn a_branch_joins_both_ways_and_other_code_is_refused() {
    let branch = |then_branch, else_branch| {
        counted(&[Stmt::If {
            condition: Expr::Compare {
                byte_offset: 0,
                op: CompareOp::Eq,
                left: Box::new(code(get(C))),
                right: Box::new(int(47)),
            },
            then_branch,
            else_branch,
        }])
    };
    let both = branch(vec![set(X, int(9))], Some(vec![set(X, int(-4))])).unwrap();
    assert_eq!(span_of(&both, X), Span { lo: -4, hi: 9 });
    assert_eq!(branch(vec![Stmt::Break], None), None);
    assert_eq!(branch(vec![set(X, Expr::Number(0.5))], None), None);
    assert_eq!(branch(vec![set(X, Expr::Number(-0.0))], None), None);
}

/// `x = (x + a.charCodeAt(c)) op by`, whose ordinary loop is integer code.
#[test]
fn an_ascii_string_gets_a_copy_where_the_ordinary_loop_is_no_integer_code() {
    let hash = |index, op, by| {
        let sum = bin(BinaryOp::Add, get(X), code(index));
        set(X, bin(op, sum, int(by)))
    };
    let ascii = |plan: Option<Plan>| plan.expect("provable").ascii;
    for (op, by) in [
        (BinaryOp::BitOr, 0),
        (BinaryOp::BitAnd, 0xffffff),
        (BinaryOp::UShr, 0),
    ] {
        let read = hash(get(C), op, by);
        assert!(!ascii(counted(std::slice::from_ref(&read))), "{op:?}");
        let body = [read, Stmt::Expr(next())];
        assert!(!ascii(plan(&below(get(B)), None, &body)), "{op:?}");
        // `a.charCodeAt(c++)`
        let body = [hash(next(), op, by)];
        assert!(ascii(plan(&below(get(B)), None, &body)), "{op:?}");
    }
    // y = x * factor, x = (y ^ a.charCodeAt(c)) & 65535
    let product = |factor| {
        let mixed = bin(BinaryOp::BitXor, get(Y), code(get(C)));
        counted(&[
            set(Y, bin(BinaryOp::Mul, get(X), int(factor))),
            set(X, bin(BinaryOp::BitAnd, mixed, int(65535))),
        ])
    };
    assert!(!ascii(product(435)));
    assert!(ascii(product(1 << 20)));
    // The value is wide only between two writes.
    assert!(ascii(counted(&[
        set(X, bin(BinaryOp::Mul, code(get(C)), int(1 << 20))),
        set(X, bin(BinaryOp::BitAnd, get(X), int(65535))),
    ])));
}

#[test]
fn a_loop_that_reads_no_character_is_refused() {
    let step = bin(BinaryOp::Add, bin(BinaryOp::Mul, get(X), int(33)), get(C));
    let body = [set(X, bin(BinaryOp::BitAnd, step, int(0xffffff)))];
    assert_eq!(counted(&body), None);
    assert_eq!(
        plan(&below(member(A, "length")), Some(&next()), &body),
        None
    );
}

/// Every operator's interval holds what JavaScript computes, on the ends of
/// the operands and beside them.
#[test]
fn an_operator_stays_in_its_interval() {
    fn to_int32(n: i64) -> i32 {
        n as i32
    }
    let ends = [
        -EXACT,
        -(1 << 33),
        i64::from(i32::MIN),
        -65536,
        -1,
        0,
        1,
        31,
        127,
        65535,
        i64::from(i32::MAX),
        i64::from(u32::MAX),
        EXACT,
    ];
    let ops = [
        BinaryOp::Add,
        BinaryOp::Sub,
        BinaryOp::Mul,
        BinaryOp::BitAnd,
        BinaryOp::BitOr,
        BinaryOp::BitXor,
        BinaryOp::Shl,
        BinaryOp::Shr,
        BinaryOp::UShr,
    ];
    let spans: Vec<Span> = ends
        .iter()
        .flat_map(|lo| ends.iter().filter_map(|hi| Span::new(*lo, *hi)))
        .collect();
    let inside = |s: Span| {
        ends.iter()
            .flat_map(|n| [n - 1, *n, n + 1])
            .filter(move |n| s.lo <= *n && *n <= s.hi)
            .collect::<Vec<i64>>()
    };
    for op in ops {
        for l in &spans {
            for r in &spans {
                let Some(out) = binary(op, *l, *r) else {
                    continue;
                };
                for a in inside(*l) {
                    for b in inside(*r) {
                        let (x, y) = (to_int32(a), to_int32(b));
                        let count = (y & 31) as u32;
                        let exact = match op {
                            BinaryOp::Add => a + b,
                            BinaryOp::Sub => a - b,
                            BinaryOp::Mul => a * b,
                            BinaryOp::BitAnd => i64::from(x & y),
                            BinaryOp::BitOr => i64::from(x | y),
                            BinaryOp::BitXor => i64::from(x ^ y),
                            BinaryOp::Shl => i64::from(x.wrapping_shl(count)),
                            BinaryOp::Shr => i64::from(x >> count),
                            _ => i64::from((x as u32) >> count),
                        };
                        assert!(
                            out.lo <= exact && exact <= out.hi,
                            "{a} {op:?} {b} = {exact}, not in {out:?} of {l:?} and {r:?}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn a_literal_is_an_exact_integer_or_none() {
    for n in [0, EXACT, -EXACT] {
        assert_eq!(integer_literal(&int(n)), Some(n));
    }
    for n in [EXACT + 1, -EXACT - 1, i64::MAX, i64::MIN] {
        assert_eq!(integer_literal(&int(n)), None);
    }
    for f in [-0.0, 0.5, f64::NAN, f64::INFINITY] {
        assert_eq!(integer_literal(&Expr::Number(f)), None);
    }
}

/// The reads of a loop can go back and jump, if the counter does.
#[test]
fn a_counter_may_step_back_or_jump() {
    let hash = set(
        X,
        bin(
            BinaryOp::BitAnd,
            bin(BinaryOp::Add, get(X), code(get(C))),
            int(0xffff),
        ),
    );
    let back = bin(BinaryOp::Sub, get(C), int(1));
    let jump = bin(BinaryOp::Add, bin(BinaryOp::Mul, get(C), int(7)), int(3));
    for (step, mask) in [(back, 65535), (jump, 1023)] {
        let step = set(C, bin(BinaryOp::BitAnd, step, int(mask)));
        let plan = plan(&below(member(A, "length")), None, &[hash.clone(), step]);
        assert!(plan.is_some(), "{mask}");
    }
}

// Calls every function of `calc.ts`. The structs, constants and functions
// are written by hand from `calc.h`.
// usage: caller one|threads <rounds> <adds>
#![allow(non_snake_case)]

use std::mem::{offset_of, size_of};
use std::sync::Mutex;
use std::time::Instant;

const SLOTS: usize = 59;
const THREADS: usize = 16;
const NAMES: &str =
    "addU8:u addU16:u addU32:u subI8:i subI16:i subI32:i mulU64:u squareU64:u subI64:i lowI64:i \
scaleF32:f distance:f negateTrue:u negateFalse:u isOdd:u limit:u LIMIT:u MASK:u HALF:f \
rowC:u rowD:u rowSum3:f rowA:u rowB:u rowC2:u rowD2:u rowE:i rowF:i rowG:i rowH:i rowI:f \
rowJ:f rowOk:u rowSum:f rowWide:u rowLow:i stackSize:u stackSum:f stackTop:i stackNext:i \
pop1:i pop2:i stackSum2:f sizeNull:u size:u square0:u square63:u bytesSum:u byte0:u \
byte255:u pointsMove:f pointX:f pointY:f pointId:u added:u seriesCount:u seriesRoom:u \
seriesLast:u seriesTotal:f";

#[repr(C)]
struct Point {
    x: f64,
    y: f64,
    id: u32,
}

#[repr(C)]
struct Item {
    value: i32,
    next: *mut Item,
}

#[repr(C)]
struct Stack {
    top: *mut Item,
    size: u32,
}

#[repr(C)]
struct Row {
    a: u8,
    b: u16,
    c: u32,
    d: u64,
    e: i8,
    f: i16,
    g: i32,
    h: i64,
    i: f32,
    j: f64,
    ok: bool,
}

#[repr(C)]
struct ArrayU32 {
    data: *mut u32,
    length: u32,
}

#[repr(C)]
struct Series {
    values: ArrayU32,
    count: u32,
}

// The numbers at the end of the header: where it puts every field.
const _: () = {
    assert!(size_of::<ArrayU32>() == 16 && offset_of!(ArrayU32, length) == 8);
    assert!(size_of::<Point>() == 24 && offset_of!(Point, y) == 8 && offset_of!(Point, id) == 16);
    assert!(size_of::<Item>() == 16 && offset_of!(Item, next) == 8);
    assert!(size_of::<Stack>() == 16 && offset_of!(Stack, size) == 8);
    assert!(size_of::<Row>() == 56 && offset_of!(Row, b) == 2 && offset_of!(Row, c) == 4);
    assert!(offset_of!(Row, d) == 8 && offset_of!(Row, e) == 16 && offset_of!(Row, f) == 18);
    assert!(offset_of!(Row, g) == 20 && offset_of!(Row, h) == 24 && offset_of!(Row, i) == 32);
    assert!(offset_of!(Row, j) == 40 && offset_of!(Row, ok) == 48);
    assert!(size_of::<Series>() == 24 && offset_of!(Series, count) == 16);
};

// The constants of the header; a library does not hold them.
const LIMIT: u32 = 64;
const MASK: u64 = 18446744073709551615;
const HALF: f64 = 0.5;

extern "C" {
    fn addU8(a: u8, b: u8) -> u8;
    fn addU16(a: u16, b: u16) -> u16;
    fn addU32(a: u32, b: u32) -> u32;
    fn subI8(a: i8, b: i8) -> i8;
    fn subI16(a: i16, b: i16) -> i16;
    fn subI32(a: i32, b: i32) -> i32;
    fn mulU64(a: u64, b: u64) -> u64;
    fn subI64(a: i64, b: i64) -> i64;
    fn scaleF32(x: f32, by: f32) -> f32;
    fn distance(a: f64, b: f64) -> f64;
    fn negate(x: bool) -> bool;
    fn isOdd(x: u32) -> bool;
    fn limit() -> u32;
    fn rowNew(seed: u32) -> *mut Row;
    fn rowStep(row: *mut Row);
    fn rowSum(row: *mut Row) -> f64;
    fn rowWide(row: *mut Row) -> u64;
    fn rowLow(row: *mut Row) -> i64;
    fn rowFree(row: *mut Row);
    fn stackNew() -> *mut Stack;
    fn stackPush(stack: *mut Stack, value: i32);
    fn stackPop(stack: *mut Stack) -> i32;
    fn stackSum(stack: *mut Stack) -> f64;
    fn stackSize(stack: *mut Stack) -> u32;
    fn stackFree(stack: *mut Stack);
    fn fillSquares(out: *mut u32, out_length: u32, from: u32);
    fn fillBytes(out: *mut u8, out_length: u32, seed: u32) -> u32;
    fn pointsMove(points: *mut Point, points_length: u32, by: f64) -> f64;
    fn seriesNew(room: u32) -> *mut Series;
    fn seriesAdd(series: *mut Series, value: u32) -> bool;
    fn seriesTotal(series: *mut Series) -> f64;
    fn seriesFree(series: *mut Series);
    fn countAdd(by: u32) -> u32;
    fn countRead() -> u32;
}

fn f(x: f64) -> u64 {
    x.to_bits()
}

fn i(x: i64) -> u64 {
    x as u64
}

/// What one round of calls returns, as 64-bit patterns. Every object and
/// array of a round is its own.
fn work(s: u32) -> [u64; SLOTS] {
    let mut r = Vec::with_capacity(SLOTS);
    unsafe {
        r.push(addU8(200, (100 + s) as u8) as u64);
        r.push(addU16(65535, (2 + s) as u16) as u64);
        r.push(addU32(4294967295, 7 + s) as u64);
        r.push(i(subI8(-128, (1 + s) as i8) as i64));
        r.push(i(subI16(-32768, (1 + s) as i16) as i64));
        r.push(i(subI32(i32::MIN, (1 + s) as i32) as i64));
        r.push(mulU64(u64::MAX, 3 + s as u64));
        r.push(mulU64(3000000019 + s as u64, 3000000019));
        r.push(i(subI64(-9223372036854775807, 1)));
        r.push(i(subI64(5 + s as i64, 9007199254740993)));
        r.push(f(scaleF32(0.1, (3 + s) as f32) as f64));
        r.push(f(distance((3 + s) as f64, 4.0)));
        r.push(negate(true) as u64);
        r.push(negate(false) as u64);
        r.push(isOdd(7 + s) as u64);
        r.push(limit() as u64);
        r.push(LIMIT as u64);
        r.push(MASK);
        r.push(f(HALF));

        let row = rowNew(1000 + s);
        r.push((*row).c as u64);
        r.push((*row).d);
        for _ in 0..3 {
            rowStep(row);
        }
        r.push(f(rowSum(row)));
        (*row).c = 4000000000 - s;
        (*row).e = -7;
        (*row).d = MASK - s as u64;
        (*row).h = i64::MIN + s as i64;
        (*row).i = 2.5;
        (*row).j = -0.125;
        (*row).ok = false;
        rowStep(row);
        r.push((*row).a as u64);
        r.push((*row).b as u64);
        r.push((*row).c as u64);
        r.push((*row).d);
        r.push(i((*row).e as i64));
        r.push(i((*row).f as i64));
        r.push(i((*row).g as i64));
        r.push(i((*row).h));
        r.push(f((*row).i as f64));
        r.push(f((*row).j));
        r.push((*row).ok as u64);
        r.push(f(rowSum(row)));
        r.push(rowWide(row));
        r.push(i(rowLow(row)));
        rowFree(row);

        let stack = stackNew();
        for k in 0..100 {
            stackPush(stack, k * 37 - 1000 + s as i32);
        }
        r.push((*stack).size as u64);
        r.push(f(stackSum(stack)));
        r.push(i((*(*stack).top).value as i64));
        r.push(i((*(*(*stack).top).next).value as i64));
        (*(*(*stack).top).next).value = -5;
        r.push(i(stackPop(stack) as i64));
        r.push(i(stackPop(stack) as i64));
        r.push(f(stackSum(stack)));
        r.push(stackSize(std::ptr::null_mut()) as u64);
        r.push(stackSize(stack) as u64);
        stackFree(stack);

        let mut squares = [0u32; 64];
        fillSquares(squares.as_mut_ptr(), 64, 65530 + s);
        r.push(squares[0] as u64);
        r.push(squares[63] as u64);
        let mut bytes = [0u8; 256];
        r.push(fillBytes(bytes.as_mut_ptr(), 256, 12345 + s) as u64);
        r.push(bytes[0] as u64);
        r.push(bytes[255] as u64);
        let mut points: Vec<Point> = (0..8)
            .map(|k| Point {
                x: k as f64,
                y: (2 * k) as f64 + 0.5,
                id: 99,
            })
            .collect();
        r.push(f(pointsMove(points.as_mut_ptr(), 8, 0.25 + s as f64)));
        r.push(f(points[7].x));
        r.push(f(points[7].y));
        r.push(points[7].id as u64);

        let series = seriesNew(16);
        let mut added = 0;
        for k in 0..20 {
            if seriesAdd(series, 1000003 * k + s) {
                added += 1;
            }
        }
        r.push(added);
        r.push((*series).count as u64);
        r.push((*series).values.length as u64);
        let values = std::slice::from_raw_parts_mut((*series).values.data, 16);
        r.push(values[15] as u64);
        values[0] = 4294967295;
        r.push(f(seriesTotal(series)));
        seriesFree(series);
    }
    r.try_into().expect("the number of results")
}

/// Adds to the counter of the library on 16 threads at once, under a lock or
/// without one.
fn add_on_all_threads(adds: u64, lock: Option<&Mutex<()>>) {
    std::thread::scope(|scope| {
        for t in 0..THREADS as u32 {
            scope.spawn(move || {
                for _ in 0..adds {
                    let _held = lock.map(|lock| lock.lock().unwrap());
                    unsafe { countAdd(t + 1) };
                }
            });
        }
    });
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mode = args[1].as_str();
    let rounds: u64 = args[2].parse().expect("rounds");
    let adds: u64 = args[3].parse().expect("adds");

    let expected: Vec<[u64; SLOTS]> = (0..THREADS as u32).map(work).collect();
    for (name, value) in NAMES.split(' ').zip(expected[0]) {
        let (name, kind) = name.split_once(':').expect("a kind");
        match kind {
            "u" => println!("{name} {value}"),
            "i" => println!("{name} {}", value as i64),
            _ => println!("{name} {value:016x}"),
        }
    }
    let mut digest: u64 = 0xcbf29ce484222325;
    for value in expected.iter().flatten() {
        digest = (digest ^ value).wrapping_mul(0x100000001b3);
    }
    println!("digest {digest}");
    unsafe {
        println!("countAdd {}", countAdd(5));
        println!("countAdd {}", countAdd(7));
        println!("countRead {}", countRead());
    }
    if mode == "one" {
        return;
    }
    if mode == "unguarded" {
        let before = unsafe { countRead() } as u64;
        add_on_all_threads(adds, None);
        let all = before + adds * (THREADS * (THREADS + 1) / 2) as u64;
        println!("unguarded {} of {all}", unsafe { countRead() });
        return;
    }

    let begin = Instant::now();
    // Each thread repeats the round of its seed until a result is not a
    // single thread's.
    let runs: Vec<(Instant, Instant, Option<u64>)> = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..THREADS)
            .map(|t| {
                let expected = &expected[t];
                scope.spawn(move || {
                    let start = Instant::now();
                    let failed = (0..rounds).find(|_| work(t as u32) != *expected);
                    (start, Instant::now(), failed)
                })
            })
            .collect();
        threads
            .into_iter()
            .map(|thread| thread.join().unwrap())
            .collect()
    });
    let last_start = runs.iter().map(|run| run.0).max().unwrap_or(begin);
    let first_end = runs.iter().map(|run| run.1).min().unwrap_or(begin);
    for (t, run) in runs.iter().enumerate() {
        if let Some(round) = run.2 {
            println!("thread {t} differs in round {round}");
        }
    }
    if runs.iter().all(|run| run.2.is_none()) {
        println!("threads {THREADS} agree");
    }
    let lock = Mutex::new(());
    add_on_all_threads(adds, Some(&lock));
    println!("shared {}", unsafe { countRead() });
    let together = first_end.saturating_duration_since(last_start);
    println!("together {}", together.as_millis());
}

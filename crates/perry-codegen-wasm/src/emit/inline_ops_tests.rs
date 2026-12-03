//! Tests for the inline Wasm NaN-box helpers (`$rt_is_null_or_undefined`,
//! `$rt_is_truthy`, `$rt_js_strict_eq`, `$rt_js_add`) and structural Wasm
//! bytecode verification that the three predicates emit zero `mem_call_i32`.

use super::run_web_source_then;

#[test]
fn inline_is_truthy_covers_all_nanbox_tags_and_edges() {
    assert_eq!(
        run_web_source_then(
            r#"
function truthyIf(x: any): number {
  if (x) return 1;
  return 0;
}
function truthyNot(x: any): number {
  return !x ? 0 : 1;
}
function truthyCond(x: any): number {
  return x ? 1 : 0;
}
function truthyWhile(x: any): number {
  let runs = 0;
  while (x) {
    runs = runs + 1;
    break;
  }
  return runs;
}
function truthyDoWhile(x: any): number {
  let runs = 0;
  do {
    runs = runs + 1;
    if (runs > 1) break;
  } while (x);
  return runs - 1;
}
function truthyFor(x: any): number {
  let runs = 0;
  for (; x; ) {
    runs = runs + 1;
    break;
  }
  return runs;
}
function truthyLogical(x: any): number {
  const andRes = (x && 1) === 1 ? 1 : 0;
  const orRes = (x || 0) === 0 ? 0 : 1;
  return andRes === orRes ? andRes : -1;
}

const BI: any = (globalThis as any).BigInt;
const Sym: any = (globalThis as any).Symbol;
const samples: any[] = [
  0, -0, NaN, Infinity, -Infinity, 5e-324, -1, 42,
  "", "a", "0",
  false, true, null, undefined,
  BI(0), BI(1), BI(-1),
  {}, [], () => {}, Sym("t"),
];
const out: number[] = [];
for (let idx = 0; idx < samples.length; idx++) {
  const val = samples[idx];
  const a = truthyIf(val);
  const b = truthyNot(val);
  const c = truthyCond(val);
  const d = truthyWhile(val);
  const e = truthyDoWhile(val);
  const f = truthyFor(val);
  const g = truthyLogical(val);
  if (a !== b || a !== c || a !== d || a !== e || a !== f || a !== g) {
    console.log("MISMATCH at " + idx + ": " + a + b + c + d + e + f + g);
  }
  out.push(a);
}
console.log(out.join(","));
(globalThis as any).__truthyIf = truthyIf;
"#,
            r#"
const rawTruthy = wasmInstance.exports.__indirect_function_table.get(globalThis.__truthyIf.funcIdx);
const expectRaw = (label, bits, expected) => {
  const got = __bitsToJsValue(rawTruthy(bits));
  if (got !== expected) throw new Error(label + ": expected " + expected + " got " + got);
};
const int32Bits = (n) => (INT32_TAG << 48n) | BigInt(n >>> 0);
expectRaw("+0", 0x0000_0000_0000_0000n, 0);
expectRaw("-0", 0x8000_0000_0000_0000n, 0);
expectRaw("+NaN", 0x7FF8_0000_0000_0000n, 0);
expectRaw("-NaN", 0xFFF8_0000_0000_0000n, 0);
expectRaw("+Inf", 0x7FF0_0000_0000_0000n, 1);
expectRaw("-Inf", 0xFFF0_0000_0000_0000n, 1);
expectRaw("INT32_TAG(0)", int32Bits(0), 0);
expectRaw("INT32_TAG(1)", int32Bits(1), 1);
expectRaw("INT32_TAG(-1)", int32Bits(-1), 1);
expectRaw("INT32_TAG(INT32_MIN)", int32Bits(-2147483648), 1);
expectRaw("TAG_UNDEFINED", TAG_UNDEFINED, 0);
expectRaw("TAG_NULL", TAG_NULL, 0);
expectRaw("TAG_FALSE", TAG_FALSE, 0);
expectRaw("TAG_TRUE", TAG_TRUE, 1);
expectRaw("empty string", __jsValueToBits(""), 0);
expectRaw("non-empty string", __jsValueToBits("a"), 1);
expectRaw("0n", __jsValueToBits(0n), 0);
expectRaw("1n", __jsValueToBits(1n), 1);
expectRaw("object", __jsValueToBits({}), 1);
expectRaw("symbol", __jsValueToBits(Symbol("s")), 1);
// Simulate an IsHTMLDDA (document.all) falsy handle and verify handle_is_truthy
// evaluates JS truthiness rather than treating every POINTER_TAG as truthy.
const falsyHandleId = nextHandleId++;
handleStore.set(falsyHandleId, false);
expectRaw("falsy handle (IsHTMLDDA sim)", (POINTER_TAG << 48n) | BigInt(falsyHandleId), 0);
const rt = buildImports().rt;
if (rt.handle_is_truthy(falsyHandleId) !== 0) throw new Error("handle_is_truthy falsy failed");
if (rt.handle_is_truthy(9999999) !== 0) throw new Error("handle_is_truthy missing failed");
console.log("raw-ok");
"#
        ),
        "0,0,0,1,1,1,1,1,0,1,1,0,1,0,0,0,1,1,1,1,1,1\nraw-ok"
    );
}

#[test]
fn inline_js_strict_eq_covers_all_nanbox_tags_and_edges() {
    assert_eq!(
        run_web_source_then(
            r#"
function eq(a: any, b: any): boolean { return a === b; }
function ne(a: any, b: any): boolean { return a !== b; }
function sw(x: any): string {
  switch (x) {
    case 0: return "zero";
    case "ab": return "ab";
    case null: return "null";
    case undefined: return "undef";
    default: return "other";
  }
}

const BI: any = (globalThis as any).BigInt;
const obj = { k: 1 };
const dynAb = "a" + "b";
const dynAc = "a" + "c";
const pairs: [string, any, any, boolean][] = [
  ["+0===-0", 0, -0, true],
  ["NaN===NaN", NaN, NaN, false],
  ["Inf===Inf", Infinity, Infinity, true],
  ["Inf===-Inf", Infinity, -Infinity, false],
  ["dynStr eq", dynAb, "ab", true],
  ["dynStr ne", dynAc, "ab", false],
  ["obj same", obj, obj, true],
  ["obj diff", {}, {}, false],
  ["null===undef", null, undefined, false],
  ["null===null", null, null, true],
  ["undef===undef", undefined, undefined, true],
  ["true===1", true, 1, false],
  ["false===0", false, 0, false],
  ["str===num", "1", 1, false],
  ["333n===333n", BI(333), BI(333), true],
  ["333n===334n", BI(333), BI(334), false],
  ["0n===0", BI(0), 0, false],
];
for (let idx = 0; idx < pairs.length; idx++) {
  const entry = pairs[idx];
  const label = entry[0];
  const lhs = entry[1];
  const rhs = entry[2];
  const expected = entry[3];
  if (eq(lhs, rhs) !== expected || ne(lhs, rhs) !== !expected) {
    console.log("FAIL " + label);
  }
}
console.log([sw(-0), sw(dynAb), sw(null), sw(undefined), sw(42)].join(","));
(globalThis as any).__eq = eq;
(globalThis as any).__ne = ne;
"#,
            r#"
const rawEq = wasmInstance.exports.__indirect_function_table.get(globalThis.__eq.funcIdx);
const rawNe = wasmInstance.exports.__indirect_function_table.get(globalThis.__ne.funcIdx);
const check = (label, a, b, expected) => {
  const eqRes = __bitsToJsValue(rawEq(a, b));
  const neRes = __bitsToJsValue(rawNe(a, b));
  if (eqRes !== expected || neRes !== !expected) {
    throw new Error(label + ": eq=" + eqRes + " ne=" + neRes + " expected=" + expected);
  }
};
const int32Bits = (n) => (INT32_TAG << 48n) | BigInt(n >>> 0);
const f64Bits = (n) => __jsValueToBits(n);
check("INT32(0) === +0.0", int32Bits(0), f64Bits(0), true);
check("INT32(0) === -0.0", int32Bits(0), 0x8000_0000_0000_0000n, true);
check("-0.0 === INT32(0)", 0x8000_0000_0000_0000n, int32Bits(0), true);
check("INT32(42) === 42.0", int32Bits(42), f64Bits(42), true);
check("INT32(-1) === -1.0", int32Bits(-1), f64Bits(-1), true);
check("INT32_MIN === f64", int32Bits(-2147483648), f64Bits(-2147483648), true);
check("INT32(42) === INT32(42)", int32Bits(42), int32Bits(42), true);
check("INT32(42) === INT32(43)", int32Bits(42), int32Bits(43), false);
check("INT32(0) === false", int32Bits(0), TAG_FALSE, false);
check("INT32(0) === null", int32Bits(0), TAG_NULL, false);
check("INT32(0) === undefined", int32Bits(0), TAG_UNDEFINED, false);
check("-NaN === -NaN", 0xFFF8_0000_0000_0000n, 0xFFF8_0000_0000_0000n, false);
check("+NaN === -NaN", 0x7FF8_0000_0000_0000n, 0xFFF8_0000_0000_0000n, false);
// Distinct handle IDs wrapping equal BigInts must compare strictly equal.
const bi1 = __jsValueToBits(333n);
const bi2 = __jsValueToBits(333n);
const bi3 = __jsValueToBits(334n);
if (bi1 === bi2) throw new Error("expected distinct handle IDs for separate BigInt boxes");
check("distinct handle 333n === 333n", bi1, bi2, true);
check("distinct handle 333n === 334n", bi1, bi3, false);
// Distinct string IDs with same and different contents.
const s1 = __jsValueToBits("hello");
const s2 = __jsValueToBits("hello");
const s3 = __jsValueToBits("world");
if (s1 === s2) throw new Error("expected distinct string IDs");
check("distinct string id same", s1, s2, true);
check("distinct string id diff", s1, s3, false);
console.log("raw-eq-ok");
"#
        ),
        "zero,ab,null,undef,other\nraw-eq-ok"
    );
}

#[test]
fn inline_is_null_or_undefined_nullish_coalescing_edges() {
    assert_eq!(
        run_web_source_then(
            r#"
let rhsCalls = 0;
function fallback(): string {
  rhsCalls = rhsCalls + 1;
  return "FB";
}
function coalesce(x: any): any {
  return x ?? fallback();
}
const BI: any = (globalThis as any).BigInt;
const rNull = coalesce(null);
const rUndef = coalesce(undefined);
const rFalse = coalesce(false);
const rZero = coalesce(0);
const rNegZero = coalesce(-0);
const rEmpty = coalesce("");
const rNaN = coalesce(NaN);
const rBigZero = coalesce(BI(0));
console.log([
  rNull,
  rUndef,
  String(rFalse),
  String(rZero),
  Object.is(rNegZero, -0),
  "'" + rEmpty + "'",
  Number.isNaN(rNaN),
  String(rBigZero),
  rhsCalls,
].join("|"));
(globalThis as any).__coalesce = coalesce;
"#,
            r#"
const rawCoalesce = wasmInstance.exports.__indirect_function_table.get(globalThis.__coalesce.funcIdx);
const int32Zero = (INT32_TAG << 48n) | 0n;
if (rawCoalesce(int32Zero) !== int32Zero) throw new Error("INT32_TAG(0) ?? should keep lhs");
if (rawCoalesce(TAG_FALSE) !== TAG_FALSE) throw new Error("false ?? should keep lhs");
if (__bitsToJsValue(rawCoalesce(TAG_NULL)) !== "FB") throw new Error("null ?? should fallback");
if (__bitsToJsValue(rawCoalesce(TAG_UNDEFINED)) !== "FB") throw new Error("undefined ?? should fallback");
if (BigInt.asUintN(64, rawCoalesce(0xFFF8_0000_0000_0000n)) !== 0xFFF8_0000_0000_0000n) throw new Error("-NaN ?? should keep lhs");
console.log("raw-coalesce-ok");
"#
        ),
        "FB|FB|false|0|true|''|true|0|2\nraw-coalesce-ok"
    );
}

#[test]
fn inline_js_add_fast_path_slow_path_and_exceptions() {
    assert_eq!(
        run_web_source_then(
            r#"
function add(a: any, b: any): any {
  return a + b;
}
function sink(a: any, b: any): any {
  return a;
}
const BI: any = (globalThis as any).BigInt;
// Pure numeric fast path
console.log([
  add(1, 2),
  add(0.1, 0.2) > 0.3 && add(0.1, 0.2) < 0.300000000000001,
  Object.is(add(-0, -0), -0),
  Number.isNaN(add(NaN, 1)),
  Number.isNaN(add(Infinity, -Infinity)),
].join(","));
// Slow path: strings, coercions, object valueOf (including re-entrant Wasm), BigInt+BigInt
class BoxSimple { valueOf(): number { return 10; } }
class BoxReentrant { valueOf(): number { return add(1, 2); } }
class BoxBoom { valueOf(): number { throw "boom"; } }
const objSimple = new BoxSimple();
const objReentrant = new BoxReentrant();
const Fn: any = (globalThis as any).Function;
const hostBoom = Fn("return { valueOf() { throw 'host-boom'; } }")();
console.log([
  add("a", "b"),
  add("n=", 42),
  add(42, "px"),
  add(null, 1),
  add(true, 1),
  Number.isNaN(add(undefined, 1)),
  add(objSimple, 5),
  add(objReentrant, 4),
  String(add(BI(10), BI(20))),
].join(","));
// Slow-path exceptions must be caught by try/catch and preserve stack frames
let caughtBigInt = "";
try {
  add(BI(1), 1);
} catch (err: any) {
  caughtBigInt = err instanceof TypeError ? "TypeError" : String(err);
}
let caughtValueOf = "";
try {
  add(new BoxBoom(), 1);
} catch (err: any) {
  caughtValueOf = String(err);
}
let caughtHostValueOf = "";
try {
  add(hostBoom, 1);
} catch (err: any) {
  caughtHostValueOf = String(err);
}
let caughtNestedFrame = "";
try {
  sink(add(BI(1), 1), 99);
} catch (err: any) {
  caughtNestedFrame = err instanceof TypeError ? "TypeError" : String(err);
}
console.log([caughtBigInt, caughtValueOf, caughtHostValueOf, caughtNestedFrame, add(7, 8)].join(","));
(globalThis as any).__add = add;
"#,
            r#"
const rawAdd = wasmInstance.exports.__indirect_function_table.get(globalThis.__add.funcIdx);
const int32Bits = (n) => (INT32_TAG << 48n) | BigInt(n >>> 0);
const f64Bits = (n) => __jsValueToBits(n);
// Watch the mem_call arg-stack frame at 0x10000 to prove pure numeric additions
// stay entirely inside Wasm without touching linear memory or mem_call("js_add").
const scratchU64 = new BigUint64Array(wasmMemory.buffer, 0x10000, 2);
const SENTINEL_0 = 0x1122_3344_5566_7788n;
const SENTINEL_1 = 0x8877_6655_4433_2211n;
scratchU64[0] = SENTINEL_0;
scratchU64[1] = SENTINEL_1;
if (__bitsToJsValue(rawAdd(f64Bits(1.5), f64Bits(2.5))) !== 4) throw new Error("1.5+2.5");
if (__bitsToJsValue(rawAdd(int32Bits(5), f64Bits(2.5))) !== 7.5) throw new Error("int32+f64");
if (__bitsToJsValue(rawAdd(f64Bits(2.5), int32Bits(-1))) !== 1.5) throw new Error("f64+int32");
if (__bitsToJsValue(rawAdd(int32Bits(2147483647), int32Bits(1))) !== 2147483648) throw new Error("int32 overflow to f64");
if (!Number.isNaN(__bitsToJsValue(rawAdd(0xFFF8_0000_0000_0000n, f64Bits(1))))) throw new Error("-NaN+1");
if (scratchU64[0] !== SENTINEL_0 || scratchU64[1] !== SENTINEL_1) {
  throw new Error("numeric fast path unexpectedly touched mem_call arg stack");
}
// String addition must take the slow path through the 0x10000 mem_call frame.
if (__bitsToJsValue(rawAdd(__jsValueToBits("x"), int32Bits(7))) !== "x7") throw new Error("x+int32(7)");
if (scratchU64[0] === SENTINEL_0 && scratchU64[1] === SENTINEL_1) {
  throw new Error("expected string addition to take slow mem_call path");
}
console.log("fast-path-verified");
"#
        ),
        "3,true,true,true,true\nab,n=42,42px,1,2,true,15,7,30\nTypeError,boom,host-boom,TypeError,15\nfast-path-verified"
    );
}

/// Minimal WebAssembly binary reader used by the structural bytecode test to
/// verify `mem_call_i32` call targets without false positives from immediates.
struct WasmCursor<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> WasmCursor<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }

    fn eof(&self) -> bool {
        self.pos >= self.bytes.len()
    }

    fn read_u8(&mut self) -> u8 {
        let byte = self.bytes[self.pos];
        self.pos += 1;
        byte
    }

    fn read_bytes(&mut self, len: usize) -> &'a [u8] {
        let slice = &self.bytes[self.pos..self.pos + len];
        self.pos += len;
        slice
    }

    fn read_uleb32(&mut self) -> u32 {
        let mut result: u32 = 0;
        let mut shift: u32 = 0;
        loop {
            let byte = self.read_u8();
            result |= u32::from(byte & 0x7F) << shift;
            if byte & 0x80 == 0 {
                return result;
            }
            shift += 7;
        }
    }

    fn read_sleb32(&mut self) -> i32 {
        let mut result: i32 = 0;
        let mut shift: u32 = 0;
        loop {
            let byte = self.read_u8();
            result |= i32::from(byte & 0x7F) << shift;
            shift += 7;
            if byte & 0x80 == 0 {
                if shift < 32 && (byte & 0x40) != 0 {
                    result |= !0i32 << shift;
                }
                return result;
            }
        }
    }

    fn skip_sleb64(&mut self) {
        loop {
            if self.read_u8() & 0x80 == 0 {
                return;
            }
        }
    }

    fn read_str(&mut self) -> &'a str {
        let len = self.read_uleb32() as usize;
        std::str::from_utf8(self.read_bytes(len)).unwrap()
    }
}

#[derive(Clone, Copy)]
enum DecodedOp {
    Call(u32),
    I32Const(i32),
    F64Const(f64),
    Other,
}

fn decode_function_body(body: &[u8]) -> Vec<DecodedOp> {
    let mut cursor = WasmCursor::new(body);
    let local_groups = cursor.read_uleb32();
    for _ in 0..local_groups {
        let _count = cursor.read_uleb32();
        let _val_type = cursor.read_u8();
    }
    let mut ops = Vec::new();
    while !cursor.eof() {
        let opcode = cursor.read_u8();
        match opcode {
            0x02..=0x04 => {
                // block, loop, if: single-byte value/empty block type or s33 type index
                let btype = cursor.read_u8();
                if !matches!(btype, 0x40 | 0x7F | 0x7E | 0x7D | 0x7C) && (btype & 0x80) != 0 {
                    cursor.skip_sleb64();
                }
                ops.push(DecodedOp::Other);
            }
            0x00 | 0x01 | 0x05 | 0x0B | 0x0F | 0x1A | 0x1B => ops.push(DecodedOp::Other),
            0x0C | 0x0D | 0x20..=0x24 | 0x3F | 0x40 => {
                let _ = cursor.read_uleb32();
                ops.push(DecodedOp::Other);
            }
            0x0E => {
                let count = cursor.read_uleb32();
                for _ in 0..=count {
                    let _ = cursor.read_uleb32();
                }
                ops.push(DecodedOp::Other);
            }
            0x10 => {
                let func_idx = cursor.read_uleb32();
                ops.push(DecodedOp::Call(func_idx));
            }
            0x11 => {
                let _type_idx = cursor.read_uleb32();
                let _table_idx = cursor.read_uleb32();
                ops.push(DecodedOp::Other);
            }
            0x28..=0x3E => {
                let _align = cursor.read_uleb32();
                let _offset = cursor.read_uleb32();
                ops.push(DecodedOp::Other);
            }
            0x41 => ops.push(DecodedOp::I32Const(cursor.read_sleb32())),
            0x42 => {
                cursor.skip_sleb64();
                ops.push(DecodedOp::Other);
            }
            0x43 => {
                let _ = cursor.read_bytes(4);
                ops.push(DecodedOp::Other);
            }
            0x44 => {
                let raw: [u8; 8] = cursor.read_bytes(8).try_into().unwrap();
                ops.push(DecodedOp::F64Const(f64::from_le_bytes(raw)));
            }
            0x45..=0xC4 => ops.push(DecodedOp::Other),
            0xFC => {
                let sub = cursor.read_uleb32();
                assert!(sub <= 7, "unexpected 0xFC sub-opcode {sub}");
                ops.push(DecodedOp::Other);
            }
            other => panic!("unexpected wasm opcode 0x{other:02X}"),
        }
    }
    ops
}

struct ParsedWasmCalls {
    rt_imports: std::collections::BTreeMap<String, u32>,
    num_imports: u32,
    call_counts: std::collections::BTreeMap<u32, usize>,
    mem_call_i32_targets: Vec<String>,
    js_add_mem_call_funcs: Vec<u32>,
}

fn parse_wasm_calls(wasm_bytes: &[u8]) -> ParsedWasmCalls {
    assert_eq!(&wasm_bytes[0..8], b"\0asm\x01\0\0\0");
    let mut cursor = WasmCursor::new(&wasm_bytes[8..]);
    let mut rt_imports = std::collections::BTreeMap::new();
    let mut num_imports: u32 = 0;
    let mut bodies: Vec<Vec<DecodedOp>> = Vec::new();
    let mut data_bytes: Vec<u8> = Vec::new();

    while !cursor.eof() {
        let section_id = cursor.read_u8();
        let section_len = cursor.read_uleb32() as usize;
        let section_data = cursor.read_bytes(section_len);
        let mut sec = WasmCursor::new(section_data);
        match section_id {
            2 => {
                // Import section
                let count = sec.read_uleb32();
                for _ in 0..count {
                    let module_name = sec.read_str();
                    let field_name = sec.read_str();
                    let kind = sec.read_u8();
                    assert_eq!(kind, 0, "expected function import");
                    let _type_idx = sec.read_uleb32();
                    if module_name == "rt" {
                        rt_imports.insert(field_name.to_string(), num_imports);
                    }
                    num_imports += 1;
                }
            }
            10 => {
                // Code section
                let count = sec.read_uleb32();
                for _ in 0..count {
                    let body_len = sec.read_uleb32() as usize;
                    let body = sec.read_bytes(body_len);
                    bodies.push(decode_function_body(body));
                }
            }
            11 => {
                // Data section (single active segment at offset 0 for string literals)
                let count = sec.read_uleb32();
                if count > 0 {
                    let flags = sec.read_uleb32();
                    assert_eq!(flags, 0);
                    let init_op = sec.read_u8();
                    assert_eq!(init_op, 0x41);
                    let _offset = sec.read_sleb32();
                    assert_eq!(sec.read_u8(), 0x0B);
                    let len = sec.read_uleb32() as usize;
                    data_bytes = sec.read_bytes(len).to_vec();
                }
            }
            _ => {}
        }
    }

    // Reconstruct string_table from defined function 0 (__init_strings).
    let string_new_idx = *rt_imports.get("string_new").expect("string_new import");
    let mut string_table = Vec::new();
    if let Some(init_ops) = bodies.first() {
        for idx in 2..init_ops.len() {
            match (init_ops[idx - 2], init_ops[idx - 1], init_ops[idx]) {
                (DecodedOp::I32Const(off), DecodedOp::I32Const(len), DecodedOp::Call(callee))
                    if callee == string_new_idx =>
                {
                    let start = off as usize;
                    let end = start + len as usize;
                    string_table.push(
                        std::str::from_utf8(&data_bytes[start..end])
                            .unwrap()
                            .to_string(),
                    );
                }
                _ => {}
            }
        }
    }

    let mem_call_i32_idx = *rt_imports.get("mem_call_i32").expect("mem_call_i32 import");
    let mem_call_idx = *rt_imports.get("mem_call").expect("mem_call import");
    let mut call_counts = std::collections::BTreeMap::new();
    let mut mem_call_i32_targets = Vec::new();
    let mut js_add_mem_call_funcs = Vec::new();
    for (def_idx, ops) in bodies.iter().enumerate() {
        let func_idx = num_imports + def_idx as u32;
        for (idx, op) in ops.iter().enumerate() {
            if let DecodedOp::Call(callee) = *op {
                *call_counts.entry(callee).or_insert(0) += 1;
                if callee == mem_call_i32_idx {
                    // Pattern emitted by emit_memcall_i32:
                    // f64.const name_id; f64.const argc; global.get sp; i32.const bytes; i32.sub; call mem_call_i32
                    let DecodedOp::F64Const(name_id) = ops[idx - 5] else {
                        panic!("expected f64.const name_id 5 ops before mem_call_i32");
                    };
                    mem_call_i32_targets.push(string_table[name_id as usize].clone());
                } else if callee == mem_call_idx {
                    // Both emit_memcall (5 ops back) and $rt_js_add slow path (3 ops back) push name_id as f64.const.
                    let name_id = match (
                        idx.checked_sub(5).map(|pos| ops[pos]),
                        idx.checked_sub(3).map(|pos| ops[pos]),
                    ) {
                        (Some(DecodedOp::F64Const(id)), _) => Some(id),
                        (_, Some(DecodedOp::F64Const(id))) => Some(id),
                        _ => None,
                    };
                    if name_id.is_some_and(|id| {
                        string_table.get(id as usize).map(String::as_str) == Some("js_add")
                    }) {
                        js_add_mem_call_funcs.push(func_idx);
                    }
                }
            }
        }
    }

    ParsedWasmCalls {
        rt_imports,
        num_imports,
        call_counts,
        mem_call_i32_targets,
        js_add_mem_call_funcs,
    }
}

fn compile_single_ts_to_wasm(source: &str) -> Vec<u8> {
    let ast = perry_parser::parse_typescript(source, "inline_check.ts").unwrap();
    let mut module =
        perry_hir::lower::lower_module(&ast, "inline_check", "inline_check.ts").unwrap();
    perry_transform::inline_finally_into_returns(&mut module);
    perry_transform::transform_generators_without_private_frames(&mut module);
    crate::emit::compile_to_wasm(&[("inline_check.ts".to_string(), module)])
}

#[test]
fn compiled_wasm_emits_zero_mem_call_i32_for_inline_predicates() {
    let core_source = r#"
function exercise(a: any, b: any, c: any): any {
  let acc: any = 0;
  if (a) { acc = acc + 1; }
  while (b) { acc = acc + 2; break; }
  do { acc = acc + 3; break; } while (c);
  for (let i = 0; i < 2; i++) { acc = acc + i; }
  for (const item of [1, 2]) { acc = acc + item; }
  switch (a) {
    case 1: acc = acc + 10; break;
    case "x": acc = acc + 20; break;
    default: acc = acc + 30;
  }
  const eq = a === b;
  const ne = a !== b;
  const notVal = !c;
  const tern = a ? b : c;
  const logic = (a && b) || (c ?? 99);
  return (eq ? 1 : 0) + (ne ? 2 : 0) + (notVal ? 4 : 0) + tern + logic + acc;
}
exercise(1, 2, null);
"#;

    let parsed = parse_wasm_calls(&compile_single_ts_to_wasm(core_source));
    for imp in [
        "str_nonempty",
        "handle_is_truthy",
        "str_eq_id",
        "handle_strict_eq",
    ] {
        assert!(
            parsed.rt_imports.contains_key(imp),
            "missing pure-i32 rt import `{imp}`"
        );
    }
    assert!(
        parsed.mem_call_i32_targets.is_empty(),
        "expected 0 mem_call_i32 calls for inline predicates, got {:?}",
        parsed.mem_call_i32_targets
    );

    // Defined function indices right after __init_strings (num_imports + 0):
    // +1 is_null_or_undefined, +2 is_truthy, +3 js_strict_eq, +4 js_add
    for (offset, label) in [
        (1, "$rt_is_null_or_undefined"),
        (2, "$rt_is_truthy"),
        (3, "$rt_js_strict_eq"),
        (4, "$rt_js_add"),
    ] {
        let idx = parsed.num_imports + offset;
        assert!(
            parsed.call_counts.get(&idx).copied().unwrap_or(0) > 0,
            "inline helper {label} (func {idx}) was never called"
        );
    }
    assert_eq!(
        parsed.js_add_mem_call_funcs,
        vec![parsed.num_imports + 4],
        "mem_call(\"js_add\") must only appear in $rt_js_add's slow path"
    );

    // Liveness guard: adding `==` must surface `js_loose_eq` via mem_call_i32 while
    // still emitting zero calls for the three inlined predicates.
    let with_loose_eq = format!(
        "{core_source}\nfunction loose(x: any, y: any): boolean {{ return x == y; }}\nloose(1, \"1\");\n"
    );
    let parsed_loose = parse_wasm_calls(&compile_single_ts_to_wasm(&with_loose_eq));
    assert_eq!(
        parsed_loose.mem_call_i32_targets,
        vec!["js_loose_eq".to_string()],
        "expected only js_loose_eq via mem_call_i32, never is_truthy/js_strict_eq/is_null_or_undefined"
    );
}

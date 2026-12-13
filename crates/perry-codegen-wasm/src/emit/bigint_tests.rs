//! BigInt values on the web target.

use super::{run_web_source, run_web_source_then};
use std::io::Write;
use std::process::{Command, Stdio};

// A bigint from a literal, `BigInt(x)` and a BigInt64Array element: typeof,
// String, every arithmetic, bitwise and relational operator, truthiness, and
// the TypeError / RangeError Node throws. The last line is the number control
// for the inline fast path, then string operands, which take the bridge.
// Expected output is Node's.
#[test]
fn bigint_values_and_operators() {
    assert_eq!(
        run_web_source(
            r#"
const a = 5n;
const b: any = BigInt(7);
console.log(typeof a, typeof b, String(a), String(b));
console.log(String(a + 2n), String(a * a), String(a - 7n), String(b / 2n), String(b % 4n), String(2n ** 10n), String(-a));
console.log(a < 6n, a >= 5n, a > b, a <= 4n, a === 5n, a !== 6n, a == 5, typeof BigInt("9"));
console.log(String(a & 3n), String(a | 8n), String(a ^ 1n), String(a << 3n), String(b >> 1n), String(~a));
console.log(0n ? "t" : "f", a ? "t" : "f", !0n, `${a}`, [a, b].join(","));
const t = new BigInt64Array(2);
t[0] = 3n;
console.log(typeof t[0], String(t[0]), t.length);
const n: any = 1;
try { console.log(a + n); } catch (e) { console.log("add", e instanceof TypeError); }
try { console.log(a * n); } catch (e) { console.log("mul", e instanceof TypeError); }
try { console.log(a < n, n < a); } catch (e) { console.log("lt", e instanceof TypeError); }
try { console.log(JSON.stringify({ a })); } catch (e) { console.log("json", e instanceof TypeError); }
try { console.log(BigInt(1.5)); } catch (e) { console.log("coerce", e instanceof RangeError); }
const x = 2; const y = 3;
const s: any = "10";
console.log(x - y, x * y, x / y, x < y, x >= y, -x, x & y, x << y, ~x, 7 >>> 0, s - 4, "a" < "b");
"#
        ),
        "bigint bigint 5 7\n\
         7 25 -2 3 3 1024 -5\n\
         true true false false true true true bigint\n\
         1 13 4 40 3 -6\n\
         f t true 5 5,7\n\
         bigint 3 2\n\
         add true\n\
         mul true\n\
         false true\n\
         json true\n\
         coerce true\n\
         -1 6 0.6666666666666666 true false -2 2 16 -3 7 6 true"
    );
}

// `++` / `--` and every compound assignment on a bigint held in a module-level let,
// a local, a captured (boxed) local, a property, a computed key and an array element,
// including bigint `for` loops; numbers, strings, `undefined` and `null` still step as
// numbers. Expected output is Node's.
#[test]
fn bigint_update_and_compound_assignment() {
    assert_eq!(
        run_web_source(
            r#"
let g = 0n;
for (let i = 0n; i < 3n; i++) { g += i; }
let h = 5n;
const h1 = h++;
const h2 = --h;
console.log(String(g), String(h1), String(h2), String(h));
function f() {
  let a = 10n;
  const p = a++; const q = ++a; const r = a--; const s = --a;
  console.log(String(p), String(q), String(r), String(s), String(a));
  let n = 1.5; n++; ++n; n--; console.log(n);
  let str: any = "5"; str++; console.log(str, typeof str);
  let c = 0n; const inc = () => { c++; ++c; }; inc(); console.log(String(c));
  let t = 0n; for (let i = 0n; i < 5n; i++) { t += i * i; } console.log(String(t));
  let d = 1n; for (let k = 10n; k > 0n; k--) d *= 2n; console.log(String(d));
}
f();
const o: any = { x: 1n, y: 2 };
const k = "x";
console.log(String(o.x++), String(++o.x), String(o[k]--), String(--o[k]), String(o.x), o.y++, ++o.y);
let v = 7n;
v += 3n; v -= 1n; v *= 2n; v /= 3n; v %= 5n; v **= 3n; v &= 0xffn; v |= 1n; v ^= 2n; v <<= 2n; v >>= 1n;
console.log(String(v));
o.x += 5n; o.x *= 3n; o.x <<= 1n; o[k] -= 4n; o[k] **= 2n; o[k] >>= 1n;
console.log(String(o.x));
const arr = [1n, 2n]; arr[0] += 10n; arr[1]++; arr[1] *= arr[0]; console.log(arr.join(","));
try { let m: any = 1n; m >>>= 1n; } catch (e) { console.log("ushr", e instanceof TypeError); }
try { let m: any = 1n; m += 1; } catch (e) { console.log("mix", e instanceof TypeError); }
let u: any; u++; console.log(u);
let nl: any = null; nl++; console.log(nl);
"#
        ),
        "3 5 5 5\n\
         10 12 12 10 10\n\
         2.5\n\
         6 number\n\
         2\n\
         30\n\
         1024\n\
         1 3 3 1 1 2 4\n\
         6\n\
         512\n\
         11,33\n\
         ushr true\n\
         mix true\n\
         NaN\n\
         1"
    );
}

// An async body after an `await` is emitted as JS (js_fallback.rs), not WASM: bigint
// literals, `BigInt(x)`, arithmetic, `++` and a bigint `for` loop there. Expected
// output is Node's.
#[test]
fn bigint_in_async_body_after_await() {
    assert_eq!(
        run_web_source(
            r#"
async function run() {
  await null;
  let a = 5n;
  a++; ++a; a--;
  let s = 0n;
  for (let i = 0n; i < 4n; i++) s += i * 3n;
  console.log(typeof a, String(a), String(s), String(a ** 2n - 1n), String(BigInt(9) / 2n), a > 5n);
}
run();
"#
        ),
        "bigint 6 18 35 4 true"
    );
}

// Bigints as Map keys and Set members, in includes/indexOf, BigInt.asIntN/asUintN,
// toString(radix), toLocaleString, typeof, and `0n` in if/&&/||/??/!/?:.
// Expected output is Node's.
#[test]
fn bigint_collections_conversions_and_truthiness() {
    assert_eq!(
        run_web_source(
            r#"
const m = new Map<bigint, string>(); m.set(1n, "one"); m.set(BigInt(1), "uno"); console.log(m.size, m.get(1n), m.has(2n));
const st = new Set([1n, 2n, 1n]); console.log(st.size, st.has(2n), st.has(3n));
const xs = [1n, 2n, 3n]; console.log(xs.includes(2n), xs.indexOf(3n), xs.includes(4n), xs.indexOf(BigInt(2)));
console.log(String(BigInt.asIntN(8, 255n)), String(BigInt.asUintN(8, -1n)), String(BigInt.asIntN(64, 2n ** 63n)));
const h = 255n; console.log(h.toString(16), h.toString(2), (1234567n).toLocaleString(), h.toString());
console.log(typeof 0n, typeof BigInt(0));
const z = 0n; const one = 1n;
if (z) console.log("z true"); else console.log("z false");
if (one) console.log("one true");
console.log(String(z && "and"), one && "and1", String(z || 7n), String(z ?? 9n), !z, !one, z ? 1 : 2);
"#
        ),
        "1 uno false\n\
         2 true false\n\
         true 2 false 1\n\
         -1 255 -9223372036854775808\n\
         ff 11111111 1,234,567 255\n\
         bigint bigint\n\
         z false\n\
         one true\n\
         0 and1 7 0 true false 2"
    );
}

// The bits-based `rt.is_truthy` import decodes a handle, so `0n` is falsy there too.
#[test]
fn bigint_zero_is_falsy_in_bits_is_truthy() {
    assert_eq!(
        run_web_source_then(
            "console.log(1);",
            "const rt = buildImports().rt; console.log(rt.is_truthy(fromJsValue(0n)), rt.is_truthy(fromJsValue(3n)), rt.is_truthy(fromJsValue({})));"
        ),
        "1\n0 1 1"
    );
}

// A perry/thread worker's bridges are stubs, so its `__jsValueToBits` refuses a bigint
// with a TypeError instead of turning it into a Number. The worker source is the
// `WORKER_BOOTSTRAP` template in the runtime, run here as a plain script.
#[test]
fn worker_value_to_bits_rejects_bigint() {
    let runtime = include_str!("../wasm_runtime.js");
    let bootstrap = runtime
        .split("const WORKER_BOOTSTRAP = `")
        .nth(1)
        .unwrap()
        .split("\n`;")
        .next()
        .unwrap();
    let script = format!(
        "globalThis.self = {{}};\n{bootstrap}\n\
         console.log(__jsValueToBits(1.5) === 0x3FF8000000000000n);\n\
         try {{ __jsValueToBits(5n); }} catch (e) {{ console.log(e instanceof TypeError, e.message); }}\n"
    );
    let mut child = Command::new("node")
        .arg("-")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("Node is required for WASM semantics tests");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(script.as_bytes())
        .unwrap();
    let result = child.wait_with_output().unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(
        String::from_utf8(result.stdout).unwrap().trim(),
        "true\ntrue perry/thread: a BigInt cannot be passed to a worker on the web target"
    );
}

// The number branch of every guarded operator (`-` `*` `/`, bitwise, shifts, `<` `<=`
// `>` `>=`, unary `-` `~`, `++` `--`) reads its operands from locals: only the bridge
// branch, the `else` of the guard, may open a frame in linear memory. A spill before
// the guard put 14 i64.store and 29 i64.load in every iteration of a plain int loop.
#[test]
fn numeric_operators_touch_no_memory_outside_the_bridge_branch() {
    let source = r#"
function f(a: number, b: number): number {
  let i = a;
  i++;
  --i;
  const c = (a * 12345.678 - b) / b;
  const d = ((a ^ b) | (i << 2)) & ((~b) >>> 1) & (a >> 1);
  const e = ((c < d) as any) ^ ((c <= d) as any) ^ ((c > d) as any) ^ ((c >= d) as any) ^ 1;
  return -(c - d) * e;
}
console.log(f(3, 4));
"#;
    let ast = perry_parser::parse_typescript(source, "spill.ts").unwrap();
    let module = perry_hir::lower::lower_module(&ast, "spill", "spill.ts").unwrap();
    let wasm = crate::emit::compile_to_wasm(&[("spill.ts".into(), module)]);
    let marker = 12345.678f64.to_bits() as i64;
    let mut found = None;
    for payload in wasmparser::Parser::new(0).parse_all(&wasm) {
        let wasmparser::Payload::CodeSectionEntry(body) = payload.unwrap() else {
            continue;
        };
        let ops: Vec<_> = body
            .get_operators_reader()
            .unwrap()
            .into_iter()
            .map(Result::unwrap)
            .collect();
        let has_marker = ops.iter().any(|op| match op {
            wasmparser::Operator::I64Const { value } => *value == marker,
            wasmparser::Operator::F64Const { value } => value.bits() as i64 == marker,
            _ => false,
        });
        if !has_marker {
            continue;
        }
        // One flag per open block: true once its `else` began, i.e. inside a bridge branch.
        let (mut open, mut fast, mut bridge) = (Vec::new(), 0, 0);
        for op in &ops {
            use wasmparser::Operator::*;
            match op {
                Block { .. } | Loop { .. } | If { .. } => open.push(false),
                Else => *open.last_mut().unwrap() = true,
                End => {
                    open.pop();
                }
                I64Load { .. } | I64Store { .. } | GlobalSet { .. } => {
                    if open.contains(&true) {
                        bridge += 1;
                    } else {
                        fast += 1;
                    }
                }
                _ => {}
            }
        }
        found = Some((fast, bridge));
    }
    let (fast, bridge) = found.expect("f's body holds the marker constant");
    assert_eq!(fast, 0, "frame access outside a bridge branch");
    assert!(bridge > 0, "the bridge branches are still emitted");
    assert_eq!(run_web_source(source), "-9257.2585");
}

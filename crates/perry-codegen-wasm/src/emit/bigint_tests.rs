//! BigInt values on the web target.

use super::run_web_source;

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

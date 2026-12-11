// #15188: compiling the are-we-fast-yet Json benchmark (a ~33 KB constant
// RAP JSON string plus the parser that reads it) did not finish within
// 15 minutes on main 426814cf12; it had compiled in ~9 s at 5f19806650.
// The parity runner gives a compile 300 s, so a return of that superlinear
// codegen cost turns this case into a timeout. The fixtures are the
// unmodified AWFY JavaScript sources (MIT, Stefan Marr), only renamed to
// .cjs with their two require paths adjusted.
// #15188:編譯 AWFY Json 基準(約 33 KB 常數字串加上解析它的程式)曾在 15 分鐘內
// 無法完成;parity 執行器給編譯 300 秒,問題若復發,此案例會逾時。
const json = require("./fixtures/awfy-15188/json.cjs");

const bench = json.newInstance();
console.log("inner loop ok:", bench.innerBenchmarkLoop(3));
const result = bench.benchmark();
const ops = result.asObject().get("operations").asArray();
console.log("operations:", ops.size());
console.log("verify:", bench.verifyResult(result));

// parity-env: PERRY_NO_CACHE=1
// #15188: compiling the are-we-fast-yet Json benchmark (a ~33 KB constant
// RAP JSON string plus the parser that reads it) must stay linear; the
// superlinear codegen regression took over 15 minutes. The runner's compile
// limit (300 s in fast mode, 900 s in auto mode) turns a return of that cost
// into a timeout, and PERRY_NO_CACHE keeps a cached object from skipping
// codegen. The fixtures are the AWFY JavaScript sources (MIT,
// Stefan Marr, github.com/smarr/are-we-fast-yet), renamed to .cjs with their
// require paths adjusted.
const json = require("./fixtures/awfy-15188/json.cjs");

const bench = json.newInstance();
if (!bench.innerBenchmarkLoop(3)) throw new Error("AWFY Json verification failed");
console.log("inner loop ok:", true);
const result = bench.benchmark();
const ops = result.asObject().get("operations").asArray();
console.log("operations:", ops.size());
console.log("verify:", bench.verifyResult(result));

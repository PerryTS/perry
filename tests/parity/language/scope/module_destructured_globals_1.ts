// Regression tests for #6649 (pi wall #4): module-scope ARRAY-destructured bindings read from
// function bodies.
var Accumulator = BigInt("14695981039346656037");
var [Prime, Size] = [BigInt("1099511628211"), BigInt("18446744073709551616")];
var Bytes = Array.from({ length: 256 }).map((_x, i) => BigInt(i));
function FNV1A64_OP(byte: number) {
  Accumulator = Accumulator ^ Bytes[byte];
  Accumulator = Accumulator * Prime % Size;
}
function HashCode() {
  Accumulator = BigInt("14695981039346656037");
  FNV1A64_OP(8);
  return Accumulator;
}
console.log("fnv:", HashCode().toString(16).padStart(16, "0"));

var [S1] = ["hello"];
var [N1] = [42.5];
const [C1] = ["c-const"];
let [L1] = ["l-let"];
var [A1, [A2]] = ["a1", ["a2"]];
var [D1 = "dflt"] = [];
var [P1, ...P2] = ["p1", "p2", "p3"];
var [{ M1 }] = [{ M1: "mixed" }];
function readAll(): string {
  return [typeof S1, S1, N1, C1, L1, A1, A2, D1, P1, P2.join(","), M1].join("|");
}
console.log("fn:", readAll());
console.log("arrow:", (() => `${S1}/${A2}/${D1}`)());
class Reader {
  read(): string { return `${N1}:${C1}`; }
  static sread(): string { return `${L1}:${P2.length}`; }
}
console.log("method:", new Reader().read(), Reader.sread());
function bump() { L1 = L1 + "!"; N1 = N1 + 1; }
bump();
console.log("bumped:", L1, N1);

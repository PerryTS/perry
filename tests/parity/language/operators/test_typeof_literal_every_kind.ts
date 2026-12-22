// `typeof v === <literal>` and `!==` for every value kind, against every
// literal. The values come out of an array so no test is folded at compile
// time.

class K {
  m() {
    return 1;
  }
}
function plain() {}
async function asyncFn() {}
function* genFn() {}
const sparse: any[] = [1, , 3];

function argsObject(..._a: any[]) {
  return arguments;
}

const values: [string, any][] = [
  ["int", 42],
  ["negint", -7],
  ["double", 3.25],
  ["negdouble", -0.5],
  ["zero", 0],
  ["negzero", -0],
  ["nan", NaN],
  ["inf", Infinity],
  ["neginf", -Infinity],
  ["big double", 1048576],
  ["max safe", Number.MAX_SAFE_INTEGER],
  ["tiny", 5e-324],
  ["int32 result", (0x7fffffff | 0) ^ 5],
  ["short string", "ab"],
  ["empty string", ""],
  ["long string", "a longer string than five bytes"],
  ["true", true],
  ["false", false],
  ["null", null],
  ["undefined", undefined],
  ["hole", sparse[1]],
  ["object", { a: 1 }],
  ["null proto", Object.create(null)],
  ["array", [1, 2]],
  ["function", plain],
  ["arrow", () => 1],
  ["async function", asyncFn],
  ["generator function", genFn],
  ["generator object", genFn()],
  ["bound", plain.bind(null)],
  ["class", K],
  ["instance", new K()],
  ["method", new K().m],
  ["proxy object", new Proxy({}, {})],
  ["proxy function", new Proxy(function () {}, {})],
  ["symbol", Symbol("s")],
  ["symbol for", Symbol.for("reg")],
  ["well-known symbol", Symbol.iterator],
  ["bigint", 10n],
  ["big bigint", 2n ** 80n],
  ["date", new Date(0)],
  ["regexp", /x/g],
  ["map", new Map()],
  ["set", new Set()],
  ["weakmap", new WeakMap()],
  ["float64array", new Float64Array(2)],
  ["uint8array", new Uint8Array(3)],
  ["arraybuffer", new ArrayBuffer(8)],
  ["dataview", new DataView(new ArrayBuffer(4))],
  ["promise", Promise.resolve(1)],
  ["error", new Error("e")],
  ["boxed number", new Number(1)],
  ["boxed string", new String("s")],
  ["math", Math],
  ["json", JSON],
  ["globalThis", globalThis],
  ["arguments", argsObject(1, 2)],
  ["Object ctor", Object],
  ["console.log", console.log],
  ["url", new URL("http://a.b/c")],
  ["text encoder", new TextEncoder()],
  ["abort controller", new AbortController()],
];

const literals = ["undefined", "object", "boolean", "number", "string", "function", "symbol", "bigint"];

function pick(i: number): any {
  return values[i][1];
}

function classify(v: any): string {
  // One explicit test per literal, so each lowers to its own inline compare.
  let s = "";
  s += typeof v === "undefined" ? "u" : "-";
  s += typeof v === "object" ? "o" : "-";
  s += typeof v === "boolean" ? "b" : "-";
  s += typeof v === "number" ? "n" : "-";
  s += typeof v === "string" ? "s" : "-";
  s += typeof v === "function" ? "f" : "-";
  s += typeof v === "symbol" ? "y" : "-";
  s += typeof v === "bigint" ? "g" : "-";
  s += "|";
  s += typeof v !== "undefined" ? "U" : ".";
  s += typeof v !== "object" ? "O" : ".";
  s += typeof v !== "boolean" ? "B" : ".";
  s += typeof v !== "number" ? "N" : ".";
  s += typeof v !== "string" ? "S" : ".";
  s += typeof v !== "function" ? "F" : ".";
  s += typeof v !== "symbol" ? "Y" : ".";
  s += typeof v !== "bigint" ? "G" : ".";
  s += "|";
  s += typeof v == "number" ? "n" : "-";
  s += "number" === typeof v ? "n" : "-";
  s += "object" !== typeof v ? "O" : ".";
  return s;
}

for (let i = 0; i < values.length; i++) {
  const v = pick(i);
  const viaString = literals.indexOf(typeof v);
  console.log(values[i][0].padEnd(20), classify(v), typeof v, viaString);
}

// The same tests inside a loop over mixed kinds (the decodeHuffman shape:
// a tree of arrays with numbers at the leaves).
const tree: any = [[1, [2, 3]], [[4, 5], 6]];
let sum = 0;
let objects = 0;
function walk(node: any, depth: number) {
  if (typeof node === "number") {
    sum += node * depth;
    return;
  }
  if (typeof node === "object") objects++;
  for (let k = 0; k < node.length; k++) walk(node[k], depth + 1);
}
for (let r = 0; r < 3; r++) walk(tree, 0);
console.log("walk", sum, objects);

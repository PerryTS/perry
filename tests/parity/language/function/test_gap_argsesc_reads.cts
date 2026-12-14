// ARGSESC witness (R-ARGS-WORD): an arguments object's raw header word equal to its
// kind's birth word is the whole proof of its exact birth layout; every change below
// leaves that word, and every read must still see the changed object.
// redefined, length redefined/deleted/written, prototype edited, frozen).
function cal(a) {
  try {
    const c = a.callee;
    return typeof c === "function" ? "fn:" + c.name : String(c);
  } catch (e) {
    return e.constructor.name;
  }
}
function rd(a) {
  return [a.length, a[0], a[1], a[2], a[5], cal(a), Object.keys(a).join(",")].join("|");
}
function base(x, y) { return rd(arguments); }
function addKey(x, y) { arguments.foo = 1; return rd(arguments); }
function addDelKey(x, y) { arguments.foo = 1; delete arguments.foo; return rd(arguments); }
function addIdx(x, y) { arguments[5] = 9; return rd(arguments); }
function delElem(x, y) { delete arguments[1]; return rd(arguments); }
function defElem(x, y) { Object.defineProperty(arguments, "1", { get() { return "G"; } }); return rd(arguments); }
function defLenGet(x, y) { Object.defineProperty(arguments, "length", { get() { return 7; } }); return rd(arguments); }
function defLenRO(x, y) { Object.defineProperty(arguments, "length", { value: 1, writable: false }); return rd(arguments); }
function setLen(x, y) { arguments.length = 1; return rd(arguments); }
function setLenStr(x, y) { arguments.length = "3"; return rd(arguments); }
function delLen(x, y) { delete arguments.length; return rd(arguments); }
function proto(x, y) { Object.setPrototypeOf(arguments, { length: 99, 2: "P" }); return rd(arguments); }
function protoDelLen(x, y) { Object.setPrototypeOf(arguments, { length: 99 }); delete arguments.length; return rd(arguments); }
function frz(x, y) { Object.freeze(arguments); return rd(arguments); }
function delCallee(x, y) { delete arguments.callee; return rd(arguments); }
function setCallee(x, y) { arguments.callee = 5; return rd(arguments); }
function strictF(x, y) { "use strict"; return rd(arguments); }
function strictAdd(x, y) { "use strict"; arguments.z = 1; return rd(arguments); }
function strictDefLen(x, y) { "use strict"; Object.defineProperty(arguments, "length", { get() { return 4; } }); return rd(arguments); }
function mapped(x, y) { x = 10; arguments[1] = 20; return rd(arguments) + "|" + x + "," + y; }
function mappedDel(x, y) { delete arguments[0]; x = 5; return rd(arguments) + "|" + x; }
function noArgs() { return rd(arguments); }
function many(a, b) { return rd(arguments); }

const cases = [
  ["base", () => base(1, 2)], ["base1", () => base(1)], ["base3", () => base(1, 2, 3)],
  ["addKey", () => addKey(1, 2)], ["addDelKey", () => addDelKey(1, 2)], ["addIdx", () => addIdx(1, 2)],
  ["delElem", () => delElem(1, 2)], ["defElem", () => defElem(1, 2)],
  ["defLenGet", () => defLenGet(1, 2)], ["defLenRO", () => defLenRO(1, 2)],
  ["setLen", () => setLen(1, 2)], ["setLenStr", () => setLenStr(1, 2)], ["delLen", () => delLen(1, 2)],
  ["proto", () => proto(1, 2)], ["protoDelLen", () => protoDelLen(1, 2)], ["frz", () => frz(1, 2)],
  ["delCallee", () => delCallee(1, 2)], ["setCallee", () => setCallee(1, 2)],
  ["strictF", () => strictF(1, 2)], ["strictAdd", () => strictAdd(1, 2)], ["strictDefLen", () => strictDefLen(1, 2)],
  ["mapped", () => mapped(1, 2)], ["mappedDel", () => mappedDel(1, 2)],
  ["noArgs", () => noArgs()], ["many", () => many("a", "b", "c", "d", "e", "f", "g")],
];
for (const [n, f] of cases) console.log(n, f());
// One hot reader site over born and changed objects, interleaved.
let acc = 0;
for (let i = 0; i < 3000; i++) {
  const s = i % 5 === 0 ? defLenGet(i, 1) : i % 7 === 0 ? addKey(i, 2) : i % 11 === 0 ? delElem(i, 3) : base(i, 4);
  acc = (acc * 31 + s.length + s.charCodeAt(0)) % 1000003;
}
console.log("acc", acc);

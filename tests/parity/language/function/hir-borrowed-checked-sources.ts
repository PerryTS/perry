// DEC 250: Array.prototype.slice is locked in a compiled program, so its patch is refused (the namespace and constructor members before it stay patchable) and the restore stops there too.
// The patches are compiled code: interpreted code may not replace these members (language/scope/dyncode-interp-ns-refused).
// tests/parity/expected holds Perry's output.
function locked(f: () => void) { try { f(); } catch (e) { console.log("DEC 250: " + (e as Error).message); } }
const max = Math.max;
const parse = JSON.parse;
const fromCharCode = String.fromCharCode;
const resolve = Promise.resolve;
const slice = Array.prototype.slice;
const toString = Object.prototype.toString;
const hasOwnProperty = Object.prototype.hasOwnProperty;
const replaced = (value: number) => function () { return value; };
// The member names come from data, so no call below sees a patch in the source.
const targets: [any, string, any][] = [
  [Math, "max", max],
  [JSON, "parse", parse],
  [String, "fromCharCode", fromCharCode],
  [Promise, "resolve", resolve],
  [Array.prototype, "slice", slice],
  [Object.prototype, "toString", toString],
  [Object.prototype, "hasOwnProperty", hasOwnProperty],
];
const suffix = process.argv[2] || "";
locked(() => targets.forEach(([owner, key], i) => { owner[key + suffix] = replaced(801 + i); }));
const a = Math.max.call(null, 2, 3);
const b = JSON.parse.apply(null, ["{}"]);
const c = String.fromCharCode.call(null, 65);
const d = Promise.resolve.call(Promise, 1);
const e = Array.prototype.slice.call([1, 2], 0);
const f = Object.prototype.toString.call({});
const g = Object.hasOwnProperty.call({ x: 1 }, "x");
locked(() => targets.forEach(([owner, key, original]) => { owner[key + suffix] = original; }));
console.log(a, b, c, d, e, f, g);

// The receiver of a borrowed concat is one element unless it is an array.
const borrowed: any = Array.prototype.concat;
const values: [string, any][] = [
  ["function", function () { }], ["Map", new Map([[1, 2]])], ["Set", new Set([1])], ["Date", new Date(0)],
  ["Uint8Array", new Uint8Array([7, 8])], ["Buffer", Buffer.from("ab")], ["RegExp", /x/], ["Error", new Error("e")],
  ["Promise", Promise.resolve(1)], ["object", { length: 2 }], ["proxy", new Proxy({}, {})], ["array", [1, 2]],
];
for (const [name, v] of values) {
  const r = borrowed.call(v, 5, [6]);
  const s = Reflect.apply(borrowed, v, []);
  console.log(name, r.length, r[0] === v, s.length, s[0] === v);
}

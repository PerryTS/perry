// a method read off a byte view is the function its prototype chain holds, and runs its own body
const names = ["toString", "inspect", "slice", "subarray", "set", "fill", "equals", "indexOf", "lastIndexOf", "includes", "at", "values", "keys", "entries", "hasOwnProperty", "propertyIsEnumerable", "valueOf", "isPrototypeOf", "toLocaleString", "readUInt8", "writeUInt8", "copyWithin", "join", "map", "toBase64", "getInt8", "nope"];
for (const [n, mk] of [["Buffer", () => Buffer.from("abc")], ["U8", () => new Uint8Array([1, 2, 3])], ["U8C", () => new Uint8ClampedArray([1, 2, 3])]] as [string, () => any][]) {
  console.log(n, names.map((k) => { const o = mk(); return k + ":" + typeof o[k] + (o[k] === Object.getPrototypeOf(o)[k] ? "=" : "!"); }).join(" "));
  const a = mk(), b = mk(); const set = a.set; set.call(b, [9], 1); console.log(n, "borrowed set", String(a[1]), String(b[1]));
  a.set = a.set; a.set([7]); a.set([8], 2); console.log(n, "own copy", a[0], a[1], a[2]);
  const r = mk(); Object.setPrototypeOf(r, { set: mk().set, valueOf: mk().valueOf, at: mk().at }); r.set([5], 1); console.log(n, "linked copy", r[1], r.valueOf() === r, r.at(1));
  const q = mk(); Object.setPrototypeOf(q, { set() { return "Q"; }, at() { return "A"; }, fill() { return "F"; } }); console.log(n, "replaced", q.set([1]), q.at(0), q.fill(0), typeof q.valueOf);
  const z = mk(); Object.setPrototypeOf(z, null); console.log(n, "null", typeof z.set, typeof z.fill, typeof z.valueOf, z.length);
  try { z.set([1]); } catch (e: any) { console.log(n, e.name); }
}
// an own copy of the builtin runs the builtin, on every kind
const f: any = new Float64Array([1, 2, 3]); f.set = f.set; f.fill = f.fill; f.set([7], 1); console.log(f.join(), f.fill(4).join());
const m: any = new Map([[1, 2]]); m.get = m.get; m.has = m.has; console.log(m.get(1), m.has(3));
const d: any = new Date(0); d.getTime = d.getTime; console.log(d.getTime());
const er: any = new Error("x"); er.toString = er.toString; er.valueOf = er.valueOf; er.hasOwnProperty = er.hasOwnProperty; console.log(er.toString(), er.valueOf() === er, er.hasOwnProperty("valueOf"), er.hasOwnProperty("nope"));
const pr: any = Promise.resolve(1); pr.valueOf = Object.prototype.valueOf; pr.toString = Object.prototype.toString; console.log(pr.valueOf() === pr, pr.toString(), pr.propertyIsEnumerable("valueOf"));
const by: any = Buffer.from("abc"); by.toString = by.toString; by.valueOf = by.valueOf; by.indexOf = by.indexOf; console.log(by.toString("hex"), by.valueOf() === by, by.indexOf("c"), by.hasOwnProperty("valueOf"));
const u8: any = new Uint8Array([1, 2]); u8.toHex = u8.toHex; u8.copyWithin = u8.copyWithin; console.log(u8.toHex(), u8.copyWithin(0, 1).join());

// A method is read before the arguments of its call: one that changes the receiver's
// own method or its prototype does not change which function runs.
const show = (n: string, f: () => any) => { try { console.log(n, f()); } catch (e: any) { console.log(n, e.name); } };
const old = (): any => "old"; const neu = (): any => "new";
type F = () => any;
function each(tag: string, mk: () => any, m: string, call: (x: any, arg: F) => any) {
  show(tag + "." + m + " own->own", () => { const x = mk(); x[m] = old; return call(x, () => { x[m] = neu; return 0; }); });
  show(tag + "." + m + " builtin->own", () => { const x = mk(); return String(call(x, () => { x[m] = neu; return 0; })); });
  show(tag + "." + m + " builtin->proto", () => { const x = mk(); return String(call(x, () => { Object.setPrototypeOf(x, { [m]: neu }); return 0; })); });
  show(tag + "." + m + " proto->proto", () => { const x = mk(); Object.setPrototypeOf(x, { [m]: old }); return String(call(x, () => { Object.setPrototypeOf(x, { [m]: neu }); return 0; })); });
  show(tag + "." + m + " proto->own", () => { const x = mk(); Object.setPrototypeOf(x, { [m]: old }); return String(call(x, () => { x[m] = neu; return 0; })); });
  show(tag + "." + m + " proto edit", () => { const x = mk(); const p: any = { [m]: old }; Object.setPrototypeOf(x, p); return String(call(x, () => { p[m] = neu; return 0; })); });
  show(tag + "." + m + " own->deleted", () => { const x = mk(); x[m] = old; return String(call(x, () => { delete x[m]; return 0; })); });
}
const arr = () => [3, 1, 2], map = () => new Map([[0, 5]]), set = () => new Set([0]), date = () => new Date(0), ta = () => new Uint8Array(3), dv = () => new DataView(new ArrayBuffer(8)), re = () => /0/, buf = () => Buffer.from("abc");
each("arr", arr, "slice", (x, a) => x.slice(a()));
each("arr", arr, "map", (x, a) => x.map((a(), (v: any) => v)));
each("arr", arr, "indexOf", (x, a) => x.indexOf(a()));
each("arr", arr, "push", (x, a) => x.push(a()));
each("arr", arr, "at", (x, a) => x.at(a()));
each("arr", arr, "fill", (x, a) => x.fill(a()));
each("arr", arr, "join", (x, a) => x.join(a()));
each("arr", arr, "toLocaleString", (x, a) => x.toLocaleString((a(), "en")));
each("map", map, "get", (x, a) => x.get(a()));
each("map", map, "set", (x, a) => x.set(a(), 1).size);
each("set", set, "has", (x, a) => x.has(a()));
each("set", set, "add", (x, a) => x.add(a()).size);
each("date", date, "setTime", (x, a) => x.setTime(a()));
each("date", date, "toString", (x, a) => x.toString(a()).length > 0);
each("ta", ta, "push", (x, a) => x.push(a()));
each("ta", ta, "copyWithin", (x, a) => x.copyWithin(a(), 0));
each("ta", ta, "fill", (x, a) => x.fill(a()));
each("dv", dv, "getInt8", (x, a) => x.getInt8(a()));
each("dv", dv, "setInt8", (x, a) => x.setInt8(a(), 1));
each("re", re, "test", (x, a) => x.test(a()));
each("re", re, "exec", (x, a) => x.exec(a()));
each("buf", buf, "toString", (x, a) => x.toString((a(), "hex")));
each("buf", buf, "readInt8", (x, a) => x.readInt8(a()));
each("wm", () => new WeakMap(), "get", (x, a) => x.get(a()));
each("obj", () => ({ q() { return 1; } }), "q", (x, a) => x.q(a()));
each("ws", () => new WeakSet(), "has", (x, a) => x.has(a()));
// A method that the prototype lacks is missing: the builtin of the kind does not answer.
const key: any = {};
const missing = (tag: string, x: any, proto: any, call: (x: any, arg: F) => any) => {
  show(tag + " missing", () => { Object.setPrototypeOf(x, proto); return call(x, () => key); });
};
for (const proto of [null, {}]) {
  missing("wm", new WeakMap([[key, 1]]), proto, (x, a) => x.get(a()));
  missing("wm, plain argument", new WeakMap([[key, 1]]), proto, (x) => x.get(key));
  missing("ws", new WeakSet([key]), proto, (x, a) => x.has(a()));
  missing("map", new Map([[key, 1]]), proto, (x, a) => x.get(a()));
  missing("set", new Set([key]), proto, (x, a) => x.has(a()));
}

// DECISIONS 217 (prototype-pollution guard): every write here behaves as in
// Node in the default mode. Literal `__proto__` writes set the prototype;
// definitions create an own "__proto__" property; a copy loop that skips the
// key runs without the guard.
const P = { tag: "P" };
const Q = { tag: "Q" };

const a: any = {};
a.__proto__ = P;
console.log("dot", a.tag, Object.getPrototypeOf(a) === P);

const b: any = {};
b["__proto__"] = Q;
console.log("bracket", b.tag, Object.getPrototypeOf(b) === Q);

const c: any = { __proto__: P };
console.log("literal", c.tag, Object.getPrototypeOf(c) === P);

const d: any = {};
Object.setPrototypeOf(d, Q);
console.log("setPrototypeOf", d.tag);

const k = ["__pro", "to__"].join("");
const e: any = { [k]: P };
console.log("computed literal key", Object.getPrototypeOf(e) === Object.prototype,
  Object.keys(e).join(","), e.__proto__ === Object.prototype);

const parsed = JSON.parse('{"__proto__": {"x": 1}, "y": 2}');
const f: any = { ...parsed };
console.log("spread", Object.keys(f).join(","), (f as any).x);

const g: any = {};
Object.defineProperty(g, k, { value: P, enumerable: true, writable: true, configurable: true });
console.log("defineProperty", Object.keys(g).join(","), g.tag);

function safeCopy(dst: any, src: any): any {
  for (const key in src) {
    if (key === "__proto__" || key === "constructor") continue;
    dst[key] = src[key];
  }
  return dst;
}
const h = safeCopy({}, parsed);
console.log("guarded copy", Object.keys(h).join(","), h.y, (h as any).x);

const m: any = {};
for (const key of Object.keys(parsed)) {
  if (key !== "__proto__") m[key] = parsed[key];
}
console.log("guarded keys copy", Object.keys(m).join(","));

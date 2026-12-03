// Store forms of the PUT-VALUE work: static-key adds past an object's inline
// capacity, computed string-key adds and overwrites on ordinary objects, and
// literal-key compound / logical assignments. Key order, values and the
// [[Set]] semantics (setters, non-writable, frozen) must match node.

function show(label: string, o: any): void {
  console.log(label, JSON.stringify(o), Object.keys(o).join(","));
}

// 1. Static-key adds past inline capacity, on literals of several sizes.
function grow(o: any): any {
  o.alpha = 1; o.beta = 2; o.gamma = 3; o.delta = 4; o.eps = 5;
  o.zeta = 6; o.eta = 7; o.theta = 8; o.iota = 9; o.kappa = 10;
  return o;
}
for (let i = 0; i < 3; i++) {
  show("grow-empty", grow({}));
  show("grow-one", grow({ first: 0 }));
  show("grow-two", grow({ first: 0, second: "s" }));
}
const g = grow({ first: 0 });
g.beta = 20; g.kappa = 100; g.lambda = 11;
show("grow-overwrite", g);
let sum = 0;
for (const k in g) sum += typeof g[k] === "number" ? g[k] : 0;
console.log("grow-sum", sum);
show("grow-assign", Object.assign({}, g, { alpha: -1 }));
delete g.gamma;
g.gamma = 33;
show("grow-delete-readd", g);

// A response-like object whose methods are overridden by assignment.
function makeRes(): any {
  const r: any = { statusCode: 200 };
  r.write = function () { return "w"; };
  r.end = function () { return "e"; };
  r.on = function () { return "o"; };
  return r;
}
for (let i = 0; i < 2; i++) {
  const r = makeRes();
  const end = r.end, write = r.write, on = r.on;
  r.flush = function flush() { return "f"; };
  r.write = function () { return "W" + write.call(this); };
  r.end = function () { return "E" + end.call(this); };
  r.on = function () { return "O" + on.call(this); };
  console.log("res", Object.keys(r).join(","), r.write(), r.end(), r.on(), r.flush());
}

// Class instances that gain keys after construction.
class Box { a = 1; b: number; constructor(b: number) { this.b = b; } }
const bx: any = new Box(2);
bx.c = 3; bx.d = 4; bx.e = 5; bx.f = 6; bx.g = 7; bx.h = 8; bx.i = 9;
show("class-grow", bx);

// 2. Computed string keys on an ordinary object (request-meta).
const META = Symbol.for("NxPut2Meta");
function getMeta(req: any): any { return req[META] || {}; }
function addMeta(req: any, key: string, value: any): any {
  const meta = getMeta(req);
  meta[key] = value;
  req[META] = meta;
  return meta;
}
for (let i = 0; i < 3; i++) {
  const req: any = { url: "/x" + i };
  addMeta(req, "initURL", req.url);
  addMeta(req, "initQuery", {});
  addMeta(req, "isRSCRequest", false);
  addMeta(req, "match", null);
  addMeta(req, "locale", undefined);
  addMeta(req, "7", "seven");
  addMeta(req, "1", "one");
  addMeta(req, "initURL", "/again" + i);
  addMeta(req, "rewrittenPathname", "/");
  const m = req[META];
  console.log("meta", JSON.stringify(m), Object.keys(m).join(","), "locale" in m, m.locale, m["7"]);
  console.log("meta-entries", Object.entries(m).map(([k, v]) => k + "=" + String(v)).join(";"));
}
function setKey(o: any, k: string, v: any): void { o[k] = v; }
const many: any = {};
for (let i = 0; i < 40; i++) setKey(many, "k" + (i % 25), i);
console.log("many", Object.keys(many).length, many.k0, many.k24, Object.keys(many).slice(0, 5).join(","));
const proto = {
  set watched(v: any) { this._w = "set:" + v; },
  get watched() { return this._w; },
};
const child: any = Object.create(proto);
setKey(child, "watched", 5);
console.log("computed-setter", child.watched, Object.keys(child).join(","));
const ro: any = {};
Object.defineProperty(ro, "fixed", { value: 1, writable: false, enumerable: true });
try { setKey(ro, "fixed", 2); console.log("ro-no-throw", ro.fixed); } catch (e) { console.log("ro-throw", (e as Error).constructor.name, ro.fixed); }
const frozen: any = Object.freeze({ a: 1 });
try { setKey(frozen, "b", 2); console.log("frozen-no-throw", frozen.b); } catch (e) { console.log("frozen-throw", (e as Error).constructor.name, frozen.b); }
const arr: any = [1, 2];
setKey(arr, "2", 3);
setKey(arr, "name", "a");
console.log("array", arr.length, arr[2], arr.name, Object.keys(arr).join(","));

// 3. Literal-key compound and logical assignments.
for (let i = 0; i < 2; i++) {
  const headers: any = { host: "h" + i, "x-forwarded-port": i ? "8080" : undefined };
  headers["x-forwarded-host"] ??= headers["host"];
  headers["x-forwarded-port"] ??= "80";
  headers["x-forwarded-proto"] ??= "http";
  headers["x-forwarded-for"] ||= "127.0.0.1";
  headers["host"] &&= headers["host"] + "!";
  console.log("headers", JSON.stringify(headers), Object.keys(headers).join(","));
}
const c: any = { n: 1, s: "a" };
c["n"] += 2; c["s"] += "b"; c["m"] = (c["m"] ?? 0) + 1; c["n"] *= 10; c["n"] -= 1;
c["count"] ??= 0; c["count"]++; c["count"] += 1;
console.log("compound", JSON.stringify(c), Object.keys(c).join(","));
const KEY = "constKey";
const ck: any = {};
ck[KEY] ??= "first"; ck[KEY] ??= "second"; ck[KEY] += "!";
console.log("const-key", JSON.stringify(ck));
const sp: any = Object.create(proto);
sp["watched"] ??= "logical";
console.log("logical-setter", sp.watched, Object.keys(sp).join(","));
try { frozen["a"] += 1; console.log("frozen-compound", frozen.a); } catch (e) { console.log("frozen-compound-throw", (e as Error).constructor.name, frozen.a); }
try { frozen["z"] ??= 1; console.log("frozen-logical", frozen.z); } catch (e) { console.log("frozen-logical-throw", (e as Error).constructor.name, frozen.z); }
const nums: any = [10, 20];
nums["1"] += 5; nums["5"] ??= 7;
console.log("array-literal-key", JSON.stringify(nums), nums.length);

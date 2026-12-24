// A store under the key undefined runs an inherited setter for "undefined".
// Each function below stores under its parameter or under an element of
// another typed array, and one way to reach it makes that key undefined.
// The setter must run exactly there. Sloppy code (arguments is mapped).
const seen: any[] = [];
Object.defineProperty(Object.getPrototypeOf(Uint32Array.prototype), "undefined", {
  configurable: true,
  set(v) { seen.push(v); },
});
const keys = new Uint32Array(1);
const a = new Uint32Array(4);
function few(k?: any) { a[k] = 1; }
few(keys[0]); few();
const b = new Uint32Array(4);
function spread(k?: any) { b[k] = 2; }
spread(keys[0]); spread(...([] as any));
const c = new Uint32Array(4);
function viaCall(k?: any) { c[k] = 3; }
viaCall(keys[0]); viaCall.call(null); viaCall.apply(null, []); viaCall.bind(null)();
const d = new Uint32Array(4);
function viaNew(k?: any) { d[k] = 4; }
viaNew(keys[0]); new (viaNew as any)();
const e = new Uint32Array(4);
function callback(k?: any) { e[k] = 5; }
callback(keys[0]); [undefined].forEach(callback);
const f = new Uint32Array(4);
function viaArguments(k?: any) { arguments[0] = undefined; f[k] = 6; }
viaArguments(keys[0]);
const g = new Uint32Array(4);
function viaClosure(k?: any) { (() => { k = undefined; })(); g[k] = 7; }
viaClosure(keys[0]);
const h = new Uint32Array(4);
let moved: any = new Uint32Array(1);
moved = new Uint32Array(0);
h[moved[0]] = 8;
const i = new Uint32Array(4);
const leaked = new Uint32Array(1);
(leaked.buffer as any).transfer();
i[leaked[0]] = 9;
const j = new Uint32Array(4);
j[keys[1]] = 10; j[keys[-0]] = 11; j[(keys as any)[1.5]] = 12;
const l = new Uint32Array(4);
const fromEmpty = new Uint32Array([]);
l[fromEmpty[0]] = 13;
const m = new Uint32Array(4);
const big = new BigInt64Array(1);
(m as any)[big[0] as any] = 14;
console.log(seen.join(","));
console.log([a, b, c, d, e, f, g, h, i, j, l, m].map((v) => v[0]).join(","));

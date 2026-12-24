// Arguments that are an integer or `undefined` (an element of an integer
// array, or a read past its end) on every kind of call a function can have.
const out: string[] = [];
const show = (name: string, v: unknown) => {
  out.push(name + " " + (Object.is(v, -0) ? "-0" : typeof v + ":" + String(v)));
};
const t = new Uint32Array(64);
for (let i = 0; i < 64; i++) t[i] = (i * 7) % 61;
const u = new Uint32Array([0, 1, 5, 4294967295, 2147483648]);
const s = new Int32Array([0, -1, -2147483648, 2147483647, 3]);
const spin = (a: Uint32Array) => { let z = 0; for (let i = 0; i < 8; i++) z = (z + a[i]) >>> 0; return z; };

// Every use of the parameter sees the value itself.
function value(a: Uint32Array, p: number, q: number): string {
  let z = 0;
  for (let i = 0; i < 8; i++) z = (z + a[i] * i) >>> 0;
  return z + ":" + p + ":" + typeof p + ":" + (p === undefined) + ":" + Object.is(p, -0) + ":" + 1 / p + ":" + (q | 0) + ":" + (q >>> 0) + ":" + a[p] + ":" + (p + q);
}
for (let i = 0; i < 7; i++) {
  show("uint32 " + i, value(t, u[i], u[(i + 1) % 6]));
  show("int32 " + i, value(t, s[i], s[(i + 2) % 6]));
}

// The copy a walk starts from.
function walk(a: Uint32Array, from: number, n: number): string {
  let p = from, path = "";
  for (let i = 0; i < n; i++) { path += p + " "; p = a[p * 4 + 1]; }
  return path + p;
}
for (let i = 0; i < 7; i++) show("walk " + i, walk(t, u[i], 4));

// A search whose bound is the parameter.
function search(a: Uint32Array, end: number, k: number): number {
  let lo = 0, hi = end;
  while (lo < hi && lo < 64) { const m = (lo + hi) >>> 1; if (a[m & 63] <= k) lo = m + 1; else hi = m; }
  return lo;
}
for (let i = 0; i < 7; i++) show("search " + i, search(t, u[i], u[2]));

// Recursion passes the parameter on, and an element in its place.
function descend(a: Uint32Array, p: number, d: number): string {
  let z = 0;
  for (let i = 0; i < 4; i++) z += a[i];
  return d === 0 ? z + "/" + p : p + " " + descend(a, d % 2 ? a[p] : p, d - 1);
}
for (let i = 0; i < 7; i++) show("descend " + i, descend(t, u[i], 5));

// A parameter that is written, one a closure names, one with a default.
function written(a: Uint32Array, p: number): number {
  const z = spin(a);
  p = p + 0.5;
  return p + z;
}
function closed(a: Uint32Array, p: number): number[] {
  const f = () => p + a[0];
  p++;
  return [f(), p];
}
function defaulted(a: Uint32Array, p: number = 7, q: number = a[3]): string {
  let z = 0;
  for (let i = 0; i < 8; i++) z += a[i];
  return p + ":" + q + ":" + z;
}
for (let i = 0; i < 7; i++) {
  show("written " + i, written(t, u[i]));
  show("closed " + i, closed(t, u[i]));
  show("defaulted " + i, defaulted(t, u[i], s[i]));
}

// Too few arguments, `arguments`, and a call through every other door.
function few(a: Uint32Array, p?: number, q?: number): string {
  let z = 0;
  for (let i = 0; i < 8; i++) z += a[i];
  return z + ":" + p + ":" + q;
}
show("few 1", few(t));
show("few 2", few(t, u[1]));
show("few 3", few(t, u[9], s[1]));
function counted(a: Uint32Array, p: number): string {
  let z = 0;
  for (let i = 0; i < 8; i++) z += a[i];
  return arguments.length + ":" + arguments[1] + ":" + p + ":" + z;
}
show("counted", counted(t, u[3]));
show("counted miss", counted(t, u[9]));
function open(a: Uint32Array, p: number): string {
  let z = 0;
  for (let i = 0; i < 8; i++) z += a[i];
  return p + ":" + z + ":" + a[p] + ":" + Object.is(p, -0);
}
show("open direct", open(t, u[1]));
show("open miss", open(t, u[8]));
show("open value", [open][0](t, 1.5));
show("open apply", open.apply(null, [t, -0]));
show("open bind", open.bind(null, t)(NaN));
show("open call", (open as any).call(null, t, "2"));
show("open eval", (0, eval)("(f, t) => f(t, 4503599627370497)")(open, t));

// Bodies that stop and go on.
async function later(a: Uint32Array, p: number): Promise<string> {
  const z = spin(a);
  await null;
  return p + ":" + a[p] + ":" + z;
}
function* steps(a: Uint32Array, p: number): Generator<unknown> {
  yield p;
  yield a[p];
  return spin(a);
}
for (let i = 3; i < 7; i++) show("steps " + i, [...steps(t, u[i])]);

// A call that throws names the function once.
function fails(a: Uint32Array, p: number): number {
  let z = 0;
  for (let i = 0; i < 8; i++) z += a[i];
  if (p === undefined) throw new Error("missing " + z);
  return p + z;
}
for (let i = 3; i < 7; i++) {
  try { show("fails " + i, fails(t, u[i])); }
  catch (e) {
    const names = String((e as Error).stack).split("\n").filter((l) => l.includes("fails"));
    show("fails " + i, (e as Error).message + " " + names.length);
  }
}
Promise.all([0, 3, 6].map((i) => later(t, u[i]))).then((r) => {
  show("later", r.join());
  console.log(out.join("\n"));
});

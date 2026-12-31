// A counted loop that stores numbers through an untyped receiver takes the
// guarded copy when its entry test finds a plain array of numbers. Every other
// receiver, and every array the test refuses, must answer as before.
function fill(a: any, n: number): void { for (let i = 0; i < n; i++) a[i] = (i * 7) & 1023; }
function shift(a: any, b: any, n: number): void { for (let i = 0; i < n; i++) a[i] = b[i] + 0.5; }
function put(a: any, n: number, v: any): void { for (let i = 0; i < n; i++) a[i] = v; }
function ahead(a: any, n: number): void { for (let i = 0; i < n; i++) a[i + 1] = a[i] * 2; }
const show = (label: string, a: any): void => console.log(label, a.length, JSON.stringify(Array.from(a)));
const attempt = (label: string, f: () => void): void => {
  try { f(); console.log(label, "no error"); } catch (e) { console.log(label, (e as Error).name); }
};

{ const a = new Array(8).fill(0); fill(a, 8); show("filled", a); fill(a, 5); show("again", a); }
{ const a: any = []; fill(a, 6); show("grown", a); fill(a, 9); show("grown further", a); }
{ const a = new Array(6); fill(a, 4); show("holes", a); console.log(4 in a, 3 in a); }
{ const a: any = [1, , 3]; fill(a, 3); show("one hole", a); }
{ const a: any = [1, "x", 3]; fill(a, 3); show("string element", a); }
{ const a: any = [{ k: 1 }, [2], 3]; fill(a, 2); show("object elements", a); }
{ const a: any = [1, 2, 3]; fill(a, 0); fill(a, -1); fill(a, NaN); fill(a, 1.5); show("odd bounds", a); }

// values that are no plain double
for (const v of [1, -0, NaN, Infinity, "s", null, undefined, true, 10n]) {
  const a: any = [0.5, 1.5, 2.5]; put(a, 3, v); console.log("value", typeof v, a.length, Object.is(a[1], v));
}
{ const o = { k: 1 }; const a: any = [1, 2, 3]; put(a, 2, o); console.log("object value", a[0] === o, a[1] === o, a[2]); }

// two arrays, the same array twice, a store ahead of the read
{ const a = [0, 0, 0, 0], b = [1, 2, 3, 4]; shift(a, b, 4); show("two", a); shift(b, b, 4); show("same", b); }
{ const a = [0, 0, 0], b: any = [1, "2", 3]; shift(a, b, 3); show("string source", a); }
{ const a = [0, 0, 0], b: any = [1, { valueOf() { a.length = 1; return 5; } }, 3]; shift(a, b, 3); show("source shortens", a); }
{ const a = [1, 0, 0, 0, 0]; ahead(a, 4); show("ahead", a); ahead(a, 5); show("ahead past the end", a); }

// arrays the entry test refuses
{ const a = Object.freeze([1, 2, 3]); attempt("frozen", () => fill(a, 3)); show("frozen", a); }
{ const a = Object.seal([1, 2, 3]); attempt("sealed", () => fill(a, 3)); attempt("sealed past", () => fill(a, 4)); show("sealed", a); }
{ const a = Object.preventExtensions([1, , 3]); attempt("not extensible", () => fill(a, 3)); show("not extensible", a); }
{
  const seen: number[] = []; const a: any = [1, 2, 3];
  Object.defineProperty(a, 1, { get: () => 42, set: (v) => { seen.push(v); }, configurable: true, enumerable: true });
  fill(a, 3); show("accessor element", a); console.log(seen.join());
}
{ const a: any = [1, 2, 3]; Object.defineProperty(a, 1, { value: 9, writable: false }); attempt("read-only element", () => fill(a, 3)); show("read-only element", a); }
{ const a: any = [1, 2, 3]; Object.defineProperty(a, "length", { writable: false }); attempt("fixed length", () => fill(a, 5)); show("fixed length", a); }

// receivers that are no plain array
{ const a = new Uint8Array(4); fill(a, 6); show("Uint8Array", a); }
{ const a = new Int16Array(3); put(a, 3, 70000); show("Int16Array", a); }
{ const a = new Float64Array(3); shift(a, [1, 2, 3], 3); show("Float64Array", a); }
{ const o: any = {}; fill(o, 3); console.log("object", JSON.stringify(o)); }
{ const m = new Map(); fill(m, 2); console.log("Map", m.size, (m as any)[1]); }
{ class List extends Array { } const a: any = List.from([1, 2, 3]); fill(a, 4); show("subclass", a); console.log(a instanceof List); }
{
  const log: string[] = [];
  const p = new Proxy([1, 2, 3], { set(t: any, k, v) { log.push(`${String(k)}=${v}`); t[k] = v; return true; } });
  fill(p, 3); console.log("proxy", log.join());
}
(function () { fill(arguments, 2); console.log("arguments", arguments.length, arguments[0], arguments[1]); } as any)(5, 6, 7);
attempt("null", () => fill(null, 1));
attempt("string", () => fill("abc", 2));
attempt("number", () => fill(5, 2));

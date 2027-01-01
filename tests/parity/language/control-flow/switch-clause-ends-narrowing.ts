// What a clause writes reaches the next one only when it falls through, and
// what a passed test tells of a local ends where another clause falls in.
class A { p = 1; next: any = null; }
class B { p = "two"; next: any = null; }
const n = process.argv.length;
function writes(k: string, x: any): string {
  let out = "";
  switch (k) {
    case "a": { x = null; if (n < 0) return "never"; }
    case "b": { out += x === null ? "null" : String(x.p); break; }
    case "c": { x = undefined; break; }
    case "d": { out += String(x.p); x = new B(); }
    case "e": out += String(x.p);
  }
  return out + "/" + (x === null ? "null" : x === undefined ? "undefined" : x.p);
}
for (const k of ["a", "b", "c", "d", "e", "z"]) console.log("writes", k, writes(k, new A()));

function guarded(k: string, x: A | null): string {
  if (x !== null) {
    switch (k) {
      case "a": { x = null; break; }
      case "b": { x = x.next; }
      case "c": { return "c " + (x === null ? "null" : x.p); }
      default: { { x = null; } { break; } }
    }
    return "after " + (x === null ? "null" : (x as any).p);
  }
  return "none";
}
for (const k of ["a", "b", "c", "z"]) console.log("guarded", k, guarded(k, new A()));
console.log("guarded null", guarded("a", null));

type T = { kind: string | number; v: any };
function kinds(t: T): string {
  switch (t.kind) {
    case 1: { return "one " + typeof t.kind; }
    case "s": { if (n < 0) return "never"; }
    case "u": { return typeof t.kind + ":" + String(t.v.p); }
    case 2: { if (n > 0) t.kind = "changed"; }
    case 3: { return typeof t.kind + "=" + t.kind; }
    default: { return "other " + typeof t.kind; }
  }
}
for (const kind of [1, "s", "u", 2, 3, 4, "z"]) console.log("kinds", kind, kinds({ kind, v: new A() }));

function types(x: any): string {
  switch (typeof x) {
    case "string": { if (x.length > 3) return "long " + x.length; }
    case "number": { return "sn " + typeof x + " " + (x + 1); }
    case "object": { if (x === null) { return "null"; } else { return "obj " + x.p; } }
    default: { return "rest " + typeof x; }
  }
}
for (const x of ["ab", "abcd", 5, null, new A(), new B(), undefined, true]) console.log("types", types(x));

// A constructor: the order of the own keys depends on the clause taken.
class K {
  [k: string]: any;
  constructor(t: number) {
    switch (t) {
      case 1: { this.b = 1; }
      case 2: { this.a = 2; break; }
      case 3: { this.c = 3; this.a = 1; if (n < 0) return; }
      default: { this.a = 3; this.b = 4; }
    }
    this.z = 5;
  }
}
for (const t of [1, 2, 3, 4]) { const k = new K(t); console.log("K", t, Object.keys(k).join(), JSON.stringify(k), k.z); }

// An arm that always leaves, by more than its last statement.
function arms(x: any, q: number): any {
  if (x === null) { if (q > 90) { return "null91"; } else { return "null"; } }
  if (typeof x === "number") { try { if (q > 0) throw x; return 0; } catch (e) { return "num " + e; } }
  if (x === undefined) { for (;;) { if (q > 5) return "undefined " + q; q++; } }
  if (typeof x === "string") { L: { if (q > 0) break L; return "never"; } x = new B(); }
  return x.p;
}
for (const x of [null, 7, undefined, "s", new A()]) console.log("arms", arms(x, n > 90 ? 1 : 2));
function endless(q: number): any { while (true) { if (q > 9) { return q; } q++; } }
function endless2(q: number): any { for (;;) { switch (q) { case 9: break; default: q++; continue; } break; } }
console.log("endless", endless(1), endless2(1));

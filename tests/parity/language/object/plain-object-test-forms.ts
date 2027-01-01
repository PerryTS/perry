class C { q: any; constructor(q: any) { this.q = q; } }
function walk(o: any): string { let s = ""; if (o && Object.getPrototypeOf(o) === Object.prototype) { for (const k in o) s += k + "=" + typeof o[k] + ":" + String(o.q) + ";"; } return s; }
// written forms
const all: any[] = [{ q: 1 }, new C("s"), [1], () => 1];
const f1 = (v: any) => (Object.prototype === Object.getPrototypeOf(v) ? v.q : "-");
const f2 = (v: any) => (Object.getPrototypeOf(v) == Object.prototype ? v.q : "-");
const f3 = (v: any) => { if (Object.getPrototypeOf(v) !== Object.prototype) return "-"; return v.q; };
const f4 = (v: any) => (Reflect.getPrototypeOf(v) === Object.prototype ? v.q : "-");
const f5 = (v: any) => (Object.getPrototypeOf(v) != Object.prototype ? v.q : "-");
console.log(all.map(walk).join("|"), [f1, f2, f3, f4, f5].map((f) => all.map((v) => String(f(v))).join(",")).join("|"));

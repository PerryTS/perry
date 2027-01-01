class C { q: any; constructor(q: any) { this.q = q; } }
function walk(o: any): string { let s = ""; if (o && Object.getPrototypeOf(o) === Object.prototype) { for (const k in o) s += k + "=" + typeof o[k] + ":" + String(o.q) + ";"; } return s; }
// [[Prototype]] writes in three forms, one before and two after the first walk
const a: any = new C("a"), b: any = new C("b"), c: any = new C("c"), d: any = [1]; d.q = "d";
Object.setPrototypeOf(a, Object.prototype);
const all: any[] = [a, b, c, d, { q: 1 }];
console.log(all.map(walk).join("|"));
Reflect.setPrototypeOf(b, Object.prototype); c.__proto__ = Object.prototype; Object.setPrototypeOf(d, Object.prototype);
console.log(all.map(walk).join("|"));

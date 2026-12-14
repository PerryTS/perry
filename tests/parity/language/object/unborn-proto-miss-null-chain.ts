// R-UNBORN-PROTO-MISS: chains that end in null, and class instances.
const n: any = Object.create(null);
n.x = 1;
const a = [n.allowNegative, n.toString, n.x, "toString" in n];
const q: any = { y: 2 };
Object.setPrototypeOf(q, null);
const b = [q.toString, q.y];
class C { m() { return "m"; } }
const c: any = new C();
const d = [c.allowNegative, c.m(), typeof c.toString, c.constructor === C];
console.log(a.map(String).join(","), b.map(String).join(","), d.map(String).join(","));

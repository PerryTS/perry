// Key order after inline key-adds, mixed with overwrites: Object.keys, JSON,
// for-in and entries must all list keys in insertion order.
function P(this: any, i: number) { this.z = i; this.a = i; this.m = i; this.z = i + 1; this.b = String(i); this.a = -i; }
let s = "";
for (let i = 0; i < 3000; i++) { const p = new (P as any)(i); if (i % 1000 === 0) s += JSON.stringify(p) + ";"; }
const p: any = new (P as any)(5);
const fi: string[] = []; for (const k in p) fi.push(k);
console.log(s, Object.keys(p).join(","), fi.join(","), JSON.stringify(Object.entries(p)));

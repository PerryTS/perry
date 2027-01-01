// The prototype changes between two key-adds of one construction: the second
// add must see the new chain (its setter), not the memo of the old one.
const Q = { set b(v: number) { hits.push(v); } };
const hits: number[] = [];
function F(this: any, v: number, swap: boolean) { this.a = v; if (swap) Object.setPrototypeOf(this, Q); this.b = v; }
let s = 0;
for (let i = 0; i < 2000; i++) { const o = new (F as any)(i, false); s += o.b; }
const o: any = new (F as any)(7, true);
const p: any = new (F as any)(8, false);
console.log(s, hits.join(","), Object.keys(o).join(","), Object.keys(p).join(","), p.b);

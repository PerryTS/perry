// LITMETHOD: own vs prototype methods, spread copies, JSON round trip, frozen, Proxy.
const proto = { m(x: number) { return "proto" + (x + (this as any).a); } };
function mkOwn(a: number) { return { a, m(x: number) { return "own" + (x + this.a); } }; }
function mkInh(a: number) { const o = Object.create(proto); o.a = a; return o; }
const mixed: any[] = [mkOwn(1), mkInh(2), mkOwn(3), mkInh(4)];
const r: string[] = [];
for (let i = 0; i < 4; i++) { const o = mixed[i]; r.push(o.m(i)); }
console.log(r.join(","));
function mkS(a: number) { return { a, m(x: number) { return x + this.a; } }; }
const base = [mkS(1), mkS(2)];
const copies: any[] = base.map((o) => ({ ...o, a: o.a * 10 }));
const r2: number[] = [];
for (let i = 0; i < 4; i++) { const o = copies[i & 1]; r2.push(o.m(i)); const b = base[i & 1]; r2.push(b.m(i)); }
console.log(r2.join(","));
const js: any[] = base.map((o) => JSON.parse(JSON.stringify(o)));
for (let i = 0; i < 2; i++) {
  const o = js[i];
  try { console.log(o.m(1)); } catch (e: any) { console.log("TE", e instanceof TypeError, JSON.stringify(o)); }
}
function mkF(a: number) { return Object.freeze({ a, m(x: number) { return x * 2 + this.a; } }); }
const fr: any[] = [mkF(1), mkF(2)];
const r3: number[] = [];
for (let i = 0; i < 4; i++) { const o = fr[i & 1]; r3.push(o.m(i)); }
console.log(r3.join(","), Object.isFrozen(fr[0]));
function mkP(a: number) { return { a, m(x: number) { return x + this.a; } }; }
const lits = [mkP(1), mkP(2)];
const px: any[] = [lits[0], new Proxy(lits[1], { get(tg: any, k: any, rc: any) { return k === "m" ? function (this: any, x: number) { return x * 100 + this.a; } : Reflect.get(tg, k, rc); } })];
const r4: number[] = [];
for (let i = 0; i < 4; i++) { const o = px[i & 1]; r4.push(o.m(i)); }
console.log(r4.join(","));
